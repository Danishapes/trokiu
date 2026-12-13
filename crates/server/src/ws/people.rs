//! Personas y cuenta: amigos, privados, grupos, perfil, estado, bloqueos, contraseña y 2FA.

use super::*;

pub(super) async fn handle(app: &Arc<App>, me: &User, conn: &Conn, msg: ClientMsg) -> Res<Option<ServerMsg>> {
    let db = &app.db;
    match msg {
        ClientMsg::ChangePassword { old, new } => {
            crate::account::change_password(db, me.id, &old, &new, &conn.token).await?;
            app.hub.kick_others(me.id, conn.id);
            Ok(Some(ServerMsg::Info { message: "Contraseña cambiada. Se cerró la sesión en tus otros dispositivos.".into() }))
        }
        ClientMsg::ChangeUsername { username, password } => {
            let user = crate::account::change_username(db, me.id, &username, &password).await?;
            let mut ids = db::related_ids(db, me.id).await?;
            ids.push(me.id);
            app.hub.send_to(&ids, &ServerMsg::UserUpdated(user.clone()));
            Ok(Some(ServerMsg::Info { message: format!("Ahora eres @{}", user.username) }))
        }
        ClientMsg::LogoutOthers => {
            crate::account::logout_others(db, me.id, &conn.token).await?;
            app.hub.kick_others(me.id, conn.id);
            Ok(Some(ServerMsg::Info { message: "Listo: se cerró la sesión en tus otros dispositivos.".into() }))
        }
        ClientMsg::TotpSetup => {
            let (secret, uri) = crate::account::totp_setup(db, me).await?;
            Ok(Some(ServerMsg::TotpSecret { secret, uri }))
        }
        ClientMsg::TotpEnable { code } => {
            crate::account::totp_enable(db, me.id, &code).await?;
            let blocked = crate::account::blocked_list(db, me.id).await?;
            app.hub.send_to(&[me.id], &ServerMsg::Account { totp: true, blocked });
            Ok(Some(ServerMsg::Info { message: "Verificación en 2 pasos activada".into() }))
        }
        ClientMsg::TotpDisable { code } => {
            crate::account::totp_disable(db, me.id, &code).await?;
            let blocked = crate::account::blocked_list(db, me.id).await?;
            app.hub.send_to(&[me.id], &ServerMsg::Account { totp: false, blocked });
            Ok(Some(ServerMsg::Info { message: "Verificación en 2 pasos desactivada".into() }))
        }
        ClientMsg::Block { user_id, on } => {
            crate::account::block(db, me.id, user_id, on).await?;
            if on {
                // Ya no son amigos (ni hay solicitudes pendientes)
                app.hub.send_to(&[user_id], &ServerMsg::FriendRemoved { user_id: me.id });
                app.hub.send_to(&[me.id], &ServerMsg::FriendRemoved { user_id });
            }
            let totp = crate::account::totp_on(db, me.id).await?;
            let blocked = crate::account::blocked_list(db, me.id).await?;
            app.hub.send_to(&[me.id], &ServerMsg::Account { totp, blocked });
            Ok(None)
        }
        ClientMsg::SetActivity { text } => {
            let text = text
                .map(|t| t.trim().chars().filter(|c| !c.is_control()).take(80).collect::<String>())
                .filter(|t| !t.is_empty());
            if app.hub.activity(me.id) != text {
                app.hub.set_activity(me.id, text.clone());
                let mut ids = db::related_ids(db, me.id).await?;
                ids.push(me.id);
                let shown = if app.hub.visible(me.id) == Status::Offline { None } else { text };
                app.hub.send_to(&ids, &ServerMsg::Activity { user_id: me.id, text: shown });
            }
            Ok(None)
        }
        ClientMsg::GroupCreate { user_ids, name } => {
            let (channel, members) = crate::groups::create(db, me.id, &user_ids, &name).await?;
            for u in members {
                if let Ok(dm) = crate::groups::group_dm(db, channel, u).await {
                    app.hub.send_to(&[u], &ServerMsg::DmOpened(dm));
                }
            }
            Ok(None)
        }
        ClientMsg::GroupAdd { channel_id, user_id } => {
            // El historial del grupo no le llega como "sin leer"
            let added = crate::groups::add(db, me.id, channel_id, user_id).await?;
            db::mark_read(db, user_id, channel_id).await?;
            for u in added {
                if let Ok(dm) = crate::groups::group_dm(db, channel_id, u).await {
                    app.hub.send_to(&[u], &ServerMsg::DmOpened(dm));
                }
            }
            Ok(None)
        }
        ClientMsg::GroupRename { channel_id, name } => {
            for u in crate::groups::rename(db, me.id, channel_id, &name).await? {
                if let Ok(dm) = crate::groups::group_dm(db, channel_id, u).await {
                    app.hub.send_to(&[u], &ServerMsg::DmOpened(dm));
                }
            }
            Ok(None)
        }
        ClientMsg::GroupKick { channel_id, user_id } => {
            let rest = crate::groups::kick(db, me.id, channel_id, user_id).await?;
            // Si estaba en la llamada del grupo, sale
            if let Some((c, Scope::Group(_))) = app.voice.where_is(user_id) {
                if c == channel_id {
                    if let Some((ch, scope)) = app.voice.leave(user_id) {
                        broadcast_voice(app, ch, scope).await;
                    }
                }
            }
            app.hub.send_to(&[user_id], &ServerMsg::DmRemoved { channel_id });
            for u in rest {
                if let Ok(dm) = crate::groups::group_dm(db, channel_id, u).await {
                    app.hub.send_to(&[u], &ServerMsg::DmOpened(dm));
                }
            }
            Ok(None)
        }
        ClientMsg::GroupOwner { channel_id, user_id } => {
            for u in crate::groups::set_owner(db, me.id, channel_id, user_id).await? {
                if let Ok(dm) = crate::groups::group_dm(db, channel_id, u).await {
                    app.hub.send_to(&[u], &ServerMsg::DmOpened(dm));
                }
            }
            Ok(None)
        }
        ClientMsg::GroupIcon { channel_id, icon } => {
            for u in crate::groups::set_icon(db, me.id, channel_id, icon.as_deref()).await? {
                if let Ok(dm) = crate::groups::group_dm(db, channel_id, u).await {
                    app.hub.send_to(&[u], &ServerMsg::DmOpened(dm));
                }
            }
            Ok(None)
        }
        ClientMsg::GroupLeave { channel_id } => {
            // Si estabas en la llamada del grupo, sales
            if let Some((c, Scope::Group(_))) = app.voice.where_is(me.id) {
                if c == channel_id {
                    if let Some((ch, scope)) = app.voice.leave(me.id) {
                        broadcast_voice(app, ch, scope).await;
                    }
                }
            }
            let rest = crate::groups::leave(db, me.id, channel_id).await?;
            for u in rest {
                if let Ok(dm) = crate::groups::group_dm(db, channel_id, u).await {
                    app.hub.send_to(&[u], &ServerMsg::DmOpened(dm));
                }
            }
            Ok(Some(ServerMsg::DmRemoved { channel_id }))
        }
        ClientMsg::FriendRequest { username } => {
            let (target, state) = db::friend_request(db, me.id, &username).await?;
            let me_now = db::user_by_id(db, me.id).await?;
            let (mine, theirs) = match state {
                FriendState::Friend => (FriendState::Friend, FriendState::Friend),
                _ => (FriendState::Outgoing, FriendState::Incoming),
            };
            let tstatus = if mine == FriendState::Friend { app.hub.visible(target.id) } else { Status::Offline };
            let mstatus = if mine == FriendState::Friend { app.hub.visible(me.id) } else { Status::Offline };
            app.hub.send_to(&[target.id], &ServerMsg::FriendUpdate(Friend { user: me_now, state: theirs, status: mstatus, activity: None }));
            app.hub.send_to(&[me.id], &ServerMsg::FriendUpdate(Friend { activity: app.hub.activity(target.id), user: target, state: mine, status: tstatus }));
            Ok(None)
        }
        ClientMsg::FriendAccept { user_id } => {
            let other = db::friend_accept(db, me.id, user_id).await?;
            let me_now = db::user_by_id(db, me.id).await?;
            app.hub.send_to(
                &[user_id],
                &ServerMsg::FriendUpdate(Friend { user: me_now, state: FriendState::Friend, status: app.hub.visible(me.id), activity: app.hub.activity(me.id) }),
            );
            app.hub.send_to(
                &[me.id],
                &ServerMsg::FriendUpdate(Friend { status: app.hub.visible(other.id), activity: app.hub.activity(other.id), user: other, state: FriendState::Friend }),
            );
            Ok(None)
        }
        ClientMsg::FriendRemove { user_id } => {
            if db::friend_remove(db, me.id, user_id).await? {
                app.hub.send_to(&[user_id], &ServerMsg::FriendRemoved { user_id: me.id });
                app.hub.send_to(&[me.id], &ServerMsg::FriendRemoved { user_id });
            }
            Ok(None)
        }
        ClientMsg::OpenDm { user_id } => Ok(Some(ServerMsg::DmOpened(db::open_dm(db, me.id, user_id).await?))),

        ClientMsg::SetProfile { status_text, avatar } => {
            let user = db::set_profile(db, me.id, &status_text, avatar.as_deref()).await?;
            let mut ids = db::related_ids(db, me.id).await?;
            ids.push(me.id);
            app.hub.send_to(&ids, &ServerMsg::UserUpdated(user));
            Ok(None)
        }
        ClientMsg::SetPresence { status } => {
            let status = db::set_presence(db, me.id, status).await?;
            app.hub.set_pref(me.id, status);
            announce_presence(app, me.id, true).await;
            Ok(None)
        }

        ClientMsg::Profile { user_id } => {
            let user = db::user_by_id(db, user_id).await?;
            Ok(Some(ServerMsg::Profile {
                created_at: db::user_created(db, user_id).await?,
                mutual_guilds: db::mutual_guilds(db, me.id, user_id).await?,
                friend: if user_id == me.id { None } else { db::friend_state(db, me.id, user_id).await? },
                extra: db::profile_extra(db, user_id).await?,
                user,
            }))
        }
        _ => unreachable!("comando de otra área"),
    }
}
