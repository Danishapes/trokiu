//! Cuentas, sesiones y perfil.

use super::*;

// ---------- cuentas y perfil ----------

pub async fn register(db: &SqlitePool, username: &str, password: &str) -> Res<User> {
    let username = proto::clean_username(username).map_err(ApiErr::bad)?;
    proto::check_password(password).map_err(ApiErr::bad)?;
    let pw = password.to_owned();
    let hash = tokio::task::spawn_blocking(move || {
        let salt = SaltString::encode_b64(&random_bytes::<16>())?;
        Argon2::default().hash_password(pw.as_bytes(), &salt).map(|h| h.to_string())
    })
    .await
    .map_err(|_| ApiErr::internal())?
    .map_err(|_| ApiErr::internal())?;

    let res = sqlx::query("INSERT INTO users (username, pass_hash, created_at) VALUES (?, ?, ?)")
        .bind(&username)
        .bind(&hash)
        .bind(now_ms())
        .execute(db)
        .await;
    match res {
        Ok(r) => Ok(User::new(r.last_insert_rowid(), username)),
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            Err(ApiErr::new("taken", "Ese nombre de usuario ya existe"))
        }
        Err(e) => Err(e.into()),
    }
}

pub async fn login(db: &SqlitePool, username: &str, password: &str) -> Res<User> {
    let wrong = || ApiErr::new("bad_login", "Usuario o contraseña incorrectos");
    let row: Option<(Id, String)> = sqlx::query_as("SELECT id, pass_hash FROM users WHERE username = ?")
        .bind(username.trim())
        .fetch_optional(db)
        .await?;
    let Some((id, hash)) = row else { return Err(wrong()) };
    let pw = password.to_owned();
    let ok = tokio::task::spawn_blocking(move || {
        PasswordHash::new(&hash)
            .map(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok())
            .unwrap_or(false)
    })
    .await
    .map_err(|_| ApiErr::internal())?;
    if ok { user_by_id(db, id).await } else { Err(wrong()) }
}

pub async fn create_session(db: &SqlitePool, user: Id) -> Res<String> {
    let token = random_hex::<32>();
    sqlx::query("INSERT INTO sessions (token, user_id, created_at) VALUES (?, ?, ?)")
        .bind(&token)
        .bind(user)
        .bind(now_ms())
        .execute(db)
        .await?;
    Ok(token)
}

pub async fn resume(db: &SqlitePool, token: &str) -> Res<User> {
    let row: Option<(Id,)> = sqlx::query_as("SELECT user_id FROM sessions WHERE token = ?")
        .bind(token)
        .fetch_optional(db)
        .await?;
    match row {
        Some((id,)) => user_by_id(db, id).await,
        None => Err(ApiErr::new("bad_token", "Tu sesión expiró, vuelve a entrar")),
    }
}

pub async fn user_by_id(db: &SqlitePool, id: Id) -> Res<User> {
    let row = sqlx::query(&format!("SELECT {USER_COLS} FROM users u WHERE u.id = ?"))
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| ApiErr::new("not_found", "Ese usuario no existe"))?;
    Ok(row_user(&row, 0))
}

pub async fn user_by_name(db: &SqlitePool, username: &str) -> Res<User> {
    let row = sqlx::query(&format!("SELECT {USER_COLS} FROM users u WHERE u.username = ?"))
        .bind(username.trim().trim_start_matches('@'))
        .fetch_optional(db)
        .await?
        .ok_or_else(|| ApiErr::new("not_found", "No existe nadie con ese nombre de usuario"))?;
    Ok(row_user(&row, 0))
}

pub async fn presence_pref(db: &SqlitePool, user: Id) -> Res<Status> {
    let (p,): (String,) = sqlx::query_as("SELECT presence FROM users WHERE id = ?").bind(user).fetch_one(db).await?;
    Ok(Status::from_db(&p))
}

pub async fn set_presence(db: &SqlitePool, user: Id, status: Status) -> Res<Status> {
    let status = if status == Status::Offline { Status::Invisible } else { status };
    sqlx::query("UPDATE users SET presence = ? WHERE id = ?")
        .bind(status.as_str())
        .bind(user)
        .execute(db)
        .await?;
    Ok(status)
}

pub async fn set_profile(db: &SqlitePool, user: Id, status_text: &str, avatar: Option<&str>) -> Res<User> {
    let status_text = proto::clean_status_text(status_text).map_err(ApiErr::bad)?;
    if let Some(a) = avatar {
        let ok: Option<(String,)> = sqlx::query_as("SELECT kind FROM files WHERE id = ? AND owner_id = ?")
            .bind(a)
            .bind(user)
            .fetch_optional(db)
            .await?;
        if ok.map(|k| k.0) != Some("image".into()) {
            return Err(ApiErr::bad("La foto de perfil tiene que ser una imagen"));
        }
    }
    sqlx::query("UPDATE users SET status_text = ?, avatar = ? WHERE id = ?")
        .bind(&status_text)
        .bind(avatar)
        .bind(user)
        .execute(db)
        .await?;
    if let Some(a) = avatar {
        keep_file(db, a).await?;
    }
    user_by_id(db, user).await
}

/// Las fotos de perfil y los íconos de servidor no caducan.
pub(crate) async fn keep_file(db: &SqlitePool, id: &str) -> Res<()> {
    sqlx::query("UPDATE files SET expires_at = 0 WHERE id = ?").bind(id).execute(db).await?;
    Ok(())
}

/// Fecha de registro del usuario.
pub async fn user_created(db: &SqlitePool, user: Id) -> Res<i64> {
    let (c,): (i64,) = sqlx::query_as("SELECT created_at FROM users WHERE id = ?").bind(user).fetch_one(db).await?;
    Ok(c)
}

/// Nombres de servidores que comparten dos usuarios.
pub async fn mutual_guilds(db: &SqlitePool, a: Id, b: Id) -> Res<Vec<String>> {
    let rows: Vec<(String,)> = sqlx::query_as(
        "SELECT g.name FROM guilds g JOIN members x ON x.guild_id = g.id AND x.user_id = ?
         JOIN members y ON y.guild_id = g.id AND y.user_id = ? ORDER BY g.name",
    )
    .bind(a)
    .bind(b)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|r| r.0).collect())
}

pub async fn friend_state(db: &SqlitePool, me: Id, other: Id) -> Res<Option<FriendState>> {
    if are_friends(db, me, other).await? {
        return Ok(Some(FriendState::Friend));
    }
    let r: Option<(Id,)> = sqlx::query_as(
        "SELECT from_id FROM friend_requests WHERE (from_id = ?1 AND to_id = ?2) OR (from_id = ?2 AND to_id = ?1)",
    )
    .bind(me)
    .bind(other)
    .fetch_optional(db)
    .await?;
    Ok(r.map(|(from,)| if from == me { FriendState::Outgoing } else { FriendState::Incoming }))
}
