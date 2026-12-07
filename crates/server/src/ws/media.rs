//! Voz y video: entrar, salir, silenciar, llamadas, cámara, pantalla y sonidos.

use super::*;

pub(super) async fn handle(app: &Arc<App>, me: &User, conn: &Conn, msg: ClientMsg) -> Res<Option<ServerMsg>> {
    let db = &app.db;
    match msg {
        ClientMsg::VideoWatch { user_id, on } => {
            app.voice.set_watch(me.id, user_id, on);
            // Que quien transmite mande una imagen completa para que se vea ya
            if on {
                if let Some(ws) = app.voice.peer_ws(me.id, user_id) {
                    let _ = ws.try_send(encode(&ServerMsg::VideoKeyframeRequest));
                }
            }
            Ok(None)
        }
        ClientMsg::SoundPlay { sound_id } => {
            // Sonidos de cualquier servidor donde estés, en cualquier llamada
            let (gid, file) = crate::groups::sound_info(db, sound_id).await?;
            let Some((channel, _)) = app.voice.where_is(me.id) else {
                return Err(ApiErr::bad("Entra a una llamada o a un canal de voz para usar la mesa de sonidos"));
            };
            if !guild::get(db, gid).await?.members.contains_key(&me.id) {
                return Err(ApiErr::bad("Ese sonido es de un servidor donde ya no estás"));
            }
            db::channel_access(db, me.id, channel).await?.require(perm::SPEAK, "No tienes permiso para hablar en este canal")?;
            if !app.hub.sound_allowed(me.id) {
                return Err(ApiErr::new("slow_down", "Espera un momento antes de otro sonido"));
            }
            let ids: Vec<Id> = app.voice.members(channel).iter().map(|m| m.user.id).collect();
            app.hub.send_to(&ids, &ServerMsg::SoundPlayed { channel_id: channel, user_id: me.id, sound_id, file });
            Ok(None)
        }
        ClientMsg::VoiceJoin { channel_id } => {
            let access = db::channel_access(db, me.id, channel_id).await?;
            let scope = match (access.kind, access.guild) {
                (ChannelKind::Voice, Some(g)) => Scope::Guild(g),
                (ChannelKind::Dm, _) => Scope::Dm(access.audience[0], access.audience[1]),
                (ChannelKind::Group, _) => Scope::Group(channel_id),
                _ => return Err(ApiErr::bad("Ese canal no es de voz")),
            };
            // En servidores: permiso para entrar, límite de gente y silencio de servidor
            let mut server = (false, false);
            if let Scope::Guild(gid) = scope {
                let moved = app.voice.take_move(me.id, channel_id);
                if !moved {
                    access.require(perm::CONNECT, "No tienes permiso para entrar a ese canal de voz")?;
                    let g = guild::get(db, gid).await?;
                    let limit = g.channel(channel_id).map(|c| c.user_limit).unwrap_or(0);
                    let already = app.voice.where_is(me.id).is_some_and(|w| w.0 == channel_id);
                    if limit > 0 && !already && app.voice.count(channel_id) >= limit as usize && access.perms & perm::MOVE_MEMBERS == 0 {
                        return Err(ApiErr::new("full", "Ese canal de voz está lleno"));
                    }
                }
                let g = guild::get(db, gid).await?;
                let info = g.members.get(&me.id).cloned().unwrap_or_default();
                server = (info.server_mute || access.perms & perm::SPEAK == 0, info.server_deaf);
            }
            let joined = app.voice.join(me, conn.id, channel_id, scope, conn.tx.clone(), server);
            if let Some(old) = joined.replaced {
                if !old.same_conn {
                    let _ = old.ws.try_send(encode(&ServerMsg::VoiceEnded {
                        reason: "Entraste a la voz desde otro dispositivo".into(),
                    }));
                }
                if old.channel != channel_id {
                    broadcast_voice(app, old.channel, old.scope).await;
                }
            }
            broadcast_voice(app, channel_id, scope).await;
            // Llamada en privado o en grupo: a quien no está, le suena el teléfono
            if matches!(scope, Scope::Dm(..) | Scope::Group(_)) {
                let inside: Vec<Id> = app.voice.members(channel_id).iter().map(|m| m.user.id).collect();
                let ring: Vec<Id> = access.audience.iter().copied().filter(|u| !inside.contains(u)).collect();
                app.hub.send_to(&ring, &ServerMsg::CallRing { channel_id, from: me.clone() });
            }
            tracing::info!("{} entró a la voz ({channel_id})", me.username);
            Ok(Some(ServerMsg::VoiceReady {
                channel_id,
                session: joined.session,
                key: key_hex(&joined.key),
                udp_port: app.voice.udp_port,
            }))
        }
        ClientMsg::VoiceLeave => {
            if let Some((channel, scope)) = app.voice.leave(me.id) {
                broadcast_voice(app, channel, scope).await;
            }
            Ok(None)
        }
        ClientMsg::VoiceSet { muted, deafened } => {
            if let Some((channel, scope)) = app.voice.set_state(me.id, muted, deafened) {
                broadcast_voice(app, channel, scope).await;
            }
            Ok(None)
        }
        ClientMsg::VoiceTransport { udp } => {
            app.voice.set_transport(me.id, udp);
            Ok(None)
        }
        ClientMsg::CallDecline { channel_id } => {
            let access = db::channel_access(db, me.id, channel_id).await?;
            let others: Vec<_> = access.audience.into_iter().filter(|&id| id != me.id).collect();
            app.hub.send_to(&others, &ServerMsg::CallDeclined { channel_id, by: me.clone() });
            Ok(None)
        }
        ClientMsg::VideoSet { camera, screen } => {
            if camera || screen {
                if let Some((channel, Scope::Guild(_))) = app.voice.where_is(me.id) {
                    db::channel_access(db, me.id, channel).await?.require(perm::STREAM, "No tienes permiso para video en este canal")?;
                }
            }
            if let Some((channel, scope)) = app.voice.set_video(me.id, camera, screen) {
                broadcast_voice(app, channel, scope).await;
            }
            Ok(None)
        }
        ClientMsg::VideoKeyframe { user_id } => {
            if let Some(ws) = app.voice.peer_ws(me.id, user_id) {
                let _ = ws.try_send(encode(&ServerMsg::VideoKeyframeRequest));
            }
            Ok(None)
        }
        _ => unreachable!("comando de otra área"),
    }
}
