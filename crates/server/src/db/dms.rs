//! Mensajes directos.

use super::*;

// ---------- mensajes directos ----------

pub async fn shares_guild(db: &SqlitePool, a: Id, b: Id) -> Res<bool> {
    Ok(sqlx::query(
        "SELECT 1 FROM members x JOIN members y ON y.guild_id = x.guild_id WHERE x.user_id = ? AND y.user_id = ? LIMIT 1",
    )
    .bind(a)
    .bind(b)
    .fetch_optional(db)
    .await?
    .is_some())
}

/// Abre (o crea) la conversación privada con otra persona.
pub async fn open_dm(db: &SqlitePool, user: Id, other: Id) -> Res<Dm> {
    if user == other {
        return Err(ApiErr::bad("No puedes escribirte a ti mismo"));
    }
    if crate::account::blocked_pair(db, user, other).await? {
        return Err(ApiErr::forbidden("No puedes escribirle a esta persona"));
    }
    // Amigos siempre; gente de tus servidores solo si esa persona lo permite
    may_dm(db, user, other).await?;
    let (a, b) = pair(user, other);
    sqlx::query("INSERT OR IGNORE INTO channels (guild_id, name, kind, dm_a, dm_b, created_at) VALUES (NULL, '', 'dm', ?, ?, ?)")
        .bind(a)
        .bind(b)
        .bind(now_ms())
        .execute(db)
        .await?;
    let (channel_id,): (Id,) = sqlx::query_as("SELECT id FROM channels WHERE kind = 'dm' AND dm_a = ? AND dm_b = ?")
        .bind(a)
        .bind(b)
        .fetch_one(db)
        .await?;
    let (last,): (Option<Id>,) = sqlx::query_as("SELECT MAX(id) FROM messages WHERE channel_id = ?")
        .bind(channel_id)
        .fetch_one(db)
        .await?;
    Ok(Dm { channel_id, user: user_by_id(db, other).await?, last_message: last.unwrap_or(0), group: None })
}

pub async fn dms_for(db: &SqlitePool, user: Id) -> Res<Vec<Dm>> {
    let rows = sqlx::query(&format!(
        "SELECT c.id, (SELECT MAX(id) FROM messages WHERE channel_id = c.id) AS last, {USER_COLS}
         FROM channels c JOIN users u ON u.id = CASE WHEN c.dm_a = ?1 THEN c.dm_b ELSE c.dm_a END
         WHERE c.kind = 'dm' AND (c.dm_a = ?1 OR c.dm_b = ?1)
         ORDER BY last DESC NULLS LAST LIMIT 100"
    ))
    .bind(user)
    .fetch_all(db)
    .await?;
    Ok(rows
        .iter()
        .map(|r| Dm { channel_id: r.get(0), last_message: r.get::<Option<Id>, _>(1).unwrap_or(0), user: row_user(r, 2), group: None })
        .collect())
}

/// Privados y grupos, los más recientes primero.
pub async fn dms_and_groups(db: &SqlitePool, user: Id) -> Res<Vec<Dm>> {
    let mut all = dms_for(db, user).await?;
    all.extend(crate::groups::groups_for(db, user).await?);
    all.sort_by_key(|d| std::cmp::Reverse(d.last_message));
    Ok(all)
}
