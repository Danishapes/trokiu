//! Archivos guardados.

use super::*;

// ---------- archivos ----------

pub async fn save_file(db: &SqlitePool, owner: Id, a: &Attachment) -> Res<()> {
    sqlx::query(
        "INSERT INTO files (id, owner_id, name, size, kind, width, height, created_at, expires_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&a.id)
    .bind(owner)
    .bind(&a.name)
    .bind(a.size as i64)
    .bind(if a.kind == AttachKind::Image { "image" } else { "file" })
    .bind(a.width as i64)
    .bind(a.height as i64)
    .bind(now_ms())
    .bind(a.expires_at)
    .execute(db)
    .await?;
    Ok(())
}

/// (nombre, ¿es imagen?) si el archivo existe y no caducó.
pub async fn file_meta(db: &SqlitePool, id: &str) -> Res<Option<(String, bool)>> {
    let row: Option<(String, String)> = sqlx::query_as("SELECT name, kind FROM files WHERE id = ? AND gone = 0")
        .bind(id)
        .fetch_optional(db)
        .await?;
    Ok(row.map(|(n, k)| (n, k == "image")))
}

/// Espacio que ocupan ahora los archivos grandes.
pub async fn big_files_total(db: &SqlitePool) -> Res<u64> {
    let (n,): (i64,) = sqlx::query_as("SELECT COALESCE(SUM(size), 0) FROM files WHERE gone = 0 AND size > ?")
        .bind(proto::SMALL_FILE as i64)
        .fetch_one(db)
        .await?;
    Ok(n as u64)
}

/// Archivos cuya fecha ya pasó (se borran del disco y quedan marcados).
pub async fn expired_files(db: &SqlitePool) -> Res<Vec<String>> {
    let rows: Vec<(String,)> =
        sqlx::query_as("SELECT id FROM files WHERE expires_at > 0 AND expires_at < ? AND gone = 0 LIMIT 500")
            .bind(now_ms())
            .fetch_all(db)
            .await?;
    Ok(rows.into_iter().map(|r| r.0).collect())
}

pub async fn mark_gone(db: &SqlitePool, id: &str) -> Res<()> {
    sqlx::query("UPDATE files SET gone = 1 WHERE id = ?").bind(id).execute(db).await?;
    Ok(())
}

/// Usuario dueño de una sesión (para subir archivos por HTTP).
pub async fn user_for_token(db: &SqlitePool, token: &str) -> Res<Id> {
    let row: Option<(Id,)> = sqlx::query_as("SELECT user_id FROM sessions WHERE token = ?")
        .bind(token)
        .fetch_optional(db)
        .await?;
    row.map(|r| r.0).ok_or_else(|| ApiErr::new("bad_token", "Sesión no válida"))
}
