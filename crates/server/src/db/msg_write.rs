//! Enviar, reenviar, hilos y menciones.

use super::*;

/// Guarda el mensaje. Devuelve el mensaje completo y quién debe recibirlo.
pub async fn send_message(
    db: &SqlitePool,
    author: &User,
    channel_id: Id,
    content: &str,
    reply_to: Option<Id>,
    files: &[String],
) -> Res<(Message, Access)> {
    let access = channel_access(db, author.id, channel_id).await?;
    if access.kind == ChannelKind::Voice {
        return Err(ApiErr::bad("En un canal de voz no se escriben mensajes"));
    }
    access.require(perm::SEND, "No tienes permiso para escribir en este canal")?;
    slowmode_wait(db, author.id, channel_id, &access).await?;
    if !files.is_empty() {
        access.require(perm::ATTACH, "No tienes permiso para mandar archivos en este canal")?;
    }
    if files.len() > proto::MAX_ATTACHMENTS {
        return Err(ApiErr::bad("Máximo 10 archivos por mensaje"));
    }
    let content = content.trim();
    if files.is_empty() {
        proto::clean_message(content).map_err(ApiErr::bad)?;
    } else if content.chars().count() > proto::MAX_MESSAGE_CHARS {
        return Err(ApiErr::bad("El mensaje es muy largo (máx. 4000 caracteres)"));
    }
    for f in files {
        let ok: Option<(String,)> = sqlx::query_as("SELECT id FROM files WHERE id = ? AND owner_id = ? AND gone = 0")
            .bind(f)
            .bind(author.id)
            .fetch_optional(db)
            .await?;
        if ok.is_none() {
            return Err(ApiErr::bad("Ese archivo no existe"));
        }
    }
    // Solo se puede responder a mensajes del mismo canal
    let reply_to = match reply_to {
        Some(r) => sqlx::query_as::<_, (Id,)>("SELECT id FROM messages WHERE id = ? AND channel_id = ?")
            .bind(r)
            .bind(channel_id)
            .fetch_optional(db)
            .await?
            .map(|x| x.0),
        None => None,
    };
    let (mention_all, mention_roles) = mentions_in(db, &access, content).await?;
    let mut tx = db.begin().await?;
    let id = sqlx::query(
        "INSERT INTO messages (channel_id, author_id, content, created_at, reply_to, attach_id, mention_all, mention_roles)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(channel_id)
    .bind(author.id)
    .bind(content)
    .bind(now_ms())
    .bind(reply_to)
    .bind(files.first())
    .bind(mention_all)
    .bind(if mention_roles.is_empty() { None } else { serde_json::to_string(&mention_roles).ok() })
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    if files.len() > 1 {
        for (i, f) in files.iter().enumerate() {
            sqlx::query("INSERT INTO message_files (message_id, idx, file_id) VALUES (?, ?, ?)")
                .bind(id)
                .bind(i as i64)
                .bind(f)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    Ok((load_message(db, id).await?, access))
}

/// @everyone / @here (si tiene permiso) y menciones de roles por su nombre.
pub(super) async fn mentions_in(db: &SqlitePool, access: &Access, content: &str) -> Res<(bool, Vec<Id>)> {
    let Some(gid) = access.guild else { return Ok((false, Vec::new())) };
    let all = access.perms & perm::MENTION_EVERYONE != 0
        && (proto::mentions(content, "everyone") || proto::mentions(content, "here"));
    let g = guild::get(db, gid).await?;
    let roles = g.roles.iter().filter(|r| proto::mentions(content, &r.name)).map(|r| r.id).collect();
    Ok((all, roles))
}

/// Reenvía un mensaje a otro canal (o privado) donde puedas escribir.
pub async fn forward(db: &SqlitePool, me: &User, message_id: Id, to: Id) -> Res<(Message, Access)> {
    let src = load_message(db, message_id).await?;
    let src_access = channel_access(db, me.id, src.channel_id).await?;
    let place = match src_access.guild {
        Some(_) => {
            let (name,): (String,) = sqlx::query_as("SELECT name FROM channels WHERE id = ?").bind(src.channel_id).fetch_one(db).await?;
            format!("#{name}")
        }
        None => "un mensaje privado".into(),
    };
    let access = channel_access(db, me.id, to).await?;
    if matches!(access.kind, ChannelKind::Voice) {
        return Err(ApiErr::bad("Elige un canal de texto"));
    }
    access.require(perm::SEND, "No tienes permiso para escribir ahí")?;
    let files: Vec<String> = src.attachments.iter().filter(|a| !a.expired).map(|a| a.id.clone()).collect();
    if !files.is_empty() {
        access.require(perm::ATTACH, "No tienes permiso para mandar archivos ahí")?;
    }
    let fwd = proto::ForwardRef { author: src.author.username.clone(), place, at: src.created_at };
    let mut tx = db.begin().await?;
    let id = sqlx::query(
        "INSERT INTO messages (channel_id, author_id, content, created_at, attach_id, fwd) VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(to)
    .bind(me.id)
    .bind(&src.content)
    .bind(now_ms())
    .bind(files.first())
    .bind(serde_json::to_string(&fwd).ok())
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    if files.len() > 1 {
        for (i, f) in files.iter().enumerate() {
            sqlx::query("INSERT INTO message_files (message_id, idx, file_id) VALUES (?, ?, ?)")
                .bind(id)
                .bind(i as i64)
                .bind(f)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    Ok((load_message(db, id).await?, access))
}

/// Abre (o devuelve el que ya existe) un hilo a partir de un mensaje de un canal de texto.
/// Devuelve el hilo, el canal padre y su acceso.
pub async fn thread_create(db: &SqlitePool, me: Id, message_id: Id, name: &str) -> Res<(proto::ThreadInfo, Id, Access)> {
    let msg = load_message(db, message_id).await?;
    if let Some(t) = msg.thread {
        let access = channel_access(db, me, msg.channel_id).await?;
        return Ok((t, msg.channel_id, access));
    }
    let access = channel_access(db, me, msg.channel_id).await?;
    let Some(gid) = access.guild.filter(|_| access.kind == ChannelKind::Text) else {
        return Err(ApiErr::bad("Los hilos se abren en canales de texto de un servidor"));
    };
    access.require(perm::SEND, "No tienes permiso para escribir en este canal")?;
    let name = if name.trim().is_empty() {
        msg.content.chars().take(40).collect::<String>()
    } else {
        name.to_owned()
    };
    let name = proto::clean_label(if name.trim().is_empty() { "Hilo" } else { &name }, 60, "hilo")
        .map_err(|e| ApiErr::new("invalid", e))?;
    let id = sqlx::query(
        "INSERT INTO channels (guild_id, name, kind, created_at, thread_parent, thread_msg) VALUES (?, ?, 'thread', ?, ?, ?)",
    )
    .bind(gid)
    .bind(&name)
    .bind(now_ms())
    .bind(msg.channel_id)
    .bind(message_id)
    .execute(db)
    .await?
    .last_insert_rowid();
    Ok((proto::ThreadInfo { id, name, count: 0, last_at: 0 }, msg.channel_id, access))
}

/// Mensaje de origen de un hilo (para avisar que cambió su contador).
pub async fn thread_origin(db: &SqlitePool, thread: Id) -> Res<Option<Id>> {
    let row: Option<(Option<Id>,)> = sqlx::query_as("SELECT thread_msg FROM channels WHERE id = ?").bind(thread).fetch_optional(db).await?;
    Ok(row.and_then(|r| r.0))
}

/// Últimas menciones a `me` (por nombre, @everyone/@here o sus roles) en lo que puede ver.
pub async fn inbox(db: &SqlitePool, me: &User) -> Res<Vec<Message>> {
    let mut chans: Vec<String> = Vec::new();
    let mut my_roles: Vec<Id> = Vec::new();
    let gids: Vec<(Id,)> = sqlx::query_as("SELECT guild_id FROM members WHERE user_id = ?").bind(me.id).fetch_all(db).await?;
    for (g,) in gids {
        let gd = guild::get(db, g).await?;
        if let Some(m) = gd.members.get(&me.id) {
            my_roles.extend(m.roles.iter().copied());
        }
        for c in gd.channels.iter().filter(|c| c.kind == ChannelKind::Text && gd.has(me.id, Some(c.id), perm::VIEW)) {
            chans.push(c.id.to_string());
        }
    }
    if chans.is_empty() {
        return Ok(Vec::new());
    }
    let list = chans.join(",");
    let like = format!("%@{}%", me.username.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    let rows = sqlx::query(&format!(
        "{MSG_SELECT} WHERE (m.channel_id IN ({list})
            OR m.channel_id IN (SELECT id FROM channels WHERE thread_parent IN ({list})))
           AND m.author_id != ?
           AND (m.mention_all = 1 OR m.mention_roles IS NOT NULL OR m.content LIKE ? ESCAPE '\\')
         ORDER BY m.id DESC LIMIT 200"
    ))
    .bind(me.id)
    .bind(&like)
    .fetch_all(db)
    .await?;
    let mut msgs: Vec<Message> = rows
        .iter()
        .map(row_message)
        .filter(|m| {
            m.mention_all || m.mention_roles.iter().any(|r| my_roles.contains(r)) || proto::mentions(&m.content, &me.username)
        })
        .take(50)
        .collect();
    enrich(db, &mut msgs).await?;
    Ok(msgs)
}

pub async fn edit_message(db: &SqlitePool, user: Id, message_id: Id, content: &str) -> Res<(Message, Access)> {
    let content = proto::clean_message(content).map_err(ApiErr::bad)?;
    let row: Option<(Id, Id)> = sqlx::query_as("SELECT channel_id, author_id FROM messages WHERE id = ?")
        .bind(message_id)
        .fetch_optional(db)
        .await?;
    let Some((channel_id, author)) = row else { return Err(ApiErr::new("not_found", "Ese mensaje ya no existe")) };
    if author != user {
        return Err(ApiErr::forbidden("Solo puedes editar tus mensajes"));
    }
    let access = channel_access(db, user, channel_id).await?;
    sqlx::query("UPDATE messages SET content = ?, edited_at = ? WHERE id = ?")
        .bind(&content)
        .bind(now_ms())
        .bind(message_id)
        .execute(db)
        .await?;
    Ok((load_message(db, message_id).await?, access))
}

/// Borra un mensaje si eres su autor o el dueño del servidor.
pub async fn delete_message(db: &SqlitePool, user: Id, message_id: Id) -> Res<(Id, Access)> {
    let row: Option<(Id, Id)> = sqlx::query_as("SELECT channel_id, author_id FROM messages WHERE id = ?")
        .bind(message_id)
        .fetch_optional(db)
        .await?;
    let Some((channel_id, author)) = row else { return Err(ApiErr::new("not_found", "Ese mensaje ya no existe")) };
    let access = channel_access(db, user, channel_id).await?;
    if user != author {
        access.require(perm::MANAGE_MESSAGES, "Solo puedes borrar tus mensajes")?;
    }
    sqlx::query("DELETE FROM messages WHERE id = ?").bind(message_id).execute(db).await?;
    Ok((channel_id, access))
}

pub async fn react(db: &SqlitePool, user: Id, message_id: Id, emoji: &str, on: bool) -> Res<(Message, Access)> {
    let row: Option<(Id,)> = sqlx::query_as("SELECT channel_id FROM messages WHERE id = ?")
        .bind(message_id)
        .fetch_optional(db)
        .await?;
    let Some((channel_id,)) = row else { return Err(ApiErr::new("not_found", "Ese mensaje ya no existe")) };
    let access = channel_access(db, user, channel_id).await?;
    // Un emoji incluido, o uno de cualquier servidor donde estés ("c:<id>").
    // Con "!" delante es una súper reacción (gratis aquí).
    let (base, _) = proto::split_super(emoji);
    let valid = match base.strip_prefix("c:").and_then(|i| i.parse::<Id>().ok()) {
        Some(eid) => emoji_usable(db, user, eid).await?,
        None => proto::emoji_index(base).is_some(),
    };
    if on && !valid {
        return Err(ApiErr::bad("Esa reacción no existe"));
    }
    if on {
        access.require(perm::REACT, "No tienes permiso para reaccionar aquí")?;
    }
    if on {
        sqlx::query("INSERT OR IGNORE INTO reactions (message_id, user_id, emoji) VALUES (?, ?, ?)")
    } else {
        sqlx::query("DELETE FROM reactions WHERE message_id = ? AND user_id = ? AND emoji = ?")
    }
    .bind(message_id)
    .bind(user)
    .bind(emoji)
    .execute(db)
    .await?;
    Ok((load_message(db, message_id).await?, access))
}

/// Modo lento: si la persona escribió hace muy poco en este canal, cuánto falta.
/// Quien modera los mensajes o los canales no lo tiene.
async fn slowmode_wait(db: &SqlitePool, user: Id, channel_id: Id, access: &Access) -> Res<()> {
    if access.perms & (perm::MANAGE_MESSAGES | perm::MANAGE_CHANNELS) != 0 {
        return Ok(());
    }
    let slow: Option<(i64,)> = sqlx::query_as("SELECT slowmode FROM channels WHERE id = ?").bind(channel_id).fetch_optional(db).await?;
    let slow = slow.map_or(0, |r| r.0);
    if slow <= 0 {
        return Ok(());
    }
    let last: (Option<i64>,) = sqlx::query_as("SELECT MAX(created_at) FROM messages WHERE channel_id = ? AND author_id = ?")
        .bind(channel_id)
        .bind(user)
        .fetch_one(db)
        .await?;
    match last.0.map(|t| t + slow * 1000 - now_ms()) {
        Some(wait) if wait > 0 => Err(ApiErr::new("slowmode", format!("Modo lento: espera {} s para volver a escribir", (wait + 999) / 1000))),
        _ => Ok(()),
    }
}
