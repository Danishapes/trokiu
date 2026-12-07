//! Emojis propios de cada servidor.

use super::*;

// ---------- emojis propios ----------

pub async fn emoji_create(db: &SqlitePool, me: Id, guild_id: Id, name: &str, file: &str) -> Res<()> {
    let g = guild_with(db, me, guild_id, perm::MANAGE_EMOJIS, "No tienes permiso para gestionar emojis").await?;
    if g.emojis.len() >= 50 {
        return Err(ApiErr::new("limit", "Este servidor ya tiene 50 emojis"));
    }
    let name: String = name.trim().trim_matches(':').to_lowercase();
    if !(2..=32).contains(&name.len()) || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(ApiErr::bad("El nombre del emoji: de 2 a 32 letras, números o _"));
    }
    if proto::emoji_index(&name).is_some() || g.emojis.iter().any(|e| e.name == name) {
        return Err(ApiErr::bad("Ya existe un emoji con ese nombre"));
    }
    let ok: Option<(String,)> = sqlx::query_as("SELECT kind FROM files WHERE id = ? AND owner_id = ? AND gone = 0")
        .bind(file)
        .bind(me)
        .fetch_optional(db)
        .await?;
    if ok.map(|k| k.0) != Some("image".into()) {
        return Err(ApiErr::bad("El emoji tiene que ser una imagen"));
    }
    keep_file(db, file).await?;
    sqlx::query("INSERT INTO emojis (guild_id, name, file_id, created_by, created_at) VALUES (?, ?, ?, ?, ?)")
        .bind(guild_id)
        .bind(&name)
        .bind(file)
        .bind(me)
        .bind(now_ms())
        .execute(db)
        .await?;
    guild::invalidate(guild_id);
    Ok(())
}

/// Devuelve el servidor del emoji borrado.
pub async fn emoji_delete(db: &SqlitePool, me: Id, emoji_id: Id) -> Res<Id> {
    let row: Option<(Id,)> = sqlx::query_as("SELECT guild_id FROM emojis WHERE id = ?").bind(emoji_id).fetch_optional(db).await?;
    let Some((gid,)) = row else { return Err(ApiErr::new("not_found", "Ese emoji ya no existe")) };
    guild_with(db, me, gid, perm::MANAGE_EMOJIS, "No tienes permiso para gestionar emojis").await?;
    sqlx::query("DELETE FROM emojis WHERE id = ?").bind(emoji_id).execute(db).await?;
    guild::invalidate(gid);
    Ok(gid)
}
