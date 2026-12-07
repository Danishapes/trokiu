//! Amigos y solicitudes.

use super::*;

// ---------- amigos ----------

pub(super) fn pair(a: Id, b: Id) -> (Id, Id) {
    if a < b { (a, b) } else { (b, a) }
}

pub async fn are_friends(db: &SqlitePool, a: Id, b: Id) -> Res<bool> {
    let (x, y) = pair(a, b);
    Ok(sqlx::query("SELECT 1 FROM friends WHERE a = ? AND b = ?").bind(x).bind(y).fetch_optional(db).await?.is_some())
}

/// Amigos y solicitudes (sin presencia: la pone quien llama).
pub async fn friends_of(db: &SqlitePool, user: Id) -> Res<Vec<(User, FriendState)>> {
    let q = |sql: &str| format!("SELECT {USER_COLS} FROM users u WHERE u.id IN ({sql}) ORDER BY u.username COLLATE NOCASE");
    let mut out = Vec::new();
    for (sql, state) in [
        ("SELECT b FROM friends WHERE a = ?1 UNION SELECT a FROM friends WHERE b = ?1", FriendState::Friend),
        ("SELECT from_id FROM friend_requests WHERE to_id = ?1", FriendState::Incoming),
        ("SELECT to_id FROM friend_requests WHERE from_id = ?1", FriendState::Outgoing),
    ] {
        let rows = sqlx::query(&q(sql)).bind(user).fetch_all(db).await?;
        out.extend(rows.iter().map(|r| (row_user(r, 0), state)));
    }
    Ok(out)
}

/// Manda solicitud. Si la otra persona ya te la había mandado, quedan como amigos.
/// Devuelve (persona, estado nuevo visto desde quien la manda).
pub async fn friend_request(db: &SqlitePool, user: Id, username: &str) -> Res<(User, FriendState)> {
    let target = user_by_name(db, username).await?;
    if target.id == user {
        return Err(ApiErr::bad("No puedes agregarte a ti mismo"));
    }
    if crate::account::blocked_pair(db, user, target.id).await? {
        return Err(ApiErr::forbidden("No se pudo enviar la solicitud a esa persona"));
    }
    if are_friends(db, user, target.id).await? {
        return Err(ApiErr::new("already", format!("Ya eres amigo de {}", target.username)));
    }
    let theirs = sqlx::query("SELECT 1 FROM friend_requests WHERE from_id = ? AND to_id = ?")
        .bind(target.id)
        .bind(user)
        .fetch_optional(db)
        .await?
        .is_some();
    if theirs {
        friend_accept(db, user, target.id).await?;
        return Ok((target, FriendState::Friend));
    }
    // Según la privacidad de la otra persona (cualquiera, gente de sus servidores o nadie)
    may_friend(db, user, target.id).await?;
    let (pending,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM friend_requests WHERE from_id = ?")
        .bind(user)
        .fetch_one(db)
        .await?;
    if pending >= 100 {
        return Err(ApiErr::new("limit", "Tienes demasiadas solicitudes pendientes"));
    }
    sqlx::query("INSERT OR IGNORE INTO friend_requests (from_id, to_id, created_at) VALUES (?, ?, ?)")
        .bind(user)
        .bind(target.id)
        .bind(now_ms())
        .execute(db)
        .await?;
    Ok((target, FriendState::Outgoing))
}

pub async fn friend_accept(db: &SqlitePool, user: Id, other: Id) -> Res<User> {
    let n = sqlx::query("DELETE FROM friend_requests WHERE from_id = ? AND to_id = ?")
        .bind(other)
        .bind(user)
        .execute(db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(ApiErr::new("not_found", "Esa solicitud ya no existe"));
    }
    let (a, b) = pair(user, other);
    sqlx::query("INSERT OR IGNORE INTO friends (a, b, since) VALUES (?, ?, ?)")
        .bind(a)
        .bind(b)
        .bind(now_ms())
        .execute(db)
        .await?;
    user_by_id(db, other).await
}

/// Rechaza/cancela solicitud o elimina la amistad. Devuelve si había algo.
pub async fn friend_remove(db: &SqlitePool, user: Id, other: Id) -> Res<bool> {
    let (a, b) = pair(user, other);
    let mut n = sqlx::query("DELETE FROM friends WHERE a = ? AND b = ?").bind(a).bind(b).execute(db).await?.rows_affected();
    n += sqlx::query("DELETE FROM friend_requests WHERE (from_id = ?1 AND to_id = ?2) OR (from_id = ?2 AND to_id = ?1)")
        .bind(user)
        .bind(other)
        .execute(db)
        .await?
        .rows_affected();
    Ok(n > 0)
}
