//! Base de datos (SQLite en modo WAL). Todas las consultas usan índices.
//! El esquema se actualiza solo con migraciones numeradas (PRAGMA user_version).

use std::{
    collections::HashMap,
    str::FromStr,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use argon2::{
    Argon2, PasswordHash, PasswordHasher, PasswordVerifier,
    password_hash::SaltString,
};
use sqlx::{
    Row, SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteRow, SqliteSynchronous},
};
use trokiu_proto::{
    self as proto, AttachKind, Attachment, ChannelKind, Dm, FriendState, Guild, HISTORY_PAGE, Id, Message,
    Reaction, ReplyRef, Status, User, perm,
};

use crate::guild::{self, GuildData, MemberInfo};

mod schema;
mod accounts;
mod guilds;
mod access;
mod msg_read;
mod msg_write;
mod search;
mod emojis;
mod friends;
mod dms;
mod files;
mod read_state;
mod calls;
mod settings;
pub use schema::*;
pub use accounts::*;
pub use guilds::*;
pub use access::*;
pub use msg_read::*;
pub use msg_write::*;
pub use search::*;
pub use emojis::*;
pub use friends::*;
pub use dms::*;
pub use files::*;
pub use read_state::*;
pub use calls::*;
pub use settings::*;

#[derive(Debug)]
pub struct ApiErr {
    pub code: &'static str,
    pub msg: String,
}

impl ApiErr {
    pub fn new(code: &'static str, msg: impl Into<String>) -> Self {
        Self { code, msg: msg.into() }
    }
    pub fn bad(msg: &'static str) -> Self {
        Self::new("invalid", msg)
    }
    pub(crate) fn internal() -> Self {
        Self::new("internal", "Error interno del servidor")
    }
    pub(crate) fn forbidden(msg: &'static str) -> Self {
        Self::new("forbidden", msg)
    }
}

impl From<sqlx::Error> for ApiErr {
    fn from(e: sqlx::Error) -> Self {
        tracing::error!("base de datos: {e}");
        Self::internal()
    }
}

pub type Res<T> = Result<T, ApiErr>;

/// Esquema base (v0). Lo nuevo llega por `migrate`.
pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("el sistema no dio números aleatorios");
    b
}

pub fn random_hex<const N: usize>() -> String {
    random_bytes::<N>().iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn new_invite() -> String {
    const ABC: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789";
    random_bytes::<8>().iter().map(|b| ABC[*b as usize % ABC.len()] as char).collect()
}

pub(crate) const USER_COLS: &str = "u.id, u.username, u.avatar, u.status_text";

pub(crate) fn row_user(row: &SqliteRow, off: usize) -> User {
    User {
        id: row.get(off),
        username: row.get(off + 1),
        avatar: row.get(off + 2),
        status_text: row.get::<Option<String>, _>(off + 3).unwrap_or_default(),
    }
}
