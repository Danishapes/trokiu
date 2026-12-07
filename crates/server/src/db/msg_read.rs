//! Leer mensajes: historial, fijados y búsqueda.

use super::*;

// ---------- mensajes ----------

pub(super) const MSG_SELECT: &str = "SELECT m.id, m.channel_id, m.content, m.created_at, m.edited_at IS NOT NULL, m.reply_to,
        u.id, u.username, u.avatar, u.status_text,
        r.id, ru.username, r.content,
        f.id, f.name, f.size, f.kind, f.width, f.height,
        f.expires_at, f.gone, m.embed, m.pinned_at IS NOT NULL,
        m.fwd, m.mention_all, m.mention_roles,
        t.id, t.name,
        (SELECT COUNT(*) FROM messages x WHERE t.id IS NOT NULL AND x.channel_id = t.id),
        (SELECT MAX(x.created_at) FROM messages x WHERE t.id IS NOT NULL AND x.channel_id = t.id),
        m.call
    FROM messages m JOIN users u ON u.id = m.author_id
    LEFT JOIN messages r ON r.id = m.reply_to
    LEFT JOIN users ru ON ru.id = r.author_id
    LEFT JOIN files f ON f.id = m.attach_id
    LEFT JOIN channels t ON t.thread_msg = m.id";

pub(super) fn row_message(row: &SqliteRow) -> Message {
    let reply_to: Option<Id> = row.get(5);
    let reply = reply_to.map(|rid| match row.get::<Option<Id>, _>(10) {
        Some(_) => {
            let content: String = row.get::<Option<String>, _>(12).unwrap_or_default();
            let mut snippet: String = content.chars().take(90).collect();
            if content.chars().count() > 90 {
                snippet.push('…');
            }
            ReplyRef { id: rid, author: row.get::<Option<String>, _>(11).unwrap_or_default(), snippet }
        }
        None => ReplyRef { id: rid, author: String::new(), snippet: "Mensaje original borrado".into() },
    });
    let attachment = row.get::<Option<String>, _>(13).map(|id| Attachment {
        id,
        name: row.get(14),
        size: row.get::<i64, _>(15) as u64,
        kind: if row.get::<String, _>(16) == "image" { AttachKind::Image } else { AttachKind::File },
        width: row.get::<i64, _>(17) as u32,
        height: row.get::<i64, _>(18) as u32,
        expires_at: row.get::<Option<i64>, _>(19).unwrap_or(0),
        expired: row.get::<Option<i64>, _>(20).unwrap_or(0) != 0,
    });
    let embed = row.get::<Option<String>, _>(21).and_then(|j| serde_json::from_str(&j).ok());
    Message {
        id: row.get(0),
        channel_id: row.get(1),
        content: row.get(2),
        created_at: row.get(3),
        edited: row.get(4),
        author: row_user(row, 6),
        reply,
        attachment,
        reactions: Vec::new(),
        embed,
        pinned: row.get(22),
        attachments: Vec::new(),
        forwarded: row.get::<Option<String>, _>(23).and_then(|j| serde_json::from_str(&j).ok()),
        mention_all: row.get::<i64, _>(24) != 0,
        mention_roles: row.get::<Option<String>, _>(25).and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default(),
        thread: row.get::<Option<Id>, _>(26).map(|id| proto::ThreadInfo {
            id,
            name: row.get::<Option<String>, _>(27).unwrap_or_default(),
            count: row.get::<i64, _>(28) as u32,
            last_at: row.get::<Option<i64>, _>(29).unwrap_or(0),
        }),
        call: row.get::<Option<String>, _>(30).and_then(|j| serde_json::from_str(&j).ok()),
    }
}

pub(super) async fn enrich(db: &SqlitePool, msgs: &mut [Message]) -> Res<()> {
    if msgs.is_empty() {
        return Ok(());
    }
    let ids = serde_json::to_string(&msgs.iter().map(|m| m.id).collect::<Vec<_>>()).unwrap_or_default();
    let rows: Vec<(Id, String, Id)> = sqlx::query_as(
        "SELECT message_id, emoji, user_id FROM reactions
         WHERE message_id IN (SELECT value FROM json_each(?)) ORDER BY message_id, emoji, user_id",
    )
    .bind(&ids)
    .fetch_all(db)
    .await?;
    let mut by_msg: HashMap<Id, Vec<Reaction>> = HashMap::new();
    for (mid, emoji, uid) in rows {
        let list = by_msg.entry(mid).or_default();
        match list.iter_mut().find(|r| r.emoji == emoji) {
            Some(r) => r.users.push(uid),
            None => list.push(Reaction { emoji, users: vec![uid] }),
        }
    }
    for m in msgs.iter_mut() {
        if let Some(mut list) = by_msg.remove(&m.id) {
            list.sort_by_key(|r| proto::emoji_index(&r.emoji).unwrap_or(999));
            m.reactions = list;
        }
    }
    // Varios archivos por mensaje
    let files = sqlx::query(
        "SELECT mf.message_id, f.id, f.name, f.size, f.kind, f.width, f.height, f.expires_at, f.gone
         FROM message_files mf JOIN files f ON f.id = mf.file_id
         WHERE mf.message_id IN (SELECT value FROM json_each(?)) ORDER BY mf.message_id, mf.idx",
    )
    .bind(&ids)
    .fetch_all(db)
    .await?;
    let mut by_msg: HashMap<Id, Vec<Attachment>> = HashMap::new();
    for r in &files {
        by_msg.entry(r.get(0)).or_default().push(Attachment {
            id: r.get(1),
            name: r.get(2),
            size: r.get::<i64, _>(3) as u64,
            kind: if r.get::<String, _>(4) == "image" { AttachKind::Image } else { AttachKind::File },
            width: r.get::<i64, _>(5) as u32,
            height: r.get::<i64, _>(6) as u32,
            expires_at: r.get::<i64, _>(7),
            expired: r.get::<i64, _>(8) != 0,
        });
    }
    for m in msgs.iter_mut() {
        m.attachments = match by_msg.remove(&m.id) {
            Some(list) => list,
            None => m.attachment.clone().into_iter().collect(),
        };
    }
    Ok(())
}

pub async fn load_message(db: &SqlitePool, id: Id) -> Res<Message> {
    let row = sqlx::query(&format!("{MSG_SELECT} WHERE m.id = ?"))
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| ApiErr::new("not_found", "Ese mensaje ya no existe"))?;
    let mut msgs = [row_message(&row)];
    enrich(db, &mut msgs).await?;
    let [m] = msgs;
    Ok(m)
}

pub async fn history(db: &SqlitePool, user: Id, channel_id: Id, before: Option<Id>) -> Res<Vec<Message>> {
    channel_access(db, user, channel_id).await?;
    let rows = sqlx::query(&format!(
        "{MSG_SELECT} WHERE m.channel_id = ? AND m.id < ? ORDER BY m.id DESC LIMIT ?"
    ))
    .bind(channel_id)
    .bind(before.unwrap_or(i64::MAX))
    .bind(HISTORY_PAGE as i64)
    .fetch_all(db)
    .await?;
    let mut msgs: Vec<Message> = rows.iter().rev().map(row_message).collect();
    enrich(db, &mut msgs).await?;
    Ok(msgs)
}

/// Fija o quita un mensaje. En servidores: el dueño o el autor; en privados: cualquiera de los dos.
pub async fn pin(db: &SqlitePool, user: Id, message_id: Id, on: bool) -> Res<(Message, Access)> {
    let row: Option<(Id, Id)> = sqlx::query_as("SELECT channel_id, author_id FROM messages WHERE id = ?")
        .bind(message_id)
        .fetch_optional(db)
        .await?;
    let Some((channel_id, author)) = row else { return Err(ApiErr::new("not_found", "Ese mensaje ya no existe")) };
    let access = channel_access(db, user, channel_id).await?;
    if access.guild.is_some() && user != author {
        access.require(perm::MANAGE_MESSAGES, "No tienes permiso para fijar mensajes de otros")?;
    }
    if on {
        let (n,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM messages WHERE channel_id = ? AND pinned_at IS NOT NULL")
                .bind(channel_id)
                .fetch_one(db)
                .await?;
        if n >= 50 {
            return Err(ApiErr::new("limit", "Este canal ya tiene 50 mensajes fijados"));
        }
    }
    sqlx::query("UPDATE messages SET pinned_at = ? WHERE id = ?")
        .bind(on.then(now_ms))
        .bind(message_id)
        .execute(db)
        .await?;
    Ok((load_message(db, message_id).await?, access))
}

pub async fn pins(db: &SqlitePool, user: Id, channel_id: Id) -> Res<Vec<Message>> {
    channel_access(db, user, channel_id).await?;
    let rows = sqlx::query(&format!(
        "{MSG_SELECT} WHERE m.channel_id = ? AND m.pinned_at IS NOT NULL ORDER BY m.pinned_at DESC LIMIT 50"
    ))
    .bind(channel_id)
    .fetch_all(db)
    .await?;
    let mut msgs: Vec<Message> = rows.iter().map(row_message).collect();
    enrich(db, &mut msgs).await?;
    Ok(msgs)
}

/// Busca texto en un servidor (todos sus canales de texto) o en un privado. Máximo 50 resultados.
pub async fn search(db: &SqlitePool, user: Id, guild_id: Option<Id>, channel_id: Option<Id>, query: &str) -> Res<Vec<Message>> {
    let q = query.trim();
    if q.chars().count() < 2 || q.chars().count() > 100 {
        return Err(ApiErr::bad("Escribe entre 2 y 100 letras para buscar"));
    }
    let like = format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    let rows = match (guild_id, channel_id) {
        (Some(g), _) => {
            let gd = guild::get(db, g).await?;
            if !gd.is_member(user) {
                return Err(ApiErr::forbidden("No eres miembro de ese servidor"));
            }
            // Solo en los canales de texto que puede ver (los ids son números: van directo)
            let ids: Vec<String> = gd
                .channels
                .iter()
                .filter(|c| c.kind == ChannelKind::Text && gd.has(user, Some(c.id), perm::VIEW))
                .map(|c| c.id.to_string())
                .collect();
            if ids.is_empty() {
                return Ok(Vec::new());
            }
            sqlx::query(&format!(
                "{MSG_SELECT} WHERE m.channel_id IN ({}) AND m.content LIKE ? ESCAPE '\\' ORDER BY m.id DESC LIMIT 50",
                ids.join(",")
            ))
            .bind(&like)
            .fetch_all(db)
            .await?
        }
        (None, Some(c)) => {
            channel_access(db, user, c).await?;
            sqlx::query(&format!("{MSG_SELECT} WHERE m.channel_id = ? AND m.content LIKE ? ESCAPE '\\' ORDER BY m.id DESC LIMIT 50"))
                .bind(c)
                .bind(&like)
                .fetch_all(db)
                .await?
        }
        _ => return Err(ApiErr::bad("¿Dónde buscar?")),
    };
    let mut msgs: Vec<Message> = rows.iter().map(row_message).collect();
    enrich(db, &mut msgs).await?;
    Ok(msgs)
}

pub async fn set_embed(db: &SqlitePool, message_id: Id, embed: &proto::Embed) -> Res<()> {
    let json = serde_json::to_string(embed).unwrap_or_default();
    sqlx::query("UPDATE messages SET embed = ? WHERE id = ?").bind(json).bind(message_id).execute(db).await?;
    Ok(())
}

