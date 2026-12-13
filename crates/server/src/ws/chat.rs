//! Mensajes: historial, enviar, editar, reacciones, fijados, búsqueda, hilos y leídos.

use super::*;

pub(super) async fn handle(app: &Arc<App>, me: &User, conn: &Conn, msg: ClientMsg) -> Res<Option<ServerMsg>> {
    let db = &app.db;
    match msg {
        ClientMsg::ThreadCreate { message_id, name } => {
            let (thread, channel_id, access) = db::thread_create(db, me.id, message_id, &name).await?;
            if let Ok(o) = db::load_message(db, message_id).await {
                app.hub.send_to(&access.audience, &ServerMsg::MessageUpdated(o));
            }
            Ok(Some(ServerMsg::ThreadOpened { channel_id, thread }))
        }
        ClientMsg::Forward { message_id, channel_id } => {
            let (m, access) = db::forward(db, me, message_id, channel_id).await?;
            app.hub.send_to(&access.audience, &ServerMsg::Message(m));
            Ok(None)
        }
        ClientMsg::Inbox => Ok(Some(ServerMsg::Inbox { messages: db::inbox(db, me).await? })),
        ClientMsg::MarkRead { channel_id } => {
            db::channel_access(db, me.id, channel_id).await?;
            db::mark_read(db, me.id, channel_id).await?;
            app.hub.send_user_except(me.id, conn.id, &ServerMsg::ReadAck { channel_id });
            Ok(None)
        }
        ClientMsg::MarkUnread { channel_id, message_id } => {
            db::channel_access(db, me.id, channel_id).await?;
            db::mark_unread(db, me.id, channel_id, message_id).await?;
            Ok(None)
        }
        ClientMsg::History { channel_id, before } => {
            let messages = db::history(db, me.id, channel_id, before).await?;
            Ok(Some(ServerMsg::History { channel_id, before, messages }))
        }
        ClientMsg::Send { channel_id, content, reply_to, attachment, attachments } => {
            let files: Vec<String> = if attachments.is_empty() { attachment.into_iter().collect() } else { attachments };
            // En privados (no grupos) se respeta la privacidad de la otra persona
            let pre = db::channel_access(db, me.id, channel_id).await?;
            if pre.kind == ChannelKind::Dm {
                if let Some(other) = pre.audience.iter().find(|u| **u != me.id) {
                    db::may_dm(db, me.id, *other).await?;
                }
            }
            let (m, access) = db::send_message(db, me, channel_id, &content, reply_to, &files).await?;
            // En un hilo: el mensaje de origen cambia su contador
            if access.kind == ChannelKind::Thread {
                if let Some(origin) = db::thread_origin(db, channel_id).await? {
                    if let Ok(o) = db::load_message(db, origin).await {
                        app.hub.send_to(&access.audience, &ServerMsg::MessageUpdated(o));
                    }
                }
            }
            // Vista previa del primer enlace (llega después, como mensaje actualizado)
            db::mark_read_at(db, me.id, m.channel_id, m.id).await?;
            if let Some(url) = trokiu_proto::first_url(&m.content) {
                unfurl::spawn(app.clone(), m.id, me.id, url.to_owned(), access.audience.clone());
            }
            app.hub.send_to(&access.audience, &ServerMsg::Message(m));
            Ok(None)
        }
        ClientMsg::EditMessage { message_id, content } => {
            let (m, access) = db::edit_message(db, me.id, message_id, &content).await?;
            app.hub.send_to(&access.audience, &ServerMsg::MessageUpdated(m));
            Ok(None)
        }
        ClientMsg::DeleteMessage { message_id } => {
            let (channel_id, access) = db::delete_message(db, me.id, message_id).await?;
            app.hub.send_to(&access.audience, &ServerMsg::MessageDeleted { channel_id, message_id });
            Ok(None)
        }
        ClientMsg::React { message_id, emoji, on } => {
            let (m, access) = db::react(db, me.id, message_id, &emoji, on).await?;
            app.hub.send_to(&access.audience, &ServerMsg::MessageUpdated(m));
            Ok(None)
        }
        ClientMsg::Typing { channel_id } => {
            let access = db::channel_access(db, me.id, channel_id).await?;
            if access.perms & perm::SEND == 0 {
                return Ok(None);
            }
            let others: Vec<_> = access.audience.into_iter().filter(|&id| id != me.id).collect();
            app.hub.send_to(&others, &ServerMsg::Typing { channel_id, user: User::new(me.id, me.username.clone()) });
            Ok(None)
        }

        ClientMsg::Pin { message_id, on } => {
            let (m, access) = db::pin(db, me.id, message_id, on).await?;
            app.hub.send_to(&access.audience, &ServerMsg::MessageUpdated(m));
            Ok(None)
        }
        ClientMsg::Pins { channel_id } => {
            Ok(Some(ServerMsg::Pins { channel_id, messages: db::pins(db, me.id, channel_id).await? }))
        }
        ClientMsg::Search { guild_id, channel_id, query, offset, order, tz } => {
            let found = db::search(db, me.id, guild_id, channel_id, &query, offset, order, tz).await?;
            Ok(Some(ServerMsg::SearchResults { query, messages: found.messages, total: found.total, offset }))
        }
        _ => unreachable!("comando de otra área"),
    }
}
