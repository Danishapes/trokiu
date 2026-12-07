//! Avisos de llamada guardados como mensajes del privado o grupo
//! ("Nico inició una llamada", "Llamada perdida", "duró 5 minutos").

use proto::CallInfo;

use super::*;

fn to_json(info: &CallInfo) -> String {
    serde_json::to_string(info).unwrap_or_else(|_| "{}".into())
}

/// Empieza una llamada: deja el aviso en el chat.
pub async fn call_start(db: &SqlitePool, author: &User, channel: Id, info: &CallInfo) -> Res<Message> {
    let id = sqlx::query("INSERT INTO messages (channel_id, author_id, content, created_at, call) VALUES (?, ?, '', ?, ?)")
        .bind(channel)
        .bind(author.id)
        .bind(now_ms())
        .bind(to_json(info))
        .execute(db)
        .await?
        .last_insert_rowid();
    // Quien llama ya "leyó" su propio aviso
    mark_read_at(db, author.id, channel, id).await?;
    load_message(db, id).await
}

/// Alguien entró o la llamada terminó.
pub async fn call_update(db: &SqlitePool, message: Id, info: &CallInfo) -> Res<Message> {
    sqlx::query("UPDATE messages SET call = ? WHERE id = ?").bind(to_json(info)).bind(message).execute(db).await?;
    load_message(db, message).await
}

/// Al arrancar el servidor no hay nadie en llamada: cierra las que quedaron abiertas.
pub async fn close_open_calls(db: &SqlitePool) -> Res<u64> {
    let rows: Vec<(Id, String)> =
        sqlx::query_as("SELECT id, call FROM messages WHERE call IS NOT NULL AND call NOT LIKE '%ended_at%'")
            .fetch_all(db)
            .await?;
    let now = now_ms();
    for (id, json) in &rows {
        let mut info: CallInfo = serde_json::from_str(json).unwrap_or_default();
        info.ended_at = Some(now);
        sqlx::query("UPDATE messages SET call = ? WHERE id = ?").bind(to_json(&info)).bind(id).execute(db).await?;
    }
    Ok(rows.len() as u64)
}
