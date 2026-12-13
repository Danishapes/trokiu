//! Administración de servidores: roles, apodos, baneos, aislamiento,
//! silencio de servidor, categorías y edición de canales. Cada función revisa
//! permisos y jerarquía, y al final invalida la caché del servidor.

use sqlx::SqlitePool;
use trokiu_proto::{self as proto, BanEntry, ChannelKind, Id, Overwrite, Role, perm};

use crate::{
    db::{ApiErr, Res, USER_COLS, guild_channel, guild_with, now_ms, row_user},
    guild::{self, GuildData},
};

const MAX_ROLES: usize = 50;
const MAX_CATEGORIES: usize = 50;
/// Aislamiento máximo: 28 días.
const MAX_TIMEOUT_MIN: u32 = 28 * 24 * 60;

fn bad(msg: String) -> ApiErr {
    ApiErr::new("invalid", msg)
}

/// Permisos efectivos del que actúa (para no dar más de lo que tiene).
fn actor_perms(g: &GuildData, actor: Id) -> u64 {
    g.perms(actor, None)
}

fn require_role_below(g: &GuildData, actor: Id, role_pos: i32) -> Res<()> {
    if actor == g.owner_id || role_pos < g.top(actor) {
        Ok(())
    } else {
        Err(ApiErr::forbidden("Solo puedes gestionar roles más bajos que tu rol más alto"))
    }
}

fn require_grantable(g: &GuildData, actor: Id, perms: u64) -> Res<()> {
    if perms & !actor_perms(g, actor) != 0 {
        return Err(ApiErr::forbidden("No puedes dar permisos que tú no tienes"));
    }
    Ok(())
}

// ---------- roles ----------

pub async fn role_create(db: &SqlitePool, actor: Id, guild_id: Id, name: &str) -> Res<Id> {
    let g = guild_with(db, actor, guild_id, perm::MANAGE_ROLES, "No tienes permiso para crear roles").await?;
    if g.roles.len() >= MAX_ROLES {
        return Err(ApiErr::new("limit", "Este servidor ya tiene 50 roles"));
    }
    let name = proto::clean_label(name, 32, "rol").map_err(bad)?;
    let mut tx = db.begin().await?;
    // Entra abajo de todo (justo encima de @everyone)
    sqlx::query("UPDATE roles SET position = position + 1 WHERE guild_id = ?").bind(guild_id).execute(&mut *tx).await?;
    let id = sqlx::query("INSERT INTO roles (guild_id, name, position, created_at) VALUES (?, ?, 1, ?)")
        .bind(guild_id)
        .bind(&name)
        .bind(now_ms())
        .execute(&mut *tx)
        .await?
        .last_insert_rowid();
    tx.commit().await?;
    guild::invalidate(guild_id);
    Ok(id)
}

pub async fn role_update(db: &SqlitePool, actor: Id, guild_id: Id, role: &Role) -> Res<()> {
    let g = guild_with(db, actor, guild_id, perm::MANAGE_ROLES, "No tienes permiso para editar roles").await?;
    let old = g.roles.iter().find(|r| r.id == role.id).ok_or_else(|| ApiErr::new("not_found", "Ese rol ya no existe"))?;
    require_role_below(&g, actor, old.position)?;
    let perms = role.perms & perm::ALL;
    // Solo hace falta tener lo que se AGREGA
    require_grantable(&g, actor, perms & !old.perms)?;
    let name = proto::clean_label(&role.name, 32, "rol").map_err(bad)?;
    sqlx::query("UPDATE roles SET name = ?, color = ?, perms = ?, hoist = ? WHERE id = ? AND guild_id = ?")
        .bind(&name)
        .bind((role.color & 0xFF_FFFF) as i64)
        .bind(perms as i64)
        .bind(role.hoist)
        .bind(role.id)
        .bind(guild_id)
        .execute(db)
        .await?;
    guild::invalidate(guild_id);
    Ok(())
}

pub async fn role_delete(db: &SqlitePool, actor: Id, guild_id: Id, role_id: Id) -> Res<()> {
    let g = guild_with(db, actor, guild_id, perm::MANAGE_ROLES, "No tienes permiso para borrar roles").await?;
    let role = g.roles.iter().find(|r| r.id == role_id).ok_or_else(|| ApiErr::new("not_found", "Ese rol ya no existe"))?;
    require_role_below(&g, actor, role.position)?;
    let mut tx = db.begin().await?;
    sqlx::query("DELETE FROM channel_perms WHERE role_id = ? AND channel_id IN (SELECT id FROM channels WHERE guild_id = ?)")
        .bind(role_id)
        .bind(guild_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM roles WHERE id = ? AND guild_id = ?").bind(role_id).bind(guild_id).execute(&mut *tx).await?;
    tx.commit().await?;
    guild::invalidate(guild_id);
    Ok(())
}

/// Sube o baja un rol un lugar (cambia con su vecino).
pub async fn role_move(db: &SqlitePool, actor: Id, guild_id: Id, role_id: Id, up: bool) -> Res<()> {
    let g = guild_with(db, actor, guild_id, perm::MANAGE_ROLES, "No tienes permiso para ordenar roles").await?;
    // De abajo hacia arriba
    let mut order: Vec<&Role> = g.roles.iter().collect();
    order.reverse();
    let i = order.iter().position(|r| r.id == role_id).ok_or_else(|| ApiErr::new("not_found", "Ese rol ya no existe"))?;
    let j = if up { i + 1 } else { i.wrapping_sub(1) };
    if j >= order.len() {
        return Ok(());
    }
    require_role_below(&g, actor, order[i].position.max(order[j].position))?;
    order.swap(i, j);
    let mut tx = db.begin().await?;
    for (k, r) in order.iter().enumerate() {
        sqlx::query("UPDATE roles SET position = ? WHERE id = ?").bind(k as i64 + 1).bind(r.id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    guild::invalidate(guild_id);
    Ok(())
}

pub async fn everyone_perms(db: &SqlitePool, actor: Id, guild_id: Id, perms: u64) -> Res<()> {
    let g = guild_with(db, actor, guild_id, perm::MANAGE_ROLES, "No tienes permiso para cambiar los permisos").await?;
    let perms = perms & perm::ALL;
    require_grantable(&g, actor, perms & !g.everyone)?;
    sqlx::query("UPDATE guilds SET everyone_perms = ? WHERE id = ?").bind(perms as i64).bind(guild_id).execute(db).await?;
    guild::invalidate(guild_id);
    Ok(())
}

pub async fn member_role(db: &SqlitePool, actor: Id, guild_id: Id, target: Id, role_id: Id, on: bool) -> Res<()> {
    let g = guild_with(db, actor, guild_id, perm::MANAGE_ROLES, "No tienes permiso para dar roles").await?;
    let role = g.roles.iter().find(|r| r.id == role_id).ok_or_else(|| ApiErr::new("not_found", "Ese rol ya no existe"))?;
    require_role_below(&g, actor, role.position)?;
    if !g.is_member(target) {
        return Err(ApiErr::new("not_found", "Esa persona ya no está en el servidor"));
    }
    if on {
        sqlx::query("INSERT OR IGNORE INTO member_roles (guild_id, user_id, role_id) VALUES (?, ?, ?)")
    } else {
        sqlx::query("DELETE FROM member_roles WHERE guild_id = ? AND user_id = ? AND role_id = ?")
    }
    .bind(guild_id)
    .bind(target)
    .bind(role_id)
    .execute(db)
    .await?;
    guild::invalidate(guild_id);
    Ok(())
}

// ---------- miembros ----------

pub async fn set_nick(db: &SqlitePool, actor: Id, guild_id: Id, target: Id, nick: &str) -> Res<()> {
    let g = guild::get(db, guild_id).await?;
    if actor == target {
        g.require(actor, None, perm::CHANGE_NICK, "No tienes permiso para cambiarte el apodo")?;
    } else {
        g.require(actor, None, perm::MANAGE_NICKS, "No tienes permiso para cambiar apodos")?;
        g.require_outranks(actor, target)?;
    }
    let nick = if nick.trim().is_empty() { None } else { Some(proto::clean_label(nick, 32, "apodo").map_err(bad)?) };
    sqlx::query("UPDATE members SET nick = ? WHERE guild_id = ? AND user_id = ?")
        .bind(nick)
        .bind(guild_id)
        .bind(target)
        .execute(db)
        .await?;
    guild::invalidate(guild_id);
    Ok(())
}

/// Banea (y saca si está). Devuelve si era miembro.
pub async fn ban(db: &SqlitePool, actor: Id, guild_id: Id, target: Id, reason: &str) -> Res<bool> {
    let g = guild_with(db, actor, guild_id, perm::BAN, "No tienes permiso para banear").await?;
    if target == g.owner_id || target == actor {
        return Err(ApiErr::bad("No puedes banear a esa persona"));
    }
    let member = g.is_member(target);
    if member {
        g.require_outranks(actor, target)?;
    }
    let reason: String = reason.trim().chars().filter(|c| !c.is_control()).take(200).collect();
    let mut tx = db.begin().await?;
    sqlx::query("INSERT OR REPLACE INTO bans (guild_id, user_id, reason, by_id, created_at) VALUES (?, ?, ?, ?, ?)")
        .bind(guild_id)
        .bind(target)
        .bind(&reason)
        .bind(actor)
        .bind(now_ms())
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM members WHERE guild_id = ? AND user_id = ?").bind(guild_id).bind(target).execute(&mut *tx).await?;
    tx.commit().await?;
    guild::invalidate(guild_id);
    Ok(member)
}

pub async fn unban(db: &SqlitePool, actor: Id, guild_id: Id, target: Id) -> Res<()> {
    guild_with(db, actor, guild_id, perm::BAN, "No tienes permiso para quitar baneos").await?;
    sqlx::query("DELETE FROM bans WHERE guild_id = ? AND user_id = ?").bind(guild_id).bind(target).execute(db).await?;
    Ok(())
}

pub async fn bans(db: &SqlitePool, actor: Id, guild_id: Id) -> Res<Vec<BanEntry>> {
    guild_with(db, actor, guild_id, perm::BAN, "No tienes permiso para ver los baneos").await?;
    let rows = sqlx::query(&format!(
        "SELECT {USER_COLS}, b.reason, b.created_at FROM bans b JOIN users u ON u.id = b.user_id
         WHERE b.guild_id = ? ORDER BY b.created_at DESC LIMIT 500"
    ))
    .bind(guild_id)
    .fetch_all(db)
    .await?;
    use sqlx::Row;
    Ok(rows.iter().map(|r| BanEntry { user: row_user(r, 0), reason: r.get(4), at: r.get(5) }).collect())
}

/// Aísla a alguien por unos minutos (0 = quitar). Devuelve hasta cuándo.
pub async fn timeout(db: &SqlitePool, actor: Id, guild_id: Id, target: Id, minutes: u32) -> Res<i64> {
    let g = guild_with(db, actor, guild_id, perm::TIMEOUT, "No tienes permiso para aislar").await?;
    g.require_outranks(actor, target)?;
    if minutes > 0 && g.has(target, None, perm::ADMIN) {
        return Err(ApiErr::bad("No se puede aislar a un administrador"));
    }
    let until = if minutes == 0 { 0 } else { now_ms() + minutes.min(MAX_TIMEOUT_MIN) as i64 * 60_000 };
    sqlx::query("UPDATE members SET timeout_until = ? WHERE guild_id = ? AND user_id = ?")
        .bind(until)
        .bind(guild_id)
        .bind(target)
        .execute(db)
        .await?;
    guild::invalidate(guild_id);
    Ok(until)
}

/// Silencio o sordera de servidor (dura hasta que alguien lo quite).
pub async fn server_voice(db: &SqlitePool, actor: Id, guild_id: Id, target: Id, deaf: bool, on: bool) -> Res<()> {
    let g = guild::get(db, guild_id).await?;
    if deaf {
        g.require(actor, None, perm::DEAFEN_MEMBERS, "No tienes permiso para ensordecer a otros")?;
    } else {
        g.require(actor, None, perm::MUTE_MEMBERS, "No tienes permiso para silenciar a otros")?;
    }
    if actor != target {
        g.require_outranks(actor, target)?;
    }
    let col = if deaf { "server_deaf" } else { "server_mute" };
    sqlx::query(&format!("UPDATE members SET {col} = ? WHERE guild_id = ? AND user_id = ?"))
        .bind(on)
        .bind(guild_id)
        .bind(target)
        .execute(db)
        .await?;
    guild::invalidate(guild_id);
    Ok(())
}

// ---------- categorías ----------

async fn category_guild(db: &SqlitePool, category_id: Id) -> Res<Id> {
    let row: Option<(Id,)> = sqlx::query_as("SELECT guild_id FROM categories WHERE id = ?")
        .bind(category_id)
        .fetch_optional(db)
        .await?;
    row.map(|r| r.0).ok_or_else(|| ApiErr::new("not_found", "Esa categoría ya no existe"))
}

pub async fn category_create(db: &SqlitePool, actor: Id, guild_id: Id, name: &str) -> Res<()> {
    let g = guild_with(db, actor, guild_id, perm::MANAGE_CHANNELS, "No tienes permiso para crear categorías").await?;
    if g.categories.len() >= MAX_CATEGORIES {
        return Err(ApiErr::new("limit", "Este servidor ya tiene 50 categorías"));
    }
    let name = proto::clean_label(name, 32, "categoría").map_err(bad)?;
    let pos = g.categories.iter().map(|c| c.position).max().unwrap_or(-1) + 1;
    sqlx::query("INSERT INTO categories (guild_id, name, position) VALUES (?, ?, ?)")
        .bind(guild_id)
        .bind(&name)
        .bind(pos)
        .execute(db)
        .await?;
    guild::invalidate(guild_id);
    Ok(())
}

pub async fn category_rename(db: &SqlitePool, actor: Id, category_id: Id, name: &str) -> Res<Id> {
    let guild_id = category_guild(db, category_id).await?;
    guild_with(db, actor, guild_id, perm::MANAGE_CHANNELS, "No tienes permiso para editar categorías").await?;
    let name = proto::clean_label(name, 32, "categoría").map_err(bad)?;
    sqlx::query("UPDATE categories SET name = ? WHERE id = ?").bind(&name).bind(category_id).execute(db).await?;
    guild::invalidate(guild_id);
    Ok(guild_id)
}

/// Borra la categoría; sus canales quedan sueltos (no se borran).
pub async fn category_delete(db: &SqlitePool, actor: Id, category_id: Id) -> Res<Id> {
    let guild_id = category_guild(db, category_id).await?;
    guild_with(db, actor, guild_id, perm::MANAGE_CHANNELS, "No tienes permiso para borrar categorías").await?;
    sqlx::query("DELETE FROM categories WHERE id = ?").bind(category_id).execute(db).await?;
    guild::invalidate(guild_id);
    Ok(guild_id)
}

pub async fn category_move(db: &SqlitePool, actor: Id, category_id: Id, up: bool) -> Res<Id> {
    let guild_id = category_guild(db, category_id).await?;
    let g = guild_with(db, actor, guild_id, perm::MANAGE_CHANNELS, "No tienes permiso para ordenar categorías").await?;
    let mut ids: Vec<Id> = g.categories.iter().map(|c| c.id).collect();
    let i = ids.iter().position(|&c| c == category_id).unwrap_or(0);
    let j = if up { i.wrapping_sub(1) } else { i + 1 };
    if j < ids.len() {
        ids.swap(i, j);
        let mut tx = db.begin().await?;
        for (k, id) in ids.iter().enumerate() {
            sqlx::query("UPDATE categories SET position = ? WHERE id = ?").bind(k as i64).bind(id).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        guild::invalidate(guild_id);
    }
    Ok(guild_id)
}

// ---------- canales ----------

pub struct ChannelEdit<'a> {
    pub name: &'a str,
    pub topic: &'a str,
    pub user_limit: u32,
    pub parent_id: Option<Id>,
    pub overwrites: &'a [Overwrite],
    pub slowmode: u32,
}

pub async fn channel_edit(db: &SqlitePool, actor: Id, channel_id: Id, e: ChannelEdit<'_>) -> Res<Id> {
    let (guild_id, kind) = guild_channel(db, channel_id).await?;
    let g = guild::get(db, guild_id).await?;
    g.require(actor, Some(channel_id), perm::MANAGE_CHANNELS, "No tienes permiso para editar ese canal")?;
    let name = match kind {
        ChannelKind::Voice => proto::clean_voice_name(e.name),
        _ => proto::clean_channel_name(e.name),
    }
    .map_err(ApiErr::bad)?;
    let topic = proto::clean_topic(e.topic).map_err(ApiErr::bad)?;
    let limit = if kind == ChannelKind::Voice { e.user_limit.min(99) } else { 0 };
    // Modo lento: solo en texto y con uno de los valores de la lista
    let slowmode = if kind == ChannelKind::Text && proto::SLOWMODE_STEPS.contains(&e.slowmode) { e.slowmode } else { 0 };
    if let Some(p) = e.parent_id {
        if !g.categories.iter().any(|c| c.id == p) {
            return Err(ApiErr::bad("Esa categoría no existe"));
        }
    }
    if e.overwrites.len() > 60 {
        return Err(ApiErr::bad("Demasiados permisos en un canal"));
    }
    let old = g.channel(channel_id).map(|c| c.overwrites.clone()).unwrap_or_default();
    let mine = actor_perms(&g, actor);
    for o in e.overwrites {
        if o.role_id != 0 && !g.roles.iter().any(|r| r.id == o.role_id) {
            return Err(ApiErr::bad("Ese rol no existe"));
        }
        // Solo hay que tener lo que cambia respecto a como estaba
        let prev = old.iter().find(|p| p.role_id == o.role_id).copied().unwrap_or(Overwrite { role_id: 0, allow: 0, deny: 0 });
        let changed = (o.allow ^ prev.allow) | (o.deny ^ prev.deny);
        if changed & perm::CHANNEL & !mine != 0 {
            return Err(ApiErr::forbidden("No puedes cambiar permisos que tú no tienes"));
        }
    }
    let mut tx = db.begin().await?;
    sqlx::query("UPDATE channels SET name = ?, topic = ?, user_limit = ?, slowmode = ?, parent_id = ? WHERE id = ?")
        .bind(&name)
        .bind(&topic)
        .bind(limit as i64)
        .bind(slowmode as i64)
        .bind(e.parent_id)
        .bind(channel_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM channel_perms WHERE channel_id = ?").bind(channel_id).execute(&mut *tx).await?;
    for o in e.overwrites {
        let (allow, deny) = (o.allow & perm::CHANNEL, o.deny & perm::CHANNEL & !o.allow);
        if allow == 0 && deny == 0 {
            continue;
        }
        sqlx::query("INSERT OR REPLACE INTO channel_perms (channel_id, role_id, allow, deny) VALUES (?, ?, ?, ?)")
            .bind(channel_id)
            .bind(o.role_id)
            .bind(allow as i64)
            .bind(deny as i64)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    guild::invalidate(guild_id);
    Ok(guild_id)
}

/// Sube o baja un canal entre los de su misma categoría y tipo.
pub async fn channel_move(db: &SqlitePool, actor: Id, channel_id: Id, up: bool) -> Res<Id> {
    let (guild_id, _) = guild_channel(db, channel_id).await?;
    let g = guild_with(db, actor, guild_id, perm::MANAGE_CHANNELS, "No tienes permiso para ordenar canales").await?;
    let me = g.channel(channel_id).ok_or_else(|| ApiErr::new("not_found", "Ese canal ya no existe"))?;
    // g.channels ya viene ordenado por posición
    let mut sib: Vec<Id> =
        g.channels.iter().filter(|c| c.parent_id == me.parent_id && c.kind == me.kind).map(|c| c.id).collect();
    let i = sib.iter().position(|&c| c == channel_id).unwrap_or(0);
    let j = if up { i.wrapping_sub(1) } else { i + 1 };
    if j < sib.len() {
        sib.swap(i, j);
        // Reusa las posiciones que ya tenían esos canales, en orden
        let mut slots: Vec<i32> = g.channels.iter().filter(|c| sib.contains(&c.id)).map(|c| c.position).collect();
        slots.sort_unstable();
        slots.dedup();
        if slots.len() < sib.len() {
            let base = g.channels.iter().map(|c| c.position).max().unwrap_or(0) + 1;
            slots = (0..sib.len() as i32).map(|k| base + k).collect();
        }
        let mut tx = db.begin().await?;
        for (id, pos) in sib.iter().zip(slots) {
            sqlx::query("UPDATE channels SET position = ? WHERE id = ?").bind(pos as i64).bind(id).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        guild::invalidate(guild_id);
    }
    Ok(guild_id)
}
