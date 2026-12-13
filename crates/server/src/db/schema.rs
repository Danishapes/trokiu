//! Esquema de la base de datos y migraciones.

use super::*;

pub(super) const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS users (
    id INTEGER PRIMARY KEY,
    username TEXT NOT NULL UNIQUE COLLATE NOCASE,
    pass_hash TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS sessions (
    token TEXT PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS guilds (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    owner_id INTEGER NOT NULL REFERENCES users(id),
    invite TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS members (
    guild_id INTEGER NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    joined_at INTEGER NOT NULL,
    PRIMARY KEY (guild_id, user_id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS members_user ON members(user_id);
CREATE TABLE IF NOT EXISTS channels (
    id INTEGER PRIMARY KEY,
    guild_id INTEGER NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS channels_guild ON channels(guild_id);
CREATE TABLE IF NOT EXISTS messages (
    id INTEGER PRIMARY KEY,
    channel_id INTEGER NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    author_id INTEGER NOT NULL REFERENCES users(id),
    content TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS messages_channel ON messages(channel_id, id);
"#;

/// v2: mensajes directos (canales sin servidor), amigos, perfiles, reacciones, archivos.
pub(super) const MIGRATION_2: &str = r#"
CREATE TABLE channels_new (
    id INTEGER PRIMARY KEY,
    guild_id INTEGER REFERENCES guilds(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'text',
    dm_a INTEGER REFERENCES users(id) ON DELETE CASCADE,
    dm_b INTEGER REFERENCES users(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL
);
INSERT INTO channels_new (id, guild_id, name, kind, created_at)
    SELECT id, guild_id, name, kind, created_at FROM channels;
DROP TABLE channels;
ALTER TABLE channels_new RENAME TO channels;
CREATE INDEX channels_guild ON channels(guild_id);
CREATE UNIQUE INDEX channels_dm ON channels(dm_a, dm_b) WHERE kind = 'dm';
CREATE INDEX channels_dm_b ON channels(dm_b) WHERE kind = 'dm';

ALTER TABLE messages ADD COLUMN edited_at INTEGER;
ALTER TABLE messages ADD COLUMN reply_to INTEGER;
ALTER TABLE messages ADD COLUMN attach_id TEXT;

ALTER TABLE users ADD COLUMN avatar TEXT;
ALTER TABLE users ADD COLUMN status_text TEXT NOT NULL DEFAULT '';
ALTER TABLE users ADD COLUMN presence TEXT NOT NULL DEFAULT 'online';

CREATE TABLE friends (
    a INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    b INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    since INTEGER NOT NULL,
    PRIMARY KEY (a, b)
) WITHOUT ROWID;
CREATE INDEX friends_b ON friends(b);
CREATE TABLE friend_requests (
    from_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    to_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (from_id, to_id)
) WITHOUT ROWID;
CREATE INDEX friend_requests_to ON friend_requests(to_id);
CREATE TABLE reactions (
    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    emoji TEXT NOT NULL,
    PRIMARY KEY (message_id, user_id, emoji)
) WITHOUT ROWID;
CREATE TABLE files (
    id TEXT PRIMARY KEY,
    owner_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    size INTEGER NOT NULL,
    kind TEXT NOT NULL,
    width INTEGER NOT NULL DEFAULT 0,
    height INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
) WITHOUT ROWID;
"#;

pub async fn open(url: &str) -> Result<SqlitePool, sqlx::Error> {
    let opts = SqliteConnectOptions::from_str(url)?
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new().max_connections(4).connect_with(opts).await?;
    sqlx::raw_sql(SCHEMA).execute(&pool).await?;
    migrate(&pool).await?;
    Ok(pool)
}

pub(super) async fn migrate(db: &SqlitePool) -> Result<(), sqlx::Error> {
    let mut conn = db.acquire().await?;
    let (version,): (i64,) = sqlx::query_as("PRAGMA user_version").fetch_one(&mut *conn).await?;

    if version < 1 {
        // v1: tipo de canal (texto / voz)
        let (has_kind,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM pragma_table_info('channels') WHERE name = 'kind'")
                .fetch_one(&mut *conn)
                .await?;
        if has_kind == 0 {
            sqlx::query("ALTER TABLE channels ADD COLUMN kind TEXT NOT NULL DEFAULT 'text'")
                .execute(&mut *conn)
                .await?;
        }
        sqlx::query("PRAGMA user_version = 1").execute(&mut *conn).await?;
        tracing::info!("migración 1: canales de texto y de voz");
    }

    if version < 2 {
        // Reconstruir `channels` requiere apagar las llaves foráneas en esta conexión.
        sqlx::query("PRAGMA foreign_keys = OFF").execute(&mut *conn).await?;
        let r = async {
            sqlx::raw_sql(&format!("BEGIN; {MIGRATION_2} PRAGMA user_version = 2; COMMIT;"))
                .execute(&mut *conn)
                .await
        }
        .await;
        if r.is_err() {
            let _ = sqlx::query("ROLLBACK").execute(&mut *conn).await;
        }
        sqlx::query("PRAGMA foreign_keys = ON").execute(&mut *conn).await?;
        r?;
        tracing::info!("migración 2: amigos, mensajes directos, perfiles, reacciones y archivos");
    }

    if version < 3 {
        let small_ms = proto::SMALL_FILE_DAYS * 24 * 3600 * 1000;
        sqlx::raw_sql(&format!(
            "BEGIN;
             ALTER TABLE files ADD COLUMN expires_at INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE files ADD COLUMN gone INTEGER NOT NULL DEFAULT 0;
             UPDATE files SET expires_at = created_at + {small_ms}
                 WHERE id NOT IN (SELECT avatar FROM users WHERE avatar IS NOT NULL);
             CREATE INDEX files_expiry ON files(expires_at) WHERE expires_at > 0 AND gone = 0;
             ALTER TABLE messages ADD COLUMN pinned_at INTEGER;
             ALTER TABLE messages ADD COLUMN embed TEXT;
             CREATE INDEX messages_pinned ON messages(channel_id, pinned_at) WHERE pinned_at IS NOT NULL;
             ALTER TABLE guilds ADD COLUMN icon TEXT;
             PRAGMA user_version = 3;
             COMMIT;"
        ))
        .execute(&mut *conn)
        .await
        .inspect_err(|_| tracing::error!("falló la migración 3"))?;
        tracing::info!("migración 3: archivos que caducan, mensajes fijados, vistas previas e íconos");
    }

    if version < 4 {
        sqlx::raw_sql(&format!(
            "BEGIN;
             CREATE TABLE roles (
                 id INTEGER PRIMARY KEY,
                 guild_id INTEGER NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
                 name TEXT NOT NULL,
                 color INTEGER NOT NULL DEFAULT 0,
                 perms INTEGER NOT NULL DEFAULT 0,
                 position INTEGER NOT NULL DEFAULT 1,
                 hoist INTEGER NOT NULL DEFAULT 0,
                 created_at INTEGER NOT NULL
             );
             CREATE INDEX roles_guild ON roles(guild_id);
             CREATE TABLE member_roles (
                 guild_id INTEGER NOT NULL,
                 user_id INTEGER NOT NULL,
                 role_id INTEGER NOT NULL REFERENCES roles(id) ON DELETE CASCADE,
                 PRIMARY KEY (guild_id, user_id, role_id),
                 FOREIGN KEY (guild_id, user_id) REFERENCES members(guild_id, user_id) ON DELETE CASCADE
             ) WITHOUT ROWID;
             CREATE INDEX member_roles_role ON member_roles(role_id);
             ALTER TABLE members ADD COLUMN nick TEXT;
             ALTER TABLE members ADD COLUMN timeout_until INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE members ADD COLUMN server_mute INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE members ADD COLUMN server_deaf INTEGER NOT NULL DEFAULT 0;
             CREATE TABLE bans (
                 guild_id INTEGER NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
                 user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                 reason TEXT NOT NULL DEFAULT '',
                 by_id INTEGER,
                 created_at INTEGER NOT NULL,
                 PRIMARY KEY (guild_id, user_id)
             ) WITHOUT ROWID;
             CREATE TABLE categories (
                 id INTEGER PRIMARY KEY,
                 guild_id INTEGER NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
                 name TEXT NOT NULL,
                 position INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX categories_guild ON categories(guild_id);
             ALTER TABLE channels ADD COLUMN parent_id INTEGER REFERENCES categories(id) ON DELETE SET NULL;
             ALTER TABLE channels ADD COLUMN position INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE channels ADD COLUMN topic TEXT NOT NULL DEFAULT '';
             ALTER TABLE channels ADD COLUMN user_limit INTEGER NOT NULL DEFAULT 0;
             CREATE TABLE channel_perms (
                 channel_id INTEGER NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
                 role_id INTEGER NOT NULL,
                 allow INTEGER NOT NULL DEFAULT 0,
                 deny INTEGER NOT NULL DEFAULT 0,
                 PRIMARY KEY (channel_id, role_id)
             ) WITHOUT ROWID;
             ALTER TABLE guilds ADD COLUMN everyone_perms INTEGER NOT NULL DEFAULT {default};
             -- Cada servidor arranca con sus dos categorías
             INSERT INTO categories (guild_id, name, position) SELECT id, 'Canales de texto', 0 FROM guilds;
             INSERT INTO categories (guild_id, name, position) SELECT id, 'Canales de voz', 1 FROM guilds;
             UPDATE channels SET position = id,
                 parent_id = (SELECT c.id FROM categories c WHERE c.guild_id = channels.guild_id
                              AND c.position = CASE channels.kind WHEN 'voice' THEN 1 ELSE 0 END)
                 WHERE guild_id IS NOT NULL;
             PRAGMA user_version = 4;
             COMMIT;",
            default = proto::perm::DEFAULT
        ))
        .execute(&mut *conn)
        .await
        .inspect_err(|_| tracing::error!("falló la migración 4"))?;
        tracing::info!("migración 4: roles, permisos, categorías, baneos y moderación");
    }

    if version < 5 {
        sqlx::raw_sql(
            "BEGIN;
             CREATE TABLE message_files (
                 message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                 idx INTEGER NOT NULL,
                 file_id TEXT NOT NULL,
                 PRIMARY KEY (message_id, idx)
             ) WITHOUT ROWID;
             CREATE TABLE emojis (
                 id INTEGER PRIMARY KEY,
                 guild_id INTEGER NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
                 name TEXT NOT NULL,
                 file_id TEXT NOT NULL,
                 created_by INTEGER,
                 created_at INTEGER NOT NULL
             );
             CREATE UNIQUE INDEX emojis_name ON emojis(guild_id, name);
             ALTER TABLE channels ADD COLUMN thread_parent INTEGER REFERENCES channels(id) ON DELETE CASCADE;
             ALTER TABLE channels ADD COLUMN thread_msg INTEGER;
             CREATE UNIQUE INDEX channels_thread_msg ON channels(thread_msg) WHERE thread_msg IS NOT NULL;
             ALTER TABLE messages ADD COLUMN fwd TEXT;
             ALTER TABLE messages ADD COLUMN mention_all INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE messages ADD COLUMN mention_roles TEXT;
             PRAGMA user_version = 5;
             COMMIT;",
        )
        .execute(&mut *conn)
        .await
        .inspect_err(|_| tracing::error!("falló la migración 5"))?;
        tracing::info!("migración 5: varios archivos, emojis propios, hilos, reenviar y menciones");
    }

    if version < 6 {
        sqlx::raw_sql(
            "BEGIN;
             CREATE TABLE sounds (
                 id INTEGER PRIMARY KEY,
                 guild_id INTEGER NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
                 name TEXT NOT NULL,
                 file_id TEXT NOT NULL,
                 created_by INTEGER,
                 created_at INTEGER NOT NULL
             );
             CREATE INDEX sounds_guild ON sounds(guild_id);
             CREATE TABLE group_members (
                 channel_id INTEGER NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
                 user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                 joined_at INTEGER NOT NULL,
                 PRIMARY KEY (channel_id, user_id)
             ) WITHOUT ROWID;
             CREATE INDEX group_members_user ON group_members(user_id);
             PRAGMA user_version = 6;
             COMMIT;",
        )
        .execute(&mut *conn)
        .await
        .inspect_err(|_| tracing::error!("falló la migración 6"))?;
        tracing::info!("migración 6: mesa de sonidos y grupos de mensajes privados");
    }

    if version < 7 {
        sqlx::raw_sql(
            "BEGIN;
             ALTER TABLE users ADD COLUMN totp_secret TEXT;
             ALTER TABLE users ADD COLUMN totp_pending TEXT;
             ALTER TABLE users ADD COLUMN totp_on INTEGER NOT NULL DEFAULT 0;
             CREATE TABLE blocks (
                 user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                 blocked_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                 created_at INTEGER NOT NULL,
                 PRIMARY KEY (user_id, blocked_id)
             ) WITHOUT ROWID;
             CREATE INDEX blocks_blocked ON blocks(blocked_id);
             PRAGMA user_version = 7;
             COMMIT;",
        )
        .execute(&mut *conn)
        .await
        .inspect_err(|_| tracing::error!("falló la migración 7"))?;
        tracing::info!("migración 7: verificación en 2 pasos y bloqueos");
    }

    if version < 8 {
        // Todo lo que ya existía cuenta como leído; desde ahora se guarda hasta dónde leyó cada quien.
        sqlx::raw_sql(
            "BEGIN;
             CREATE TABLE read_state (
                 user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                 channel_id INTEGER NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
                 last_read INTEGER NOT NULL DEFAULT 0,
                 PRIMARY KEY (user_id, channel_id)
             ) WITHOUT ROWID;
             INSERT OR IGNORE INTO read_state (user_id, channel_id, last_read)
                 SELECT mb.user_id, c.id, COALESCE((SELECT MAX(m.id) FROM messages m WHERE m.channel_id = c.id), 0)
                 FROM members mb JOIN channels c ON c.guild_id = mb.guild_id;
             INSERT OR IGNORE INTO read_state (user_id, channel_id, last_read)
                 SELECT c.dm_a, c.id, COALESCE((SELECT MAX(m.id) FROM messages m WHERE m.channel_id = c.id), 0)
                 FROM channels c WHERE c.kind = 'dm' AND c.dm_a IS NOT NULL;
             INSERT OR IGNORE INTO read_state (user_id, channel_id, last_read)
                 SELECT c.dm_b, c.id, COALESCE((SELECT MAX(m.id) FROM messages m WHERE m.channel_id = c.id), 0)
                 FROM channels c WHERE c.kind = 'dm' AND c.dm_b IS NOT NULL;
             INSERT OR IGNORE INTO read_state (user_id, channel_id, last_read)
                 SELECT g.user_id, g.channel_id, COALESCE((SELECT MAX(m.id) FROM messages m WHERE m.channel_id = g.channel_id), 0)
                 FROM group_members g;
             ALTER TABLE messages ADD COLUMN call TEXT;
             PRAGMA user_version = 8;
             COMMIT;",
        )
        .execute(&mut *conn)
        .await
        .inspect_err(|_| tracing::error!("falló la migración 8"))?;
        tracing::info!("migración 8: mensajes sin leer guardados y avisos de llamada");
    }

    if version < 9 {
        // Privacidad, perfil completo, foto por servidor y dispositivos con sesión
        sqlx::raw_sql(
            "BEGIN;
             ALTER TABLE users ADD COLUMN dm_servers INTEGER NOT NULL DEFAULT 1;
             ALTER TABLE users ADD COLUMN friend_policy INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE users ADD COLUMN bio TEXT NOT NULL DEFAULT '';
             ALTER TABLE users ADD COLUMN pronouns TEXT NOT NULL DEFAULT '';
             ALTER TABLE users ADD COLUMN banner TEXT;
             ALTER TABLE users ADD COLUMN accent INTEGER;
             ALTER TABLE members ADD COLUMN avatar TEXT;
             ALTER TABLE sessions ADD COLUMN device TEXT NOT NULL DEFAULT '';
             ALTER TABLE sessions ADD COLUMN last_seen INTEGER NOT NULL DEFAULT 0;
             UPDATE sessions SET last_seen = created_at;
             PRAGMA user_version = 9;
             COMMIT;",
        )
        .execute(&mut *conn)
        .await
        .inspect_err(|_| tracing::error!("falló la migración 9"))?;
        tracing::info!("migración 9: privacidad, perfil completo, foto por servidor y dispositivos");
    }

    if version < 10 {
        // Banner y descripción del servidor, y foto de los grupos
        sqlx::raw_sql(
            "BEGIN;
             ALTER TABLE guilds ADD COLUMN banner TEXT;
             ALTER TABLE guilds ADD COLUMN description TEXT NOT NULL DEFAULT '';
             ALTER TABLE channels ADD COLUMN icon TEXT;
             PRAGMA user_version = 10;
             COMMIT;",
        )
        .execute(&mut *conn)
        .await
        .inspect_err(|_| tracing::error!("falló la migración 10"))?;
        tracing::info!("migración 10: banner y descripción del servidor, foto de los grupos");
    }

    if version < 11 {
        // Índice de texto para el buscador (sin importar tildes ni mayúsculas)
        sqlx::raw_sql(
            "BEGIN;
             CREATE VIRTUAL TABLE messages_fts USING fts5(
                 content, content='messages', content_rowid='id',
                 tokenize='unicode61 remove_diacritics 2'
             );
             CREATE TRIGGER messages_fts_ai AFTER INSERT ON messages BEGIN
                 INSERT INTO messages_fts(rowid, content) VALUES (new.id, new.content);
             END;
             CREATE TRIGGER messages_fts_ad AFTER DELETE ON messages BEGIN
                 INSERT INTO messages_fts(messages_fts, rowid, content) VALUES ('delete', old.id, old.content);
             END;
             CREATE TRIGGER messages_fts_au AFTER UPDATE OF content ON messages BEGIN
                 INSERT INTO messages_fts(messages_fts, rowid, content) VALUES ('delete', old.id, old.content);
                 INSERT INTO messages_fts(rowid, content) VALUES (new.id, new.content);
             END;
             INSERT INTO messages_fts(messages_fts) VALUES ('rebuild');
             ALTER TABLE users ADD COLUMN synced TEXT NOT NULL DEFAULT '';
             ALTER TABLE channels ADD COLUMN slowmode INTEGER NOT NULL DEFAULT 0;
             PRAGMA user_version = 11;
             COMMIT;",
        )
        .execute(&mut *conn)
        .await
        .inspect_err(|_| tracing::error!("falló la migración 11"))?;
        tracing::info!("migración 11: índice de texto para el buscador y ajustes en la cuenta");
    }
    drop(conn);

    // Todo servidor tiene al menos una sala de voz
    let added = sqlx::query(
        "INSERT INTO channels (guild_id, name, kind, created_at)
         SELECT g.id, 'Sala de voz', 'voice', ? FROM guilds g
         WHERE NOT EXISTS (SELECT 1 FROM channels c WHERE c.guild_id = g.id AND c.kind = 'voice')",
    )
    .bind(now_ms())
    .execute(db)
    .await?
    .rows_affected();
    if added > 0 {
        tracing::info!("{added} servidores recibieron su sala de voz");
    }
    Ok(())
}
