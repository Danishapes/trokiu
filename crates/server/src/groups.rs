//! Grupos de mensajes privados (hasta 10 personas) y mesa de sonidos de los servidores.

use sqlx::{Row, SqlitePool};
use trokiu_proto::{self as proto, Dm, GroupInfo, Id, User, perm};

use crate::{
    db::{ApiErr, Res, USER_COLS, are_friends, guild_with, keep_file, now_ms, row_user},
    guild,
};

// ---------- grupos ----------

pub async fn member_ids(db: &SqlitePool, channel: Id) -> Res<Vec<Id>> {
    let rows: Vec<(Id,)> = sqlx::query_as("SELECT user_id FROM group_members WHERE channel_id = ? ORDER BY joined_at")
        .bind(channel)
        .fetch_all(db)
        .await?;
    Ok(rows.into_iter().map(|r| r.0).collect())
}

async fn members(db: &SqlitePool, channel: Id) -> Res<Vec<User>> {
    let rows = sqlx::query(&format!(
        "SELECT {USER_COLS} FROM group_members g JOIN users u ON u.id = g.user_id WHERE g.channel_id = ? ORDER BY g.joined_at"
    ))
    .bind(channel)
    .fetch_all(db)
    .await?;
    Ok(rows.iter().map(|r| row_user(r, 0)).collect())
}

/// El grupo como lo ve `viewer` (en `user` va otro miembro, para apps viejas).
pub async fn group_dm(db: &SqlitePool, channel: Id, viewer: Id) -> Res<Dm> {
    let row: Option<(String, Option<Id>, Option<String>)> =
        sqlx::query_as("SELECT name, dm_a, icon FROM channels WHERE id = ? AND kind = 'group'").bind(channel).fetch_optional(db).await?;
    let Some((name, owner, icon)) = row else { return Err(ApiErr::new("not_found", "Ese grupo ya no existe")) };
    let members = members(db, channel).await?;
    let (last,): (Option<Id>,) =
        sqlx::query_as("SELECT MAX(id) FROM messages WHERE channel_id = ?").bind(channel).fetch_one(db).await?;
    let user = members.iter().find(|u| u.id != viewer).or(members.first()).cloned().unwrap_or_default();
    Ok(Dm {
        channel_id: channel,
        user,
        last_message: last.unwrap_or(0),
        group: Some(GroupInfo { name, owner: owner.unwrap_or(0), members, icon }),
    })
}

/// Los grupos donde está el usuario.
pub async fn groups_for(db: &SqlitePool, user: Id) -> Res<Vec<Dm>> {
    let ids: Vec<(Id,)> = sqlx::query_as("SELECT channel_id FROM group_members WHERE user_id = ?").bind(user).fetch_all(db).await?;
    let mut out = Vec::new();
    for (c,) in ids {
        out.push(group_dm(db, c, user).await?);
    }
    Ok(out)
}

fn clean_group_name(name: &str) -> Res<String> {
    let n: String = name.trim().chars().filter(|c| !c.is_control()).collect();
    if n.chars().count() > 50 {
        return Err(ApiErr::bad("El nombre del grupo es muy largo (máx. 50)"));
    }
    Ok(n)
}

/// Crea un grupo con amigos tuyos. Devuelve el canal y todos los miembros.
pub async fn create(db: &SqlitePool, me: Id, ids: &[Id], name: &str) -> Res<(Id, Vec<Id>)> {
    let mut all: Vec<Id> = vec![me];
    for &u in ids {
        if u != me && !all.contains(&u) {
            all.push(u);
        }
    }
    if all.len() < 3 {
        return Err(ApiErr::bad("Un grupo necesita al menos 2 personas más (para una, usa un privado)"));
    }
    if all.len() > proto::MAX_GROUP {
        return Err(ApiErr::bad("Un grupo puede tener hasta 10 personas"));
    }
    for &u in &all[1..] {
        if !are_friends(db, me, u).await? {
            return Err(ApiErr::forbidden("Solo puedes meter a tus amigos en un grupo"));
        }
    }
    let name = clean_group_name(name)?;
    let now = now_ms();
    let mut tx = db.begin().await?;
    let id = sqlx::query("INSERT INTO channels (guild_id, name, kind, dm_a, created_at) VALUES (NULL, ?, 'group', ?, ?)")
        .bind(&name)
        .bind(me)
        .bind(now)
        .execute(&mut *tx)
        .await?
        .last_insert_rowid();
    for (i, u) in all.iter().enumerate() {
        sqlx::query("INSERT INTO group_members (channel_id, user_id, joined_at) VALUES (?, ?, ?)")
            .bind(id)
            .bind(u)
            .bind(now + i as i64)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok((id, all))
}

async fn require_member(db: &SqlitePool, channel: Id, user: Id) -> Res<Vec<Id>> {
    let ids = member_ids(db, channel).await?;
    if !ids.contains(&user) {
        return Err(ApiErr::forbidden("No estás en ese grupo"));
    }
    Ok(ids)
}

/// Mete a un amigo tuyo. Devuelve todos los miembros.
pub async fn add(db: &SqlitePool, me: Id, channel: Id, user: Id) -> Res<Vec<Id>> {
    let ids = require_member(db, channel, me).await?;
    if ids.contains(&user) {
        return Ok(ids);
    }
    if ids.len() >= proto::MAX_GROUP {
        return Err(ApiErr::bad("El grupo ya tiene 10 personas"));
    }
    if !are_friends(db, me, user).await? {
        return Err(ApiErr::forbidden("Solo puedes meter a tus amigos"));
    }
    sqlx::query("INSERT INTO group_members (channel_id, user_id, joined_at) VALUES (?, ?, ?)")
        .bind(channel)
        .bind(user)
        .bind(now_ms())
        .execute(db)
        .await?;
    member_ids(db, channel).await
}

/// Te sales. Devuelve quiénes quedan (si no queda nadie, el grupo se borra).
pub async fn leave(db: &SqlitePool, me: Id, channel: Id) -> Res<Vec<Id>> {
    require_member(db, channel, me).await?;
    sqlx::query("DELETE FROM group_members WHERE channel_id = ? AND user_id = ?").bind(channel).bind(me).execute(db).await?;
    let rest = member_ids(db, channel).await?;
    if rest.is_empty() {
        sqlx::query("DELETE FROM channels WHERE id = ?").bind(channel).execute(db).await?;
    } else {
        // Si se fue el dueño, pasa al que lleva más tiempo
        sqlx::query("UPDATE channels SET dm_a = ? WHERE id = ? AND dm_a = ?").bind(rest[0]).bind(channel).bind(me).execute(db).await?;
    }
    Ok(rest)
}

/// Solo el dueño del grupo (el que lo creó o a quien se lo pasaron).
async fn require_owner(db: &SqlitePool, channel: Id, user: Id) -> Res<Vec<Id>> {
    let ids = require_member(db, channel, user).await?;
    let owner: Option<(Option<Id>,)> = sqlx::query_as("SELECT dm_a FROM channels WHERE id = ?").bind(channel).fetch_optional(db).await?;
    if owner.and_then(|o| o.0) != Some(user) {
        return Err(ApiErr::forbidden("Solo el dueño del grupo puede hacer eso"));
    }
    Ok(ids)
}

/// El dueño saca a alguien. Devuelve quiénes quedan.
pub async fn kick(db: &SqlitePool, me: Id, channel: Id, user: Id) -> Res<Vec<Id>> {
    let ids = require_owner(db, channel, me).await?;
    if user == me || !ids.contains(&user) {
        return Err(ApiErr::bad("Esa persona no está en el grupo"));
    }
    sqlx::query("DELETE FROM group_members WHERE channel_id = ? AND user_id = ?").bind(channel).bind(user).execute(db).await?;
    member_ids(db, channel).await
}

/// El dueño le pasa el grupo a otro miembro.
pub async fn set_owner(db: &SqlitePool, me: Id, channel: Id, user: Id) -> Res<Vec<Id>> {
    let ids = require_owner(db, channel, me).await?;
    if !ids.contains(&user) {
        return Err(ApiErr::bad("Esa persona no está en el grupo"));
    }
    sqlx::query("UPDATE channels SET dm_a = ? WHERE id = ?").bind(user).bind(channel).execute(db).await?;
    Ok(ids)
}

pub async fn rename(db: &SqlitePool, me: Id, channel: Id, name: &str) -> Res<Vec<Id>> {
    let ids = require_member(db, channel, me).await?;
    let name = clean_group_name(name)?;
    sqlx::query("UPDATE channels SET name = ? WHERE id = ?").bind(&name).bind(channel).execute(db).await?;
    Ok(ids)
}

/// Cambia (o quita) la foto del grupo. Cualquier miembro puede hacerlo, como el nombre.
pub async fn set_icon(db: &SqlitePool, me: Id, channel: Id, icon: Option<&str>) -> Res<Vec<Id>> {
    let ids = require_member(db, channel, me).await?;
    if let Some(i) = icon {
        crate::db::keep_image(db, me, i, "La foto del grupo tiene que ser una imagen").await?;
    }
    sqlx::query("UPDATE channels SET icon = ? WHERE id = ?").bind(icon).bind(channel).execute(db).await?;
    Ok(ids)
}

// ---------- mesa de sonidos ----------

pub async fn sound_create(db: &SqlitePool, me: Id, guild_id: Id, name: &str, file: &str) -> Res<()> {
    let g = guild_with(db, me, guild_id, perm::MANAGE_EMOJIS, "No tienes permiso para gestionar los sonidos").await?;
    if g.sounds.len() >= 40 {
        return Err(ApiErr::new("limit", "Este servidor ya tiene 40 sonidos"));
    }
    let name = proto::clean_label(name, 24, "sonido").map_err(|e| ApiErr::new("invalid", e))?;
    let row = sqlx::query("SELECT size FROM files WHERE id = ? AND owner_id = ? AND gone = 0")
        .bind(file)
        .bind(me)
        .fetch_optional(db)
        .await?;
    let Some(row) = row else { return Err(ApiErr::bad("Ese archivo no existe")) };
    if row.get::<i64, _>(0) as u64 > proto::MAX_SOUND_BYTES {
        return Err(ApiErr::bad("El sonido pesa mucho (máx. 1 MB, unos segundos de audio)"));
    }
    keep_file(db, file).await?;
    sqlx::query("INSERT INTO sounds (guild_id, name, file_id, created_by, created_at) VALUES (?, ?, ?, ?, ?)")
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

/// Devuelve el servidor.
pub async fn sound_delete(db: &SqlitePool, me: Id, sound_id: Id) -> Res<Id> {
    let row: Option<(Id,)> = sqlx::query_as("SELECT guild_id FROM sounds WHERE id = ?").bind(sound_id).fetch_optional(db).await?;
    let Some((gid,)) = row else { return Err(ApiErr::new("not_found", "Ese sonido ya no existe")) };
    guild_with(db, me, gid, perm::MANAGE_EMOJIS, "No tienes permiso para gestionar los sonidos").await?;
    sqlx::query("DELETE FROM sounds WHERE id = ?").bind(sound_id).execute(db).await?;
    guild::invalidate(gid);
    Ok(gid)
}

/// Servidor de un sonido.
/// Servidor y archivo de un sonido de la mesa de sonidos.
pub async fn sound_info(db: &SqlitePool, sound_id: Id) -> Res<(Id, String)> {
    let row: Option<(Id, String)> =
        sqlx::query_as("SELECT guild_id, file_id FROM sounds WHERE id = ?").bind(sound_id).fetch_optional(db).await?;
    row.ok_or_else(|| ApiErr::new("not_found", "Ese sonido ya no existe"))
}
