//! Cuenta y seguridad: verificación en 2 pasos (TOTP, como Google Authenticator),
//! cambiar contraseña o usuario, cerrar las demás sesiones y bloquear gente.

use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use hmac::{Hmac, Mac};
use sha1::Sha1;
use sqlx::SqlitePool;
use trokiu_proto::{self as proto, Id, User};

use crate::db::{ApiErr, Res, USER_COLS, now_ms, random_bytes, row_user, user_by_id};

// ---------- TOTP (RFC 6238): códigos de 6 dígitos que cambian cada 30 s ----------

const B32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

pub fn base32(data: &[u8]) -> String {
    let mut out = String::new();
    let mut buf: u32 = 0;
    let mut bits = 0;
    for &b in data {
        buf = (buf << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            out.push(B32[((buf >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        out.push(B32[((buf << (5 - bits)) & 31) as usize] as char);
    }
    out
}

pub fn unbase32(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf: u32 = 0;
    let mut bits = 0;
    for c in s.chars().filter(|c| !c.is_whitespace() && *c != '=') {
        let v = B32.iter().position(|&x| x as char == c.to_ascii_uppercase())? as u32;
        buf = (buf << 5) | v;
        bits += 5;
        if bits >= 8 {
            out.push((buf >> (bits - 8)) as u8);
            bits -= 8;
        }
    }
    Some(out)
}

fn hotp(secret: &[u8], counter: u64) -> u32 {
    let mut mac = Hmac::<Sha1>::new_from_slice(secret).expect("HMAC acepta cualquier llave");
    mac.update(&counter.to_be_bytes());
    let r = mac.finalize().into_bytes();
    let off = (r[19] & 0xf) as usize;
    let bin = ((r[off] as u32 & 0x7f) << 24) | ((r[off + 1] as u32) << 16) | ((r[off + 2] as u32) << 8) | r[off + 3] as u32;
    bin % 1_000_000
}

/// ¿El código vale ahora? (se acepta el de 30 s antes o después, por relojes desfasados)
pub fn totp_ok(secret_b32: &str, code: &str, now_secs: u64) -> bool {
    let code: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
    let (Ok(n), Some(secret)) = (code.parse::<u32>(), unbase32(secret_b32)) else { return false };
    if code.len() != 6 || secret.is_empty() {
        return false;
    }
    let t = now_secs / 30;
    [t.wrapping_sub(1), t, t + 1].iter().any(|&c| hotp(&secret, c) == n)
}

fn now_secs() -> u64 {
    (now_ms() / 1000) as u64
}

pub async fn totp_on(db: &SqlitePool, user: Id) -> Res<bool> {
    let (on,): (bool,) = sqlx::query_as("SELECT totp_on FROM users WHERE id = ?").bind(user).fetch_one(db).await?;
    Ok(on)
}

/// Al iniciar sesión: si la cuenta tiene verificación en 2 pasos, exige el código.
pub async fn check_login(db: &SqlitePool, user: Id, code: Option<&str>) -> Res<()> {
    let row: (bool, Option<String>) =
        sqlx::query_as("SELECT totp_on, totp_secret FROM users WHERE id = ?").bind(user).fetch_one(db).await?;
    let (true, Some(secret)) = row else { return Ok(()) };
    match code {
        None | Some("") => Err(ApiErr::new("totp_required", "Escribe el código de tu app de verificación")),
        Some(c) if totp_ok(&secret, c, now_secs()) => Ok(()),
        Some(_) => Err(ApiErr::new("totp_bad", "Ese código no es correcto (o ya cambió)")),
    }
}

/// Nuevo secreto (todavía no activo): (secreto, enlace otpauth para el QR).
pub async fn totp_setup(db: &SqlitePool, user: &User) -> Res<(String, String)> {
    let secret = base32(&random_bytes::<20>());
    sqlx::query("UPDATE users SET totp_pending = ? WHERE id = ?").bind(&secret).bind(user.id).execute(db).await?;
    let uri = format!("otpauth://totp/Trokiu:{}?secret={secret}&issuer=Trokiu&digits=6&period=30", user.username);
    Ok((secret, uri))
}

pub async fn totp_enable(db: &SqlitePool, user: Id, code: &str) -> Res<()> {
    let (pending,): (Option<String>,) = sqlx::query_as("SELECT totp_pending FROM users WHERE id = ?").bind(user).fetch_one(db).await?;
    let Some(secret) = pending else { return Err(ApiErr::bad("Primero empieza la configuración")) };
    if !totp_ok(&secret, code, now_secs()) {
        return Err(ApiErr::new("totp_bad", "Ese código no es correcto: revisa la hora de tu teléfono"));
    }
    sqlx::query("UPDATE users SET totp_secret = ?, totp_on = 1, totp_pending = NULL WHERE id = ?")
        .bind(&secret)
        .bind(user)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn totp_disable(db: &SqlitePool, user: Id, code: &str) -> Res<()> {
    let (secret,): (Option<String>,) = sqlx::query_as("SELECT totp_secret FROM users WHERE id = ?").bind(user).fetch_one(db).await?;
    let Some(secret) = secret else { return Ok(()) };
    if !totp_ok(&secret, code, now_secs()) {
        return Err(ApiErr::new("totp_bad", "Ese código no es correcto"));
    }
    sqlx::query("UPDATE users SET totp_secret = NULL, totp_on = 0 WHERE id = ?").bind(user).execute(db).await?;
    Ok(())
}

// ---------- contraseña, usuario y sesiones ----------

async fn verify_password(db: &SqlitePool, user: Id, password: &str) -> Res<()> {
    let (hash,): (String,) = sqlx::query_as("SELECT pass_hash FROM users WHERE id = ?").bind(user).fetch_one(db).await?;
    let pw = password.to_owned();
    let ok = tokio::task::spawn_blocking(move || {
        PasswordHash::new(&hash).map(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok()).unwrap_or(false)
    })
    .await
    .map_err(|_| ApiErr::internal())?;
    if ok { Ok(()) } else { Err(ApiErr::new("bad_password", "La contraseña actual no es correcta")) }
}

pub async fn change_password(db: &SqlitePool, user: Id, old: &str, new: &str, keep_token: &str) -> Res<()> {
    verify_password(db, user, old).await?;
    proto::check_password(new).map_err(ApiErr::bad)?;
    let pw = new.to_owned();
    let hash = tokio::task::spawn_blocking(move || {
        let salt = SaltString::encode_b64(&random_bytes::<16>())?;
        Argon2::default().hash_password(pw.as_bytes(), &salt).map(|h| h.to_string())
    })
    .await
    .map_err(|_| ApiErr::internal())?
    .map_err(|_| ApiErr::internal())?;
    sqlx::query("UPDATE users SET pass_hash = ? WHERE id = ?").bind(hash).bind(user).execute(db).await?;
    // Cambiar la contraseña cierra las demás sesiones (por si te la robaron)
    logout_others(db, user, keep_token).await
}

pub async fn change_username(db: &SqlitePool, user: Id, username: &str, password: &str) -> Res<User> {
    verify_password(db, user, password).await?;
    let name = proto::clean_username(username).map_err(ApiErr::bad)?;
    let res = sqlx::query("UPDATE users SET username = ? WHERE id = ?").bind(&name).bind(user).execute(db).await;
    if let Err(sqlx::Error::Database(e)) = &res {
        if e.is_unique_violation() {
            return Err(ApiErr::new("taken", "Ese nombre de usuario ya está en uso"));
        }
    }
    res?;
    user_by_id(db, user).await
}

pub async fn logout_others(db: &SqlitePool, user: Id, keep_token: &str) -> Res<()> {
    sqlx::query("DELETE FROM sessions WHERE user_id = ? AND token != ?").bind(user).bind(keep_token).execute(db).await?;
    Ok(())
}

// ---------- bloquear ----------

/// ¿Alguno de los dos bloqueó al otro?
pub async fn blocked_pair(db: &SqlitePool, a: Id, b: Id) -> Res<bool> {
    let row: Option<(i64,)> =
        sqlx::query_as("SELECT 1 FROM blocks WHERE (user_id = ?1 AND blocked_id = ?2) OR (user_id = ?2 AND blocked_id = ?1)")
            .bind(a)
            .bind(b)
            .fetch_optional(db)
            .await?;
    Ok(row.is_some())
}

pub async fn blocked_list(db: &SqlitePool, user: Id) -> Res<Vec<User>> {
    let rows = sqlx::query(&format!(
        "SELECT {USER_COLS} FROM blocks b JOIN users u ON u.id = b.blocked_id WHERE b.user_id = ? ORDER BY u.username COLLATE NOCASE"
    ))
    .bind(user)
    .fetch_all(db)
    .await?;
    Ok(rows.iter().map(|r| row_user(r, 0)).collect())
}

/// Bloquear también rompe la amistad y borra solicitudes pendientes.
pub async fn block(db: &SqlitePool, user: Id, target: Id, on: bool) -> Res<()> {
    if user == target {
        return Err(ApiErr::bad("No puedes bloquearte a ti mismo"));
    }
    if on {
        let mut tx = db.begin().await?;
        sqlx::query("INSERT OR IGNORE INTO blocks (user_id, blocked_id, created_at) VALUES (?, ?, ?)")
            .bind(user)
            .bind(target)
            .bind(now_ms())
            .execute(&mut *tx)
            .await?;
        let (a, b) = if user < target { (user, target) } else { (target, user) };
        sqlx::query("DELETE FROM friends WHERE a = ? AND b = ?").bind(a).bind(b).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM friend_requests WHERE (from_id = ?1 AND to_id = ?2) OR (from_id = ?2 AND to_id = ?1)")
            .bind(user)
            .bind(target)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
    } else {
        sqlx::query("DELETE FROM blocks WHERE user_id = ? AND blocked_id = ?").bind(user).bind(target).execute(db).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6238_vector() {
        // Secreto "12345678901234567890" a los 59 s → 94287082 (aquí los últimos 6 dígitos)
        let secret = base32(b"12345678901234567890");
        assert_eq!(unbase32(&secret).unwrap(), b"12345678901234567890");
        assert!(totp_ok(&secret, "287082", 59));
        assert!(totp_ok(&secret, "287 082", 59 + 30)); // 30 s tarde todavía vale
        assert!(!totp_ok(&secret, "287082", 59 + 120));
        assert!(!totp_ok(&secret, "12345", 59));
    }
}
