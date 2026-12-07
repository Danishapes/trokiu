//! Quién puede ver y hacer qué en cada canal.

use super::*;

// ---------- acceso a canales ----------

/// Quién puede ver un canal y qué puede hacer en él quien pregunta.
pub struct Access {
    pub kind: ChannelKind,
    pub guild: Option<Id>,
    /// Todos los que deben recibir lo que pase en el canal.
    pub audience: Vec<Id>,
    /// Permisos de quien pregunta en ese canal.
    pub perms: u64,
    /// Aislado hasta (para el mensaje de error).
    pub timeout_until: i64,
}

impl Access {
    pub fn require(&self, p: u64, msg: &'static str) -> Res<()> {
        if self.perms & p == p {
            return Ok(());
        }
        if self.timeout_until > now_ms() {
            return Err(ApiErr::new("timeout", "Estás aislado en este servidor por un rato"));
        }
        Err(ApiErr::forbidden(msg))
    }
}

/// Lo que se puede hacer en un privado.
pub(super) const DM_PERMS: u64 = perm::VIEW | perm::SEND | perm::ATTACH | perm::REACT | perm::CONNECT | perm::SPEAK | perm::STREAM;

pub async fn channel_access(db: &SqlitePool, user: Id, channel_id: Id) -> Res<Access> {
    let row: Option<(Option<Id>, String, Option<Id>, Option<Id>, Option<Id>)> =
        sqlx::query_as("SELECT guild_id, kind, dm_a, dm_b, thread_parent FROM channels WHERE id = ?")
            .bind(channel_id)
            .fetch_optional(db)
            .await?;
    let no = || ApiErr::forbidden("No tienes acceso a ese canal");
    let Some((guild, kind, a, b, thread_parent)) = row else { return Err(no()) };
    // Un hilo tiene los permisos y la audiencia de su canal
    let perm_channel = thread_parent.unwrap_or(channel_id);
    let kind = ChannelKind::from_db(&kind);
    match (kind, guild) {
        (ChannelKind::Dm, _) => {
            let (a, b) = (a.ok_or_else(no)?, b.ok_or_else(no)?);
            if user != a && user != b {
                return Err(no());
            }
            if crate::account::blocked_pair(db, a, b).await? {
                return Err(ApiErr::forbidden("Esta conversación está bloqueada"));
            }
            Ok(Access { kind, guild: None, audience: vec![a, b], perms: DM_PERMS, timeout_until: 0 })
        }
        (ChannelKind::Group, _) => {
            let audience = crate::groups::member_ids(db, channel_id).await?;
            if !audience.contains(&user) {
                return Err(no());
            }
            Ok(Access { kind, guild: None, audience, perms: DM_PERMS, timeout_until: 0 })
        }
        (_, Some(gid)) => {
            let g = guild::get(db, gid).await?;
            let perms = g.perms(user, Some(perm_channel));
            if perms & perm::VIEW == 0 {
                return Err(no());
            }
            Ok(Access {
                kind,
                guild: Some(gid),
                audience: g.audience(perm_channel),
                perms,
                timeout_until: g.members.get(&user).map(|m| m.timeout_until).unwrap_or(0),
            })
        }
        _ => Err(no()),
    }
}
