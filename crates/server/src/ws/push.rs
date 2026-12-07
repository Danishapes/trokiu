//! Avisos que salen hacia otros: presencia, quién está en voz, cambios de servidor y miembros.

use super::*;

/// Avisa a todos los relacionados (servidores y amigos) del estado visible del usuario.
pub(super) async fn announce_presence(app: &App, user_id: Id, include_self: bool) {
    let status = app.hub.visible(user_id);
    if let Ok(mut ids) = db::related_ids(&app.db, user_id).await {
        if include_self {
            ids.push(user_id);
        }
        app.hub.send_to(&ids, &ServerMsg::Presence { user_id, online: status != Status::Offline, status });
    }
}

pub(super) fn scope_ids(scope: Scope) -> Option<Vec<Id>> {
    match scope {
        Scope::Dm(a, b) => Some(vec![a, b]),
        Scope::Guild(_) | Scope::Group(_) => None,
    }
}

/// Avisa a quien corresponda quién está ahora en esa sala de voz
/// (en un servidor, solo a quienes ven ese canal).
pub(super) async fn broadcast_voice(app: &App, channel_id: Id, scope: Scope) {
    let members = app.voice.members(channel_id);
    let ids = match scope {
        Scope::Guild(g) => guild::get(&app.db, g).await.map(|g| g.audience(channel_id)).unwrap_or_default(),
        Scope::Group(c) => crate::groups::member_ids(&app.db, c).await.unwrap_or_default(),
        s => scope_ids(s).unwrap_or_default(),
    };
    if matches!(scope, Scope::Dm(..) | Scope::Group(_)) {
        crate::call_log::track(app, channel_id, &members, &ids).await;
    }
    app.hub.send_to(&ids, &ServerMsg::VoiceMembers { channel_id, members });
}

/// Manda a cada miembro su propia versión del servidor (canales que ve, permisos).
pub(super) async fn push_guild(app: &App, guild_id: Id) {
    let Ok(g) = guild::get(&app.db, guild_id).await else { return };
    for u in g.member_ids() {
        app.hub.send_to(&[u], &ServerMsg::GuildUpdated(g.view(u)));
    }
}

pub(super) fn member_msg(app: &App, user: User, info: MemberInfo) -> Member {
    let status = app.hub.visible(user.id);
    let activity = app.hub.activity(user.id);
    Member {
        online: status != Status::Offline,
        status,
        user,
        roles: info.roles,
        nick: info.nick,
        timeout_until: info.timeout_until,
        server_mute: info.server_mute,
        server_deaf: info.server_deaf,
        activity,
        avatar: info.avatar,
    }
}

/// Avisa a todo el servidor que cambió un miembro (roles, apodo, aislamiento…).
/// A él además le llega el servidor actualizado (sus permisos pudieron cambiar).
pub(super) async fn push_member(app: &App, guild_id: Id, user_id: Id) -> Res<()> {
    let g = guild::get(&app.db, guild_id).await?;
    let Some(info) = g.members.get(&user_id).cloned() else { return Ok(()) };
    let user = db::user_by_id(&app.db, user_id).await?;
    let member = member_msg(app, user, info);
    app.hub.send_to(&g.member_ids(), &ServerMsg::MemberUpdated { guild_id, member });
    app.hub.send_to(&[user_id], &ServerMsg::GuildUpdated(g.view(user_id)));
    Ok(())
}

pub(super) async fn members_of(app: &App, asker: Id, guild_id: Id) -> Res<Vec<Member>> {
    Ok(db::guild_members(&app.db, asker, guild_id)
        .await?
        .into_iter()
        .map(|(user, info)| member_msg(app, user, info))
        .collect())
}

/// Saca a alguien de la voz si está en una sala de ese servidor, con un motivo.
pub(super) async fn kick_from_voice(app: &App, user: Id, guild_id: Id, reason: &str) {
    if let Some((channel, scope, ws)) = app.voice.leave_guild(user, guild_id) {
        let _ = ws.try_send(encode(&ServerMsg::VoiceEnded { reason: reason.into() }));
        broadcast_voice(app, channel, scope).await;
    }
}

/// Aplica en vivo el silencio/sordera de servidor (y "sin permiso para hablar").
pub(super) async fn refresh_voice_flags(app: &App, guild_id: Id, user: Id) {
    let Some((channel, Scope::Guild(g))) = app.voice.where_is(user) else { return };
    if g != guild_id {
        return;
    }
    let Ok(gd) = guild::get(&app.db, guild_id).await else { return };
    let info = gd.members.get(&user).cloned().unwrap_or_default();
    let cant_speak = !gd.has(user, Some(channel), perm::SPEAK);
    if !gd.has(user, Some(channel), perm::CONNECT) {
        kick_from_voice(app, user, guild_id, "Ya no puedes estar en ese canal de voz").await;
        return;
    }
    if let Some((c, s)) = app.voice.set_server(user, info.server_mute || cant_speak, info.server_deaf) {
        broadcast_voice(app, c, s).await;
    }
}


/// Saca a alguien de la voz de un servidor y avisa.
pub(super) async fn drop_from_guild_voice(app: &App, user: Id, guild: Id) {
    if let Some((channel, scope, ws)) = app.voice.leave_guild(user, guild) {
        let _ = ws.try_send(encode(&ServerMsg::VoiceEnded { reason: "Ya no estás en ese servidor".into() }));
        broadcast_voice(app, channel, scope).await;
    }
}
