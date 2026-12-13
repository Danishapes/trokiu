//! Comandos de servidores: crear, unirse, canales, categorías, emojis y sonidos.

use super::*;

pub(super) async fn handle(app: &Arc<App>, me: &User, conn: &Conn, msg: ClientMsg) -> Res<Option<ServerMsg>> {
    let db = &app.db;
    match msg {
        ClientMsg::CreateGuild { name, template } => {
            let g = db::create_guild(db, me.id, &name, &template).await?;
            Ok(Some(ServerMsg::GuildAdded(g)))
        }
        ClientMsg::JoinGuild { invite } => {
            let (g, is_new) = db::join_guild(db, me.id, &invite).await?;
            if is_new {
            db::mark_guild_read(db, me.id, g.id).await?;
                let others: Vec<_> = db::member_ids(db, g.id).await?.into_iter().filter(|&id| id != me.id).collect();
                app.hub.send_to(&others, &ServerMsg::MemberJoined { guild_id: g.id, user: me.clone() });
            }
            for channel_id in app.voice.active_channels(me.id, &[g.id], &[]) {
                if !g.channels.iter().any(|c| c.id == channel_id) {
                    continue;
                }
                let members = app.voice.members(channel_id);
                let _ = conn.tx.try_send(encode(&ServerMsg::VoiceMembers { channel_id, members }));
            }
            Ok(Some(ServerMsg::GuildAdded(g)))
        }
        ClientMsg::CreateChannel { guild_id, name, kind, parent_id } => {
            db::create_channel(db, me.id, guild_id, &name, kind, parent_id).await?;
            push_guild(app, guild_id).await;
            Ok(None)
        }
        ClientMsg::GuildRename { guild_id, name } => {
            db::rename_guild(db, me.id, guild_id, &name).await?;
            push_guild(app, guild_id).await;
            Ok(None)
        }
        ClientMsg::NewInvite { guild_id } => {
            db::new_guild_invite(db, me.id, guild_id).await?;
            push_guild(app, guild_id).await;
            Ok(None)
        }
        ClientMsg::ChannelDelete { channel_id } => {
            let guild_id = db::delete_channel(db, me.id, channel_id).await?;
            for ws in app.voice.clear_channel(channel_id) {
                let _ = ws.try_send(encode(&ServerMsg::VoiceEnded { reason: "Se borró ese canal de voz".into() }));
            }
            push_guild(app, guild_id).await;
            Ok(None)
        }
        ClientMsg::CategoryCreate { guild_id, name } => {
            admin::category_create(db, me.id, guild_id, &name).await?;
            push_guild(app, guild_id).await;
            Ok(None)
        }
        ClientMsg::CategoryRename { category_id, name } => {
            let g = admin::category_rename(db, me.id, category_id, &name).await?;
            push_guild(app, g).await;
            Ok(None)
        }
        ClientMsg::CategoryDelete { category_id } => {
            let g = admin::category_delete(db, me.id, category_id).await?;
            push_guild(app, g).await;
            Ok(None)
        }
        ClientMsg::CategoryMove { category_id, up } => {
            let g = admin::category_move(db, me.id, category_id, up).await?;
            push_guild(app, g).await;
            Ok(None)
        }
        ClientMsg::ChannelEdit { channel_id, name, topic, user_limit, parent_id, overwrites, slowmode } => {
            let e = admin::ChannelEdit { name: &name, topic: &topic, user_limit, parent_id, overwrites: &overwrites, slowmode };
            let guild_id = admin::channel_edit(db, me.id, channel_id, e).await?;
            push_guild(app, guild_id).await;
            // Si ahora es privado, quien ya no lo ve sale de la voz
            let g = guild::get(db, guild_id).await?;
            for m in app.voice.members(channel_id) {
                if !g.has(m.user.id, Some(channel_id), perm::CONNECT) {
                    kick_from_voice(app, m.user.id, guild_id, "Ya no puedes estar en ese canal de voz").await;
                }
            }
            Ok(None)
        }
        ClientMsg::ChannelMove { channel_id, up } => {
            let g = admin::channel_move(db, me.id, channel_id, up).await?;
            push_guild(app, g).await;
            Ok(None)
        }
        ClientMsg::EmojiCreate { guild_id, name, file } => {
            db::emoji_create(db, me.id, guild_id, &name, &file).await?;
            push_guild(app, guild_id).await;
            Ok(None)
        }
        ClientMsg::EmojiDelete { emoji_id } => {
            let g = db::emoji_delete(db, me.id, emoji_id).await?;
            push_guild(app, g).await;
            Ok(None)
        }
        ClientMsg::SoundCreate { guild_id, name, file } => {
            crate::groups::sound_create(db, me.id, guild_id, &name, &file).await?;
            push_guild(app, guild_id).await;
            Ok(None)
        }
        ClientMsg::SoundDelete { sound_id } => {
            let g = crate::groups::sound_delete(db, me.id, sound_id).await?;
            push_guild(app, g).await;
            Ok(None)
        }
        ClientMsg::LeaveGuild { guild_id } => {
            let name = db::guild_name(db, guild_id).await?;
            if db::remove_member(db, me.id, guild_id, me.id).await? {
                drop_from_guild_voice(app, me.id, guild_id).await;
                app.hub.send_to(&[me.id], &ServerMsg::GuildRemoved { guild_id, reason: format!("Saliste de {name}") });
                app.hub.send_to(&db::member_ids(db, guild_id).await?, &ServerMsg::MemberLeft { guild_id, user_id: me.id });
            }
            Ok(None)
        }
        ClientMsg::GuildDelete { guild_id } => {
            let name = db::guild_name(db, guild_id).await?;
            let ids = db::delete_guild(db, me.id, guild_id).await?;
            for &u in &ids {
                drop_from_guild_voice(app, u, guild_id).await;
            }
            app.hub.send_to(&ids, &ServerMsg::GuildRemoved { guild_id, reason: format!("Se borró el servidor {name}") });
            Ok(None)
        }
        ClientMsg::Members { guild_id } => {
            let members = members_of(app, me.id, guild_id).await?;
            Ok(Some(ServerMsg::Members { guild_id, members }))
        }

        ClientMsg::GuildIcon { guild_id, icon } => {
            db::set_guild_icon(db, me.id, guild_id, icon.as_deref()).await?;
            push_guild(app, guild_id).await;
            Ok(None)
        }
        ClientMsg::GuildBanner { guild_id, banner } => {
            db::set_guild_banner(db, me.id, guild_id, banner.as_deref()).await?;
            push_guild(app, guild_id).await;
            Ok(None)
        }
        ClientMsg::GuildTransfer { guild_id, user_id } => {
            let name = db::transfer_guild(db, me.id, guild_id, user_id).await?;
            push_guild(app, guild_id).await;
            app.hub.send_to(&[user_id], &ServerMsg::Info { message: format!("{} te cedió el servidor {name}", me.username) });
            Ok(None)
        }
        ClientMsg::GuildDescription { guild_id, description } => {
            db::set_guild_description(db, me.id, guild_id, &description).await?;
            push_guild(app, guild_id).await;
            Ok(None)
        }
        ClientMsg::ChannelRename { channel_id, name } => {
            let g = db::rename_channel(db, me.id, channel_id, &name).await?;
            push_guild(app, g).await;
            Ok(None)
        }
        _ => unreachable!("comando de otra área"),
    }
}
