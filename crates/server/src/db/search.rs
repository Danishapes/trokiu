//! Buscador de mensajes: palabras (sin importar tildes, con el índice FTS5) y
//! filtros `de:`, `en:`, `tiene:`, `menciona:`, `antes:`, `después:`, `durante:`
//! y `fijado:`. Devuelve una página y el total.

use super::msg_read::{MSG_SELECT, enrich, row_message};
use super::*;
use proto::search::{self, Has};

/// Un valor para `?` (la consulta se arma según los filtros).
enum Arg {
    S(String),
    I(i64),
}

pub struct Found {
    pub messages: Vec<Message>,
    pub total: u32,
}

/// Archivos de un mensaje (el primero también está en attach_id) que cumplen `cond`.
fn files_where(cond: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM files ff WHERE (ff.id = m.attach_id
            OR ff.id IN (SELECT file_id FROM message_files WHERE message_id = m.id)) AND ({cond}))"
    )
}

fn ext_any(exts: &[&str]) -> String {
    exts.iter().map(|e| format!("lower(ff.name) LIKE '%.{e}'")).collect::<Vec<_>>().join(" OR ")
}

fn like_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

/// La consulta con sus valores, en orden.
fn bind_all<'q>(sql: &'q str, args: &[Arg]) -> sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments<'q>> {
    let mut q = sqlx::query(sql);
    for a in args {
        q = match a {
            Arg::S(s) => q.bind(s.clone()),
            Arg::I(i) => q.bind(*i),
        };
    }
    q
}

#[allow(clippy::too_many_arguments)]
pub async fn search(
    db: &SqlitePool,
    user: Id,
    guild_id: Option<Id>,
    channel_id: Option<Id>,
    query: &str,
    offset: u32,
    order: u8,
    tz_min: i32,
) -> Res<Found> {
    let text = query.trim();
    if text.chars().count() > 200 {
        return Err(ApiErr::bad("La búsqueda es muy larga (máx. 200 caracteres)"));
    }
    let q = search::parse(text);
    if q.is_empty() {
        return Err(ApiErr::bad("Escribe algo para buscar"));
    }
    let none = || Ok(Found { messages: Vec::new(), total: 0 });
    let mut wh: Vec<String> = vec!["m.call IS NULL".into()];
    let mut args: Vec<Arg> = Vec::new();

    // Dónde: canales de texto visibles del servidor (y sus hilos), o el privado
    match (guild_id, channel_id) {
        (Some(g), _) => {
            let gd = guild::get(db, g).await?;
            if !gd.is_member(user) {
                return Err(ApiErr::forbidden("No eres miembro de ese servidor"));
            }
            let ids: Vec<String> = gd
                .channels
                .iter()
                .filter(|c| c.kind == ChannelKind::Text && gd.has(user, Some(c.id), perm::VIEW))
                .filter(|c| {
                    q.channels.is_empty() || q.channels.iter().any(|n| search::fold(&c.name).starts_with(n.as_str()))
                })
                .map(|c| c.id.to_string())
                .collect();
            if ids.is_empty() {
                return none();
            }
            let ids = ids.join(",");
            wh.push(format!(
                "(m.channel_id IN ({ids}) OR m.channel_id IN (SELECT id FROM channels WHERE thread_parent IN ({ids})))"
            ));
            // de: también por apodo en este servidor
            for name in &q.from {
                wh.push(
                    "(m.author_id IN (SELECT id FROM users WHERE lower(username) = ?)
                      OR m.author_id IN (SELECT user_id FROM members WHERE guild_id = ? AND lower(nick) = ?))"
                        .into(),
                );
                args.extend([Arg::S(name.clone()), Arg::I(g), Arg::S(name.clone())]);
            }
        }
        (None, Some(c)) => {
            channel_access(db, user, c).await?;
            wh.push("m.channel_id = ?".into());
            args.push(Arg::I(c));
            for name in &q.from {
                wh.push("m.author_id IN (SELECT id FROM users WHERE lower(username) = ?)".into());
                args.push(Arg::S(name.clone()));
            }
        }
        _ => return Err(ApiErr::bad("¿Dónde buscar?")),
    }

    // Palabras: índice de texto; lo que no tiene letras (p. ej. ":)") va tal cual
    let fts = q.fts();
    if let Some(expr) = &fts {
        wh.push("m.id IN (SELECT rowid FROM messages_fts WHERE messages_fts MATCH ?)".into());
        args.push(Arg::S(expr.clone()));
    }
    for lit in q.literal_terms() {
        wh.push("m.content LIKE ? ESCAPE '\\'".into());
        args.push(Arg::S(format!("%{}%", like_escape(lit))));
    }
    for name in &q.mentions {
        wh.push("lower(m.content) LIKE ? ESCAPE '\\'".into());
        args.push(Arg::S(format!("%@{}%", like_escape(name))));
    }
    for h in &q.has {
        wh.push(match h {
            Has::Link => "(m.content LIKE '%http://%' OR m.content LIKE '%https://%')".into(),
            Has::Embed => "m.embed IS NOT NULL".into(),
            Has::File => files_where("1"),
            Has::Image => files_where("ff.kind = 'image'"),
            Has::Video => files_where(&ext_any(&["mp4", "webm", "mov", "mkv", "avi", "m4v"])),
            Has::Audio => files_where(&ext_any(&["ogg", "opus", "mp3", "wav", "m4a", "flac", "aac"])),
        });
    }
    if q.pinned {
        wh.push("m.pinned_at IS NOT NULL".into());
    }
    let now = now_ms();
    if let Some(d) = q.before {
        wh.push("m.created_at < ?".into());
        args.push(Arg::I(search::day_start_ms(d, now, tz_min)));
    }
    if let Some(d) = q.after {
        wh.push("m.created_at >= ?".into());
        args.push(Arg::I(search::day_end_ms(d, now, tz_min)));
    }
    if let Some(d) = q.during {
        wh.push("m.created_at >= ? AND m.created_at < ?".into());
        args.extend([Arg::I(search::day_start_ms(d, now, tz_min)), Arg::I(search::day_end_ms(d, now, tz_min))]);
    }

    let where_sql = wh.join(" AND ");
    let count_sql = format!("SELECT COUNT(*) FROM messages m WHERE {where_sql}");
    let total: i64 = bind_all(&count_sql, &args).fetch_one(db).await?.get(0);
    if total == 0 {
        return none();
    }
    let order_sql = match (order, &fts) {
        (1, _) => "m.id ASC".to_owned(),
        (2, Some(_)) => {
            "(SELECT bm25(messages_fts) FROM messages_fts WHERE messages_fts MATCH ? AND rowid = m.id), m.id DESC".to_owned()
        }
        _ => "m.id DESC".to_owned(),
    };
    let page_sql = format!(
        "{MSG_SELECT} WHERE {where_sql} ORDER BY {order_sql} LIMIT {} OFFSET {}",
        proto::SEARCH_PAGE,
        offset.min(10_000)
    );
    let mut page = bind_all(&page_sql, &args);
    // El ? del orden por relevancia va después de los del filtro
    if let (2, Some(expr)) = (order, &fts) {
        page = page.bind(expr.clone());
    }
    let rows = page.fetch_all(db).await?;
    let mut messages: Vec<Message> = rows.iter().map(row_message).collect();
    enrich(db, &mut messages).await?;
    Ok(Found { messages, total: total as u32 })
}
