//! Hasta dónde leyó cada persona en cada canal o privado. Así los números de
//! "sin leer" siguen ahí aunque cierres la app o entres desde otro dispositivo.
//!
//! Sin fila guardada = nunca abrió ese canal: cuenta todo lo que hay (sirve para
//! privados y canales nuevos). Al entrar a un servidor se marca todo como leído.

use proto::UnreadInfo;

use super::*;

/// Mensajes sin leer (de otros) en esos canales, y cuántos te mencionan.
pub async fn unread_for(db: &SqlitePool, user: &User, channels: &[Id]) -> Res<Vec<UnreadInfo>> {
    if channels.is_empty() {
        return Ok(Vec::new());
    }
    let list = channels.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(",");
    let name = user.username.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    let rows: Vec<(Id, i64, i64)> = sqlx::query_as(&format!(
        "SELECT m.channel_id, COUNT(*),
                SUM(CASE WHEN m.mention_all != 0 OR m.content LIKE ? ESCAPE '\\' THEN 1 ELSE 0 END)
         FROM messages m
         LEFT JOIN read_state r ON r.user_id = ? AND r.channel_id = m.channel_id
         WHERE m.channel_id IN ({list}) AND m.id > COALESCE(r.last_read, 0) AND m.author_id != ?
         GROUP BY m.channel_id"
    ))
    .bind(format!("%@{name}%"))
    .bind(user.id)
    .bind(user.id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(channel_id, count, mentions)| UnreadInfo {
            channel_id,
            count: count.clamp(0, 9999) as u32,
            mentions: mentions.clamp(0, 9999) as u32,
        })
        .collect())
}

/// Leído hasta lo último que hay en ese canal.
pub async fn mark_read(db: &SqlitePool, user: Id, channel: Id) -> Res<()> {
    sqlx::query(
        "INSERT INTO read_state (user_id, channel_id, last_read)
         VALUES (?, ?, COALESCE((SELECT MAX(id) FROM messages WHERE channel_id = ?), 0))
         ON CONFLICT (user_id, channel_id) DO UPDATE SET last_read = MAX(last_read, excluded.last_read)",
    )
    .bind(user)
    .bind(channel)
    .bind(channel)
    .execute(db)
    .await?;
    Ok(())
}

/// Leído hasta ese mensaje (p. ej. el que acabas de escribir).
pub async fn mark_read_at(db: &SqlitePool, user: Id, channel: Id, message: Id) -> Res<()> {
    sqlx::query(
        "INSERT INTO read_state (user_id, channel_id, last_read) VALUES (?, ?, ?)
         ON CONFLICT (user_id, channel_id) DO UPDATE SET last_read = MAX(last_read, excluded.last_read)",
    )
    .bind(user)
    .bind(channel)
    .bind(message)
    .execute(db)
    .await?;
    Ok(())
}

/// Al entrar a un servidor, lo que ya había no cuenta como "sin leer".
pub async fn mark_guild_read(db: &SqlitePool, user: Id, guild: Id) -> Res<()> {
    sqlx::query(
        "INSERT INTO read_state (user_id, channel_id, last_read)
         SELECT ?, c.id, COALESCE((SELECT MAX(m.id) FROM messages m WHERE m.channel_id = c.id), 0)
         FROM channels c WHERE c.guild_id = ?
         ON CONFLICT (user_id, channel_id) DO UPDATE SET last_read = MAX(last_read, excluded.last_read)",
    )
    .bind(user)
    .bind(guild)
    .execute(db)
    .await?;
    Ok(())
}

/// Marcar como no leído desde ese mensaje: lo leído queda justo antes.
pub async fn mark_unread(db: &SqlitePool, user: Id, channel: Id, message: Id) -> Res<()> {
    sqlx::query(
        "INSERT INTO read_state (user_id, channel_id, last_read) VALUES (?, ?, ?)
         ON CONFLICT (user_id, channel_id) DO UPDATE SET last_read = excluded.last_read",
    )
    .bind(user)
    .bind(channel)
    .bind(message - 1)
    .execute(db)
    .await?;
    Ok(())
}
