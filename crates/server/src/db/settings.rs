//! Ajustes de la cuenta (v0.9.4): privacidad, perfil completo, foto por servidor,
//! dispositivos con sesión y emojis de cualquier servidor.

use sha1::{Digest, Sha1};
use trokiu_proto::{Emoji, Privacy, ProfileExtra, SessionInfo};

use super::*;

// ---------- privacidad ----------

pub async fn privacy(db: &SqlitePool, user: Id) -> Res<Privacy> {
    let (dm, fr): (i64, i64) = sqlx::query_as("SELECT dm_servers, friend_policy FROM users WHERE id = ?")
        .bind(user)
        .fetch_one(db)
        .await?;
    Ok(Privacy { dm_from_servers: dm != 0, friend_requests: fr.clamp(0, 2) as u8 })
}

pub async fn set_privacy(db: &SqlitePool, user: Id, p: Privacy) -> Res<Privacy> {
    sqlx::query("UPDATE users SET dm_servers = ?, friend_policy = ? WHERE id = ?")
        .bind(p.dm_from_servers as i64)
        .bind(p.friend_requests.min(2) as i64)
        .bind(user)
        .execute(db)
        .await?;
    privacy(db, user).await
}

/// ¿`from` puede escribirle por privado a `to`? (amigos siempre; si no, según la privacidad de `to`)
pub async fn may_dm(db: &SqlitePool, from: Id, to: Id) -> Res<()> {
    if are_friends(db, from, to).await? {
        return Ok(());
    }
    if !shares_guild(db, from, to).await? {
        return Err(ApiErr::forbidden("Solo puedes escribirle a tus amigos o a gente de tus servidores"));
    }
    if !privacy(db, to).await?.dm_from_servers {
        return Err(ApiErr::forbidden("Esta persona solo recibe mensajes privados de sus amigos"));
    }
    Ok(())
}

/// ¿`from` puede mandarle solicitud de amistad a `to`?
pub async fn may_friend(db: &SqlitePool, from: Id, to: Id) -> Res<()> {
    match privacy(db, to).await?.friend_requests {
        0 => Ok(()),
        1 if shares_guild(db, from, to).await? => Ok(()),
        1 => Err(ApiErr::forbidden("Esta persona solo acepta solicitudes de gente de sus servidores")),
        _ => Err(ApiErr::forbidden("Esta persona no está aceptando solicitudes de amistad")),
    }
}

// ---------- perfil completo ----------

async fn check_image(db: &SqlitePool, user: Id, file: &str, what: &str) -> Res<()> {
    let ok: Option<(String,)> = sqlx::query_as("SELECT kind FROM files WHERE id = ? AND owner_id = ?")
        .bind(file)
        .bind(user)
        .fetch_optional(db)
        .await?;
    if ok.map(|k| k.0) != Some("image".into()) {
        return Err(ApiErr::new("invalid", format!("{what} tiene que ser una imagen")));
    }
    keep_file(db, file).await
}

pub async fn profile_extra(db: &SqlitePool, user: Id) -> Res<ProfileExtra> {
    let (bio, pronouns, banner, accent): (String, String, Option<String>, Option<i64>) =
        sqlx::query_as("SELECT bio, pronouns, banner, accent FROM users WHERE id = ?")
            .bind(user)
            .fetch_one(db)
            .await?;
    Ok(ProfileExtra { bio, pronouns, banner, accent: accent.map(|a| (a & 0xFF_FFFF) as u32) })
}

pub async fn set_profile_extra(db: &SqlitePool, user: Id, p: ProfileExtra) -> Res<ProfileExtra> {
    let bio = p.bio.trim();
    let pronouns = p.pronouns.trim();
    if bio.chars().count() > proto::MAX_BIO_CHARS {
        return Err(ApiErr::new("invalid", format!("El \"sobre mí\" puede tener hasta {} caracteres", proto::MAX_BIO_CHARS)));
    }
    if pronouns.chars().count() > proto::MAX_PRONOUNS_CHARS || pronouns.contains('\n') {
        return Err(ApiErr::bad("Los pronombres son demasiado largos"));
    }
    if let Some(b) = &p.banner {
        check_image(db, user, b, "El banner").await?;
    }
    sqlx::query("UPDATE users SET bio = ?, pronouns = ?, banner = ?, accent = ? WHERE id = ?")
        .bind(bio)
        .bind(pronouns)
        .bind(&p.banner)
        .bind(p.accent.map(|a| (a & 0xFF_FFFF) as i64))
        .bind(user)
        .execute(db)
        .await?;
    profile_extra(db, user).await
}

/// Foto propia en un servidor (None = la de siempre).
pub async fn set_guild_avatar(db: &SqlitePool, guild_id: Id, user: Id, avatar: Option<&str>) -> Res<()> {
    if let Some(a) = avatar {
        check_image(db, user, a, "La foto").await?;
    }
    let done = sqlx::query("UPDATE members SET avatar = ? WHERE guild_id = ? AND user_id = ?")
        .bind(avatar)
        .bind(guild_id)
        .bind(user)
        .execute(db)
        .await?
        .rows_affected();
    if done == 0 {
        return Err(ApiErr::forbidden("No estás en ese servidor"));
    }
    guild::invalidate(guild_id);
    Ok(())
}

// ---------- emojis de cualquier servidor ----------

/// Datos de emojis por id (para mostrar los de servidores donde no estás).
pub async fn emojis_by_ids(db: &SqlitePool, ids: &[Id]) -> Res<Vec<Emoji>> {
    let mut out = Vec::new();
    for id in ids.iter().take(50) {
        let row: Option<(Id, String, String)> = sqlx::query_as("SELECT id, name, file_id FROM emojis WHERE id = ?")
            .bind(id)
            .fetch_optional(db)
            .await?;
        if let Some((id, name, file)) = row {
            out.push(Emoji { id, name, file });
        }
    }
    Ok(out)
}

/// Puedes usar un emoji de servidor si estás en ese servidor (sirve en cualquier chat).
pub async fn emoji_usable(db: &SqlitePool, user: Id, emoji: Id) -> Res<bool> {
    Ok(sqlx::query("SELECT 1 FROM emojis e JOIN members m ON m.guild_id = e.guild_id WHERE e.id = ? AND m.user_id = ?")
        .bind(emoji)
        .bind(user)
        .fetch_optional(db)
        .await?
        .is_some())
}

// ---------- dispositivos ----------

/// Identificador público de una sesión (no permite entrar con él).
pub fn session_id(token: &str) -> String {
    let d = Sha1::digest(token.as_bytes());
    d.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Al entrar: guarda desde qué dispositivo y cuándo.
pub async fn touch_session(db: &SqlitePool, token: &str, device: &str) -> Res<()> {
    let device: String = device.chars().filter(|c| !c.is_control()).take(60).collect();
    sqlx::query("UPDATE sessions SET last_seen = ?, device = CASE WHEN ? = '' THEN device ELSE ? END WHERE token = ?")
        .bind(now_ms())
        .bind(&device)
        .bind(&device)
        .bind(token)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn sessions(db: &SqlitePool, user: Id, current: &str) -> Res<Vec<SessionInfo>> {
    let rows: Vec<(String, String, i64, i64)> =
        sqlx::query_as("SELECT token, device, created_at, last_seen FROM sessions WHERE user_id = ? ORDER BY last_seen DESC")
            .bind(user)
            .fetch_all(db)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(token, device, created_at, last_seen)| SessionInfo {
            id: session_id(&token),
            device: if device.is_empty() { "Dispositivo sin nombre".into() } else { device },
            created_at,
            last_seen,
            current: token == current,
        })
        .collect())
}

/// Cierra la sesión de un dispositivo. Devuelve su identificador si existía.
pub async fn revoke_session(db: &SqlitePool, user: Id, id: &str, current: &str) -> Res<String> {
    if session_id(current) == id {
        return Err(ApiErr::bad("Para cerrar la sesión de este dispositivo usa \"Cerrar sesión\""));
    }
    let tokens: Vec<(String,)> = sqlx::query_as("SELECT token FROM sessions WHERE user_id = ?")
        .bind(user)
        .fetch_all(db)
        .await?;
    let Some((token,)) = tokens.into_iter().find(|(t,)| session_id(t) == id) else {
        return Err(ApiErr::new("not_found", "Esa sesión ya estaba cerrada"));
    };
    sqlx::query("DELETE FROM sessions WHERE token = ?").bind(&token).execute(db).await?;
    Ok(id.to_owned())
}

#[cfg(test)]
mod tests {
    use super::session_id;

    #[test]
    fn session_ids_are_short_and_stable() {
        let a = session_id("abc");
        assert_eq!(a.len(), 16);
        assert_eq!(a, session_id("abc"));
        assert_ne!(a, session_id("abd"));
    }
}

/// Ajustes que viajan con la cuenta (JSON que arma la app).
pub async fn synced(db: &SqlitePool, user: Id) -> Res<String> {
    let row: Option<(String,)> = sqlx::query_as("SELECT synced FROM users WHERE id = ?").bind(user).fetch_optional(db).await?;
    Ok(row.map(|r| r.0).unwrap_or_default())
}

pub async fn set_synced(db: &SqlitePool, user: Id, data: &str) -> Res<()> {
    if data.len() > 64 * 1024 || serde_json::from_str::<serde_json::Value>(data).map_or(true, |v| !v.is_object()) {
        return Err(ApiErr::bad("Ajustes no válidos"));
    }
    sqlx::query("UPDATE users SET synced = ? WHERE id = ?").bind(data).bind(user).execute(db).await?;
    Ok(())
}
