//! Servidores y canales.

use super::*;

// ---------- servidores y canales ----------

/// Los servidores del usuario, cada uno como lo ve él.
pub async fn guilds_for(db: &SqlitePool, user: Id) -> Res<Vec<Guild>> {
    let ids: Vec<(Id,)> = sqlx::query_as("SELECT guild_id FROM members WHERE user_id = ? ORDER BY joined_at")
        .bind(user)
        .fetch_all(db)
        .await?;
    let mut out = Vec::with_capacity(ids.len());
    for (g,) in ids {
        out.push(guild::get(db, g).await?.view(user));
    }
    Ok(out)
}

/// Carga el servidor y exige un permiso.
pub async fn guild_with(db: &SqlitePool, user: Id, guild_id: Id, p: u64, msg: &'static str) -> Res<Arc<GuildData>> {
    let g = guild::get(db, guild_id).await?;
    g.require(user, None, p, msg)?;
    Ok(g)
}

pub async fn set_guild_icon(db: &SqlitePool, user: Id, guild_id: Id, icon: Option<&str>) -> Res<()> {
    guild_with(db, user, guild_id, perm::MANAGE_GUILD, "No tienes permiso para cambiar el ícono").await?;
    if let Some(i) = icon {
        let ok: Option<(String,)> = sqlx::query_as("SELECT kind FROM files WHERE id = ? AND owner_id = ? AND gone = 0")
            .bind(i)
            .bind(user)
            .fetch_optional(db)
            .await?;
        if ok.map(|k| k.0) != Some("image".into()) {
            return Err(ApiErr::bad("El ícono tiene que ser una imagen"));
        }
        keep_file(db, i).await?;
    }
    sqlx::query("UPDATE guilds SET icon = ? WHERE id = ?").bind(icon).bind(guild_id).execute(db).await?;
    guild::invalidate(guild_id);
    Ok(())
}

/// Comprueba que un archivo subido por `user` es una imagen y lo deja guardado para siempre.
pub async fn keep_image(db: &SqlitePool, user: Id, file: &str, what: &'static str) -> Res<()> {
    let ok: Option<(String,)> = sqlx::query_as("SELECT kind FROM files WHERE id = ? AND owner_id = ? AND gone = 0")
        .bind(file)
        .bind(user)
        .fetch_optional(db)
        .await?;
    if ok.map(|k| k.0) != Some("image".into()) {
        return Err(ApiErr::bad(what));
    }
    keep_file(db, file).await
}

pub async fn set_guild_banner(db: &SqlitePool, user: Id, guild_id: Id, banner: Option<&str>) -> Res<()> {
    guild_with(db, user, guild_id, perm::MANAGE_GUILD, "No tienes permiso para cambiar el banner").await?;
    if let Some(b) = banner {
        keep_image(db, user, b, "El banner tiene que ser una imagen").await?;
    }
    sqlx::query("UPDATE guilds SET banner = ? WHERE id = ?").bind(banner).bind(guild_id).execute(db).await?;
    guild::invalidate(guild_id);
    Ok(())
}

pub async fn set_guild_description(db: &SqlitePool, user: Id, guild_id: Id, text: &str) -> Res<()> {
    guild_with(db, user, guild_id, perm::MANAGE_GUILD, "No tienes permiso para cambiar la descripción").await?;
    let text: String = text.trim().chars().filter(|c| *c == '\n' || !c.is_control()).collect();
    if text.chars().count() > 300 {
        return Err(ApiErr::bad("La descripción es muy larga (máx. 300)"));
    }
    sqlx::query("UPDATE guilds SET description = ? WHERE id = ?").bind(&text).bind(guild_id).execute(db).await?;
    guild::invalidate(guild_id);
    Ok(())
}

/// Servidor y tipo de un canal de servidor.
pub async fn guild_channel(db: &SqlitePool, channel_id: Id) -> Res<(Id, ChannelKind)> {
    let row: Option<(Option<Id>, String)> = sqlx::query_as("SELECT guild_id, kind FROM channels WHERE id = ?")
        .bind(channel_id)
        .fetch_optional(db)
        .await?;
    match row {
        Some((Some(g), kind)) => Ok((g, ChannelKind::from_db(&kind))),
        _ => Err(ApiErr::new("not_found", "Ese canal ya no existe")),
    }
}

pub(super) fn clean_name_for(kind: ChannelKind, name: &str) -> Res<String> {
    match kind {
        ChannelKind::Voice => proto::clean_voice_name(name),
        _ => proto::clean_channel_name(name),
    }
    .map_err(ApiErr::bad)
}

/// Renombra un canal de servidor. Devuelve el servidor.
pub async fn rename_channel(db: &SqlitePool, user: Id, channel_id: Id, name: &str) -> Res<Id> {
    let (guild_id, kind) = guild_channel(db, channel_id).await?;
    guild::get(db, guild_id).await?.require(user, Some(channel_id), perm::MANAGE_CHANNELS, "No puedes editar ese canal")?;
    let name = clean_name_for(kind, name)?;
    sqlx::query("UPDATE channels SET name = ? WHERE id = ?").bind(&name).bind(channel_id).execute(db).await?;
    guild::invalidate(guild_id);
    Ok(guild_id)
}

pub async fn create_guild(db: &SqlitePool, owner: Id, name: &str, template: &str) -> Res<Guild> {
    let name = proto::clean_guild_name(name).map_err(ApiErr::bad)?;
    let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM guilds WHERE owner_id = ?")
        .bind(owner)
        .fetch_one(db)
        .await?;
    if count.0 >= 25 {
        return Err(ApiErr::new("limit", "Ya tienes 25 servidores creados"));
    }
    let now = now_ms();
    let mut tx = db.begin().await?;
    let guild_id = sqlx::query("INSERT INTO guilds (name, owner_id, invite, created_at) VALUES (?, ?, ?, ?)")
        .bind(&name)
        .bind(owner)
        .bind(new_invite())
        .bind(now)
        .execute(&mut *tx)
        .await?
        .last_insert_rowid();
    sqlx::query("INSERT INTO members (guild_id, user_id, joined_at) VALUES (?, ?, ?)")
        .bind(guild_id)
        .bind(owner)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    // Categorías y canales de la plantilla elegida (la vacía: general + Sala de voz)
    let mut position = 0i64;
    for (i, (cat, channels)) in proto::template(template).categories.iter().enumerate() {
        let cat_id = sqlx::query("INSERT INTO categories (guild_id, name, position) VALUES (?, ?, ?)")
            .bind(guild_id)
            .bind(cat)
            .bind(i as i64)
            .execute(&mut *tx)
            .await?
            .last_insert_rowid();
        for (name, kind) in channels.iter() {
            position += 1;
            sqlx::query(
                "INSERT INTO channels (guild_id, name, kind, created_at, parent_id, position) VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(guild_id)
            .bind(name)
            .bind(kind.as_str())
            .bind(now)
            .bind(cat_id)
            .bind(position)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(guild::get(db, guild_id).await?.view(owner))
}

/// Devuelve el servidor (como lo ve el usuario) y si es nuevo en él.
pub async fn join_guild(db: &SqlitePool, user: Id, invite: &str) -> Res<(Guild, bool)> {
    let row: Option<(Id,)> = sqlx::query_as("SELECT id FROM guilds WHERE invite = ?")
        .bind(invite.trim())
        .fetch_optional(db)
        .await?;
    let Some((guild_id,)) = row else {
        return Err(ApiErr::new("bad_invite", "Ese código de invitación no existe"));
    };
    let banned: Option<(i64,)> = sqlx::query_as("SELECT 1 FROM bans WHERE guild_id = ? AND user_id = ?")
        .bind(guild_id)
        .bind(user)
        .fetch_optional(db)
        .await?;
    if banned.is_some() {
        return Err(ApiErr::forbidden("Te banearon de ese servidor"));
    }
    let added = sqlx::query("INSERT OR IGNORE INTO members (guild_id, user_id, joined_at) VALUES (?, ?, ?)")
        .bind(guild_id)
        .bind(user)
        .bind(now_ms())
        .execute(db)
        .await?
        .rows_affected()
        > 0;
    if added {
        guild::invalidate(guild_id);
    }
    Ok((guild::get(db, guild_id).await?.view(user), added))
}

pub async fn rename_guild(db: &SqlitePool, user: Id, guild_id: Id, name: &str) -> Res<()> {
    guild_with(db, user, guild_id, perm::MANAGE_GUILD, "No tienes permiso para cambiar el nombre").await?;
    let name = proto::clean_guild_name(name).map_err(ApiErr::bad)?;
    sqlx::query("UPDATE guilds SET name = ? WHERE id = ?").bind(&name).bind(guild_id).execute(db).await?;
    guild::invalidate(guild_id);
    Ok(())
}

pub async fn new_guild_invite(db: &SqlitePool, user: Id, guild_id: Id) -> Res<()> {
    guild_with(db, user, guild_id, perm::MANAGE_GUILD, "No tienes permiso para cambiar la invitación").await?;
    sqlx::query("UPDATE guilds SET invite = ? WHERE id = ?").bind(new_invite()).bind(guild_id).execute(db).await?;
    guild::invalidate(guild_id);
    Ok(())
}

pub async fn create_channel(
    db: &SqlitePool,
    user: Id,
    guild_id: Id,
    name: &str,
    kind: ChannelKind,
    parent_id: Option<Id>,
) -> Res<Id> {
    let g = guild_with(db, user, guild_id, perm::MANAGE_CHANNELS, "No tienes permiso para crear canales").await?;
    if kind == ChannelKind::Dm {
        return Err(ApiErr::bad("Tipo de canal no válido"));
    }
    let name = clean_name_for(kind, name)?;
    if g.channels.len() >= 100 {
        return Err(ApiErr::new("limit", "Este servidor ya tiene 100 canales"));
    }
    if let Some(p) = parent_id {
        if !g.categories.iter().any(|c| c.id == p) {
            return Err(ApiErr::bad("Esa categoría no existe"));
        }
    }
    let position = g.channels.iter().map(|c| c.position).max().unwrap_or(0) + 1;
    let id = sqlx::query(
        "INSERT INTO channels (guild_id, name, kind, created_at, parent_id, position) VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(guild_id)
    .bind(&name)
    .bind(kind.as_str())
    .bind(now_ms())
    .bind(parent_id)
    .bind(position)
    .execute(db)
    .await?
    .last_insert_rowid();
    guild::invalidate(guild_id);
    Ok(id)
}

/// Borra un canal de un servidor. Devuelve el servidor.
pub async fn delete_channel(db: &SqlitePool, user: Id, channel_id: Id) -> Res<Id> {
    let (guild_id, kind) = guild_channel(db, channel_id).await?;
    let g = guild_with(db, user, guild_id, perm::MANAGE_CHANNELS, "No tienes permiso para borrar canales").await?;
    if kind == ChannelKind::Text && g.channels.iter().filter(|c| c.kind == ChannelKind::Text).count() <= 1 {
        return Err(ApiErr::bad("El servidor necesita al menos un canal de texto"));
    }
    sqlx::query("DELETE FROM channels WHERE id = ?").bind(channel_id).execute(db).await?;
    guild::invalidate(guild_id);
    Ok(guild_id)
}

/// Saca a alguien del servidor (expulsar) o te sales tú. Devuelve si estaba.
pub async fn remove_member(db: &SqlitePool, actor: Id, guild_id: Id, target: Id) -> Res<bool> {
    let g = guild::get(db, guild_id).await?;
    if target == g.owner_id {
        if actor == target {
            return Err(ApiErr::bad("El dueño no puede salir: puede borrar el servidor"));
        }
        return Err(ApiErr::forbidden("No puedes expulsar al dueño del servidor"));
    }
    if actor != target {
        g.require(actor, None, perm::KICK, "No tienes permiso para expulsar")?;
        g.require_outranks(actor, target)?;
    }
    let n = sqlx::query("DELETE FROM members WHERE guild_id = ? AND user_id = ?")
        .bind(guild_id)
        .bind(target)
        .execute(db)
        .await?
        .rows_affected();
    guild::invalidate(guild_id);
    Ok(n > 0)
}

/// Borra el servidor completo (solo el dueño). Devuelve quiénes eran miembros.
pub async fn delete_guild(db: &SqlitePool, user: Id, guild_id: Id) -> Res<Vec<Id>> {
    let g = guild::get(db, guild_id).await?;
    if g.owner_id != user {
        return Err(ApiErr::forbidden("Solo el dueño puede borrar el servidor"));
    }
    sqlx::query("DELETE FROM guilds WHERE id = ?").bind(guild_id).execute(db).await?;
    guild::invalidate(guild_id);
    Ok(g.member_ids())
}

pub async fn guild_name(db: &SqlitePool, guild_id: Id) -> Res<String> {
    Ok(guild::get(db, guild_id).await?.name.clone())
}

/// Miembros del servidor con sus roles y apodos (solo si quien pregunta es miembro).
pub async fn guild_members(db: &SqlitePool, user: Id, guild_id: Id) -> Res<Vec<(User, MemberInfo)>> {
    let g = guild::get(db, guild_id).await?;
    if !g.is_member(user) {
        return Err(ApiErr::forbidden("No eres miembro de ese servidor"));
    }
    let rows = sqlx::query(&format!(
        "SELECT {USER_COLS} FROM members m JOIN users u ON u.id = m.user_id
         WHERE m.guild_id = ? ORDER BY u.username COLLATE NOCASE"
    ))
    .bind(guild_id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .iter()
        .map(|r| {
            let u = row_user(r, 0);
            let info = g.members.get(&u.id).cloned().unwrap_or_default();
            (u, info)
        })
        .collect())
}

pub async fn member_ids(db: &SqlitePool, guild_id: Id) -> Res<Vec<Id>> {
    Ok(guild::get(db, guild_id).await?.member_ids())
}

/// Todos los que deben enterarse de cambios del usuario (presencia, foto):
/// quienes comparten servidor con él y sus amigos.
pub async fn related_ids(db: &SqlitePool, user: Id) -> Res<Vec<Id>> {
    let rows: Vec<(Id,)> = sqlx::query_as(
        "SELECT b.user_id FROM members a JOIN members b ON b.guild_id = a.guild_id
           WHERE a.user_id = ?1 AND b.user_id != ?1
         UNION SELECT b FROM friends WHERE a = ?1
         UNION SELECT a FROM friends WHERE b = ?1
         UNION SELECT to_id FROM friend_requests WHERE from_id = ?1
         UNION SELECT from_id FROM friend_requests WHERE to_id = ?1",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|r| r.0).collect())
}

/// Ceder el servidor a otro miembro (solo el dueño). Devuelve el nombre del servidor.
pub async fn transfer_guild(db: &SqlitePool, user: Id, guild_id: Id, to: Id) -> Res<String> {
    let g = guild::get(db, guild_id).await?;
    if g.owner_id != user {
        return Err(ApiErr::forbidden("Solo el dueño puede ceder el servidor"));
    }
    if to == user || !g.is_member(to) {
        return Err(ApiErr::bad("Esa persona no está en el servidor"));
    }
    let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM guilds WHERE owner_id = ?").bind(to).fetch_one(db).await?;
    if count.0 >= 25 {
        return Err(ApiErr::new("limit", "Esa persona ya tiene 25 servidores"));
    }
    sqlx::query("UPDATE guilds SET owner_id = ? WHERE id = ?").bind(to).bind(guild_id).execute(db).await?;
    guild::invalidate(guild_id);
    Ok(g.name.clone())
}
