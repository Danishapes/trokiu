//! Moderación: expulsar, vetar, aislar, silenciar, mover de voz, roles y apodos.

use super::*;

pub(super) async fn handle(app: &Arc<App>, me: &User, _conn: &Conn, msg: ClientMsg) -> Res<Option<ServerMsg>> {
    let db = &app.db;
    match msg {
        ClientMsg::Kick { guild_id, user_id } => {
            let name = db::guild_name(db, guild_id).await?;
            if db::remove_member(db, me.id, guild_id, user_id).await? {
                drop_from_guild_voice(app, user_id, guild_id).await;
                app.hub.send_to(&[user_id], &ServerMsg::GuildRemoved { guild_id, reason: format!("Te sacaron de {name}") });
                app.hub.send_to(&db::member_ids(db, guild_id).await?, &ServerMsg::MemberLeft { guild_id, user_id });
            }
            Ok(None)
        }
        ClientMsg::Ban { guild_id, user_id, reason } => {
            let name = db::guild_name(db, guild_id).await?;
            if admin::ban(db, me.id, guild_id, user_id, &reason).await? {
                drop_from_guild_voice(app, user_id, guild_id).await;
                app.hub.send_to(&[user_id], &ServerMsg::GuildRemoved { guild_id, reason: format!("Te banearon de {name}") });
                app.hub.send_to(&db::member_ids(db, guild_id).await?, &ServerMsg::MemberLeft { guild_id, user_id });
            }
            Ok(Some(ServerMsg::Bans { guild_id, bans: admin::bans(db, me.id, guild_id).await? }))
        }
        ClientMsg::Unban { guild_id, user_id } => {
            admin::unban(db, me.id, guild_id, user_id).await?;
            Ok(Some(ServerMsg::Bans { guild_id, bans: admin::bans(db, me.id, guild_id).await? }))
        }
        ClientMsg::Bans { guild_id } => Ok(Some(ServerMsg::Bans { guild_id, bans: admin::bans(db, me.id, guild_id).await? })),
        ClientMsg::Timeout { guild_id, user_id, minutes } => {
            admin::timeout(db, me.id, guild_id, user_id, minutes).await?;
            if minutes > 0 {
                kick_from_voice(app, user_id, guild_id, "Te aislaron en ese servidor por un rato").await;
            }
            push_member(app, guild_id, user_id).await?;
            Ok(None)
        }
        ClientMsg::ServerMute { guild_id, user_id, on } => {
            admin::server_voice(db, me.id, guild_id, user_id, false, on).await?;
            refresh_voice_flags(app, guild_id, user_id).await;
            push_member(app, guild_id, user_id).await?;
            Ok(None)
        }
        ClientMsg::ServerDeafen { guild_id, user_id, on } => {
            admin::server_voice(db, me.id, guild_id, user_id, true, on).await?;
            refresh_voice_flags(app, guild_id, user_id).await;
            push_member(app, guild_id, user_id).await?;
            Ok(None)
        }
        ClientMsg::VoiceMove { user_id, channel_id } => {
            let (guild_id, kind) = db::guild_channel(db, channel_id).await?;
            if kind != ChannelKind::Voice {
                return Err(ApiErr::bad("Ese canal no es de voz"));
            }
            let g = guild::get(db, guild_id).await?;
            g.require(me.id, Some(channel_id), perm::MOVE_MEMBERS, "No tienes permiso para mover a otros")?;
            match app.voice.where_is(user_id) {
                Some((from, Scope::Guild(gid))) if gid == guild_id => {
                    g.require(me.id, Some(from), perm::MOVE_MEMBERS, "No tienes permiso para mover a otros")?;
                }
                _ => return Err(ApiErr::bad("Esa persona no está en la voz de este servidor")),
            }
            if user_id != me.id && !g.outranks(me.id, user_id) && g.top(me.id) < g.top(user_id) {
                return Err(ApiErr::forbidden("No puedes mover a alguien con un rol más alto"));
            }
            if let Some(ws) = app.voice.allow_move(user_id, channel_id) {
                let _ = ws.try_send(encode(&ServerMsg::VoiceMoved { channel_id }));
            }
            Ok(None)
        }
        ClientMsg::VoiceKick { user_id } => {
            let Some((channel, Scope::Guild(guild_id))) = app.voice.where_is(user_id) else {
                return Err(ApiErr::bad("Esa persona no está en la voz de un servidor"));
            };
            let g = guild::get(db, guild_id).await?;
            g.require(me.id, Some(channel), perm::MOVE_MEMBERS, "No tienes permiso para desconectar a otros")?;
            if user_id != me.id {
                g.require_outranks(me.id, user_id)?;
            }
            kick_from_voice(app, user_id, guild_id, "Un moderador te desconectó de la voz").await;
            Ok(None)
        }
        ClientMsg::RoleCreate { guild_id, name } => {
            admin::role_create(db, me.id, guild_id, &name).await?;
            push_guild(app, guild_id).await;
            Ok(None)
        }
        ClientMsg::RoleUpdate { guild_id, role } => {
            admin::role_update(db, me.id, guild_id, &role).await?;
            push_guild(app, guild_id).await;
            Ok(None)
        }
        ClientMsg::RoleDelete { guild_id, role_id } => {
            admin::role_delete(db, me.id, guild_id, role_id).await?;
            push_guild(app, guild_id).await;
            // Quitarle el rol a la gente cambia cómo se ven
            let members = members_of(app, me.id, guild_id).await?;
            Ok(Some(ServerMsg::Members { guild_id, members }))
        }
        ClientMsg::RoleMove { guild_id, role_id, up } => {
            admin::role_move(db, me.id, guild_id, role_id, up).await?;
            push_guild(app, guild_id).await;
            Ok(None)
        }
        ClientMsg::EveryonePerms { guild_id, perms } => {
            admin::everyone_perms(db, me.id, guild_id, perms).await?;
            push_guild(app, guild_id).await;
            Ok(None)
        }
        ClientMsg::MemberRole { guild_id, user_id, role_id, on } => {
            admin::member_role(db, me.id, guild_id, user_id, role_id, on).await?;
            push_member(app, guild_id, user_id).await?;
            refresh_voice_flags(app, guild_id, user_id).await;
            Ok(None)
        }
        ClientMsg::SetNick { guild_id, user_id, nick } => {
            admin::set_nick(db, me.id, guild_id, user_id, &nick).await?;
            push_member(app, guild_id, user_id).await?;
            Ok(None)
        }
        _ => unreachable!("comando de otra área"),
    }
}
