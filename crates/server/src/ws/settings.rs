//! Ajustes de la cuenta: privacidad, perfil completo, foto por servidor,
//! emojis de otros servidores y dispositivos con sesión.

use super::*;

pub(super) async fn handle(app: &Arc<App>, me: &User, conn: &Conn, msg: ClientMsg) -> Res<Option<ServerMsg>> {
    let db = &app.db;
    match msg {
        ClientMsg::SetPrivacy(p) => {
            let p = db::set_privacy(db, me.id, p).await?;
            app.hub.send_to(&[me.id], &ServerMsg::MyPrivacy(p));
            Ok(None)
        }
        ClientMsg::SetProfileExtra(p) => {
            let p = db::set_profile_extra(db, me.id, p).await?;
            app.hub.send_to(&[me.id], &ServerMsg::MyProfile(p));
            Ok(None)
        }
        ClientMsg::SetGuildAvatar { guild_id, avatar } => {
            db::set_guild_avatar(db, guild_id, me.id, avatar.as_deref()).await?;
            push_member(app, guild_id, me.id).await?;
            Ok(None)
        }
        ClientMsg::SaveSynced { data } => {
            db::set_synced(db, me.id, &data).await?;
            app.hub.send_user_except(me.id, conn.id, &ServerMsg::Synced { data });
            Ok(None)
        }
        ClientMsg::EmojiLookup { ids } => Ok(Some(ServerMsg::EmojiInfo { emojis: db::emojis_by_ids(db, &ids).await? })),
        ClientMsg::Sessions => Ok(Some(ServerMsg::Sessions { list: db::sessions(db, me.id, &conn.token).await? })),
        ClientMsg::SessionRevoke { id } => {
            let id = db::revoke_session(db, me.id, &id, &conn.token).await?;
            app.hub.kick_session(me.id, &id);
            Ok(Some(ServerMsg::Sessions { list: db::sessions(db, me.id, &conn.token).await? }))
        }
        _ => unreachable!("comando de otra área"),
    }
}
