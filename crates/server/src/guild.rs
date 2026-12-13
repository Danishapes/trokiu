//! Un servidor con sus roles, canales y permisos, cargado en pocas consultas y
//! guardado en memoria. Lo que ve y puede hacer cada miembro se calcula aquí,
//! sin ir a la base en cada mensaje. Cualquier cambio llama a `invalidate`.

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
};

use sqlx::SqlitePool;
use trokiu_proto::{Category, Channel, ChannelKind, Emoji, Guild, Id, Overwrite, Role, Sound, perm};

use crate::db::{ApiErr, Res, now_ms};

#[derive(Debug, Clone, Default)]
pub struct MemberInfo {
    pub roles: Vec<Id>,
    pub nick: Option<String>,
    pub timeout_until: i64,
    pub server_mute: bool,
    pub server_deaf: bool,
    /// Foto propia en este servidor.
    pub avatar: Option<String>,
}

#[derive(Debug)]
pub struct GuildData {
    pub id: Id,
    pub name: String,
    pub owner_id: Id,
    pub invite: String,
    pub icon: Option<String>,
    /// Imagen grande arriba de la lista de canales.
    pub banner: Option<String>,
    pub description: String,
    pub everyone: u64,
    /// De mayor a menor posición.
    pub roles: Vec<Role>,
    pub categories: Vec<Category>,
    /// Sin `perms` (eso depende de quién mira).
    pub channels: Vec<Channel>,
    pub members: HashMap<Id, MemberInfo>,
    pub emojis: Vec<Emoji>,
    pub sounds: Vec<Sound>,
}

/// (generación, datos). La generación evita guardar datos viejos si algo
/// cambió mientras se cargaban.
static CACHE: LazyLock<Mutex<HashMap<Id, (u64, Option<Arc<GuildData>>)>>> = LazyLock::new(Default::default);

/// Hay que llamarla después de cualquier cambio en ese servidor.
pub fn invalidate(guild_id: Id) {
    let mut c = CACHE.lock().unwrap();
    let e = c.entry(guild_id).or_insert((0, None));
    e.0 += 1;
    e.1 = None;
}

pub async fn get(db: &SqlitePool, guild_id: Id) -> Res<Arc<GuildData>> {
    let generation = {
        let c = CACHE.lock().unwrap();
        match c.get(&guild_id) {
            Some((_, Some(d))) => return Ok(d.clone()),
            Some((g, None)) => *g,
            None => 0,
        }
    };
    let data = Arc::new(load(db, guild_id).await?);
    let mut c = CACHE.lock().unwrap();
    let e = c.entry(guild_id).or_insert((generation, None));
    if e.0 == generation {
        e.1 = Some(data.clone());
    }
    Ok(data)
}

async fn load(db: &SqlitePool, guild_id: Id) -> Res<GuildData> {
    let (name, owner_id, invite, icon, everyone, banner, description): (String, Id, String, Option<String>, i64, Option<String>, String) =
        sqlx::query_as("SELECT name, owner_id, invite, icon, everyone_perms, banner, description FROM guilds WHERE id = ?")
            .bind(guild_id)
            .fetch_optional(db)
            .await?
            .ok_or_else(|| ApiErr::new("not_found", "Ese servidor ya no existe"))?;
    let roles: Vec<(Id, String, i64, i64, i64, bool)> = sqlx::query_as(
        "SELECT id, name, color, perms, position, hoist FROM roles WHERE guild_id = ? ORDER BY position DESC, id",
    )
    .bind(guild_id)
    .fetch_all(db)
    .await?;
    let categories: Vec<(Id, String, i64)> =
        sqlx::query_as("SELECT id, name, position FROM categories WHERE guild_id = ? ORDER BY position, id")
            .bind(guild_id)
            .fetch_all(db)
            .await?;
    let chans: Vec<(Id, String, String, Option<Id>, i64, String, i64, i64)> = sqlx::query_as(
        "SELECT id, name, kind, parent_id, position, topic, user_limit, slowmode FROM channels WHERE guild_id = ? AND kind != 'thread' ORDER BY position, id",
    )
    .bind(guild_id)
    .fetch_all(db)
    .await?;
    let ows: Vec<(Id, Id, i64, i64)> = sqlx::query_as(
        "SELECT cp.channel_id, cp.role_id, cp.allow, cp.deny FROM channel_perms cp
         JOIN channels c ON c.id = cp.channel_id WHERE c.guild_id = ?",
    )
    .bind(guild_id)
    .fetch_all(db)
    .await?;
    let members: Vec<(Id, Option<String>, i64, bool, bool, Option<String>)> = sqlx::query_as(
        "SELECT user_id, nick, timeout_until, server_mute, server_deaf, avatar FROM members WHERE guild_id = ?",
    )
    .bind(guild_id)
    .fetch_all(db)
    .await?;
    let member_roles: Vec<(Id, Id)> = sqlx::query_as("SELECT user_id, role_id FROM member_roles WHERE guild_id = ?")
        .bind(guild_id)
        .fetch_all(db)
        .await?;
    let emojis: Vec<(Id, String, String)> =
        sqlx::query_as("SELECT id, name, file_id FROM emojis WHERE guild_id = ? ORDER BY name")
            .bind(guild_id)
            .fetch_all(db)
            .await?;
    let sounds: Vec<(Id, String, String)> =
        sqlx::query_as("SELECT id, name, file_id FROM sounds WHERE guild_id = ? ORDER BY name")
            .bind(guild_id)
            .fetch_all(db)
            .await?;

    let mut by_channel: HashMap<Id, Vec<Overwrite>> = HashMap::new();
    for (c, role_id, allow, deny) in ows {
        by_channel.entry(c).or_default().push(Overwrite { role_id, allow: allow as u64, deny: deny as u64 });
    }
    let mut members: HashMap<Id, MemberInfo> = members
        .into_iter()
        .map(|(u, nick, timeout_until, server_mute, server_deaf, avatar)| {
            (u, MemberInfo { roles: Vec::new(), nick, timeout_until, server_mute, server_deaf, avatar })
        })
        .collect();
    for (u, r) in member_roles {
        if let Some(m) = members.get_mut(&u) {
            m.roles.push(r);
        }
    }
    Ok(GuildData {
        id: guild_id,
        name,
        owner_id,
        invite,
        icon,
        banner,
        description,
        everyone: everyone as u64,
        roles: roles
            .into_iter()
            .map(|(id, name, color, perms, position, hoist)| Role {
                id,
                name,
                color: color as u32,
                perms: perms as u64,
                position: position as i32,
                hoist,
            })
            .collect(),
        categories: categories.into_iter().map(|(id, name, position)| Category { id, name, position: position as i32 }).collect(),
        channels: chans
            .into_iter()
            .map(|(id, name, kind, parent_id, position, topic, user_limit, slowmode)| Channel {
                overwrites: by_channel.remove(&id).unwrap_or_default(),
                id,
                guild_id,
                name,
                kind: ChannelKind::from_db(&kind),
                parent_id,
                position: position as i32,
                topic,
                user_limit: user_limit as u32,
                slowmode: slowmode as u32,
                perms: 0,
            })
            .collect(),
        members,
        emojis: emojis.into_iter().map(|(id, name, file)| Emoji { id, name, file }).collect(),
        sounds: sounds.into_iter().map(|(id, name, file)| Sound { id, name, file }).collect(),
    })
}

impl GuildData {
    pub fn is_member(&self, user: Id) -> bool {
        self.members.contains_key(&user)
    }

    pub fn member_ids(&self) -> Vec<Id> {
        self.members.keys().copied().collect()
    }

    pub fn timed_out(&self, user: Id) -> bool {
        self.members.get(&user).is_some_and(|m| m.timeout_until > now_ms())
    }

    fn role_perms(&self, user: Id) -> Vec<(Id, u64)> {
        let Some(m) = self.members.get(&user) else { return Vec::new() };
        self.roles.iter().filter(|r| m.roles.contains(&r.id)).map(|r| (r.id, r.perms)).collect()
    }

    pub fn channel(&self, id: Id) -> Option<&Channel> {
        self.channels.iter().find(|c| c.id == id)
    }

    /// Permisos de `user` en el servidor, o en un canal.
    pub fn perms(&self, user: Id, channel: Option<Id>) -> u64 {
        self.perms_at(user, channel, self.timed_out(user))
    }

    /// Sin contar el aislamiento (la app lo muestra aparte y sabe cuándo termina).
    fn perms_at(&self, user: Id, channel: Option<Id>, timed_out: bool) -> u64 {
        if !self.is_member(user) {
            return 0;
        }
        let ows = match channel {
            Some(c) => match self.channel(c) {
                Some(ch) => Some(ch.overwrites.as_slice()),
                None => return 0,
            },
            None => None,
        };
        perm::compute(user == self.owner_id, self.everyone, &self.role_perms(user), ows, timed_out)
    }

    pub fn has(&self, user: Id, channel: Option<Id>, p: u64) -> bool {
        self.perms(user, channel) & p == p
    }

    /// Exige un permiso o devuelve un error claro.
    pub fn require(&self, user: Id, channel: Option<Id>, p: u64, msg: &'static str) -> Res<()> {
        if !self.is_member(user) {
            return Err(ApiErr::new("forbidden", "No eres miembro de ese servidor"));
        }
        if self.has(user, channel, p) { Ok(()) } else { Err(ApiErr::new("forbidden", msg)) }
    }

    /// Posición del rol más alto (el dueño está por encima de todo).
    pub fn top(&self, user: Id) -> i32 {
        if user == self.owner_id {
            return i32::MAX;
        }
        let Some(m) = self.members.get(&user) else { return -1 };
        self.roles.iter().filter(|r| m.roles.contains(&r.id)).map(|r| r.position).max().unwrap_or(0)
    }

    /// ¿Puede `actor` moderar a `target`? (tiene que estar más arriba)
    pub fn outranks(&self, actor: Id, target: Id) -> bool {
        target != self.owner_id && actor != target && (actor == self.owner_id || self.top(actor) > self.top(target))
    }

    pub fn require_outranks(&self, actor: Id, target: Id) -> Res<()> {
        if self.outranks(actor, target) {
            Ok(())
        } else {
            Err(ApiErr::new("forbidden", "No puedes hacerle eso a alguien con un rol igual o más alto que el tuyo"))
        }
    }

    /// Quiénes ven ese canal.
    pub fn audience(&self, channel: Id) -> Vec<Id> {
        self.members.keys().copied().filter(|&u| self.has(u, Some(channel), perm::VIEW)).collect()
    }

    /// El servidor tal como lo ve `user`: solo los canales que puede ver,
    /// con sus permisos ya calculados.
    pub fn view(&self, user: Id) -> Guild {
        let gperms = self.perms_at(user, None, false);
        let manage = gperms & perm::MANAGE_CHANNELS != 0;
        let channels = self
            .channels
            .iter()
            .filter_map(|c| {
                let p = self.perms_at(user, Some(c.id), false);
                (p & perm::VIEW != 0).then(|| Channel {
                    perms: p,
                    overwrites: if manage { c.overwrites.clone() } else { Vec::new() },
                    ..c.clone()
                })
            })
            .collect();
        Guild {
            id: self.id,
            name: self.name.clone(),
            owner_id: self.owner_id,
            invite: if gperms & perm::CREATE_INVITE != 0 { self.invite.clone() } else { String::new() },
            channels,
            icon: self.icon.clone(),
            banner: self.banner.clone(),
            description: self.description.clone(),
            categories: self.categories.clone(),
            roles: self.roles.clone(),
            everyone_perms: self.everyone,
            perms: gperms,
            emojis: self.emojis.clone(),
            sounds: self.sounds.clone(),
        }
    }
}
