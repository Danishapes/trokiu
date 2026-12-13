//! Una conexión WebSocket por cliente: primero inicia sesión, luego todo lo demás.
//! Los mensajes binarios son paquetes de voz/video (respaldo cuando no hay UDP).

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    extract::{
        State,
        ws::{Message as WsMsg, WebSocket, WebSocketUpgrade},
    },
    response::Response,
};
use futures_util::{SinkExt, StreamExt};
use tokio::{sync::mpsc, time::timeout};
use trokiu_proto::{
    ChannelKind, ClientMsg, Friend, FriendState, Id, Member, ServerMsg, Status, User, perm, voice::key_hex,
};

use crate::{
    App, admin,
    db::{self, ApiErr, Res},
    guild::{self, MemberInfo},
    hub::{Tx, encode},
    unfurl,
    voice::Scope,
};

mod chat;
mod media;
mod moderation;
mod people;
mod push;
mod servers;
mod settings;

use push::*;

const AUTH_TIMEOUT: Duration = Duration::from_secs(30);
/// La app manda un ping cada 25 s; si pasan 75 s sin nada, la conexión murió.
const IDLE_TIMEOUT: Duration = Duration::from_secs(75);
const MAX_AUTH_TRIES: u32 = 5;

pub async fn upgrade(ws: WebSocketUpgrade, State(app): State<Arc<App>>) -> Response {
    ws.max_message_size(16 * 1024).on_upgrade(move |socket| connection(socket, app))
}

fn error_msg(e: ApiErr) -> ServerMsg {
    ServerMsg::Error { code: e.code.into(), message: e.msg }
}

/// Datos de esta conexión que necesitan algunos comandos.
struct Conn {
    id: u64,
    tx: Tx,
    token: String,
}

async fn connection(socket: WebSocket, app: Arc<App>) {
    let (mut sink, mut stream) = socket.split();

    // 1) Inicio de sesión
    let mut tries = 0;
    let (user, token, device) = loop {
        let text = match timeout(AUTH_TIMEOUT, stream.next()).await {
            Ok(Some(Ok(WsMsg::Text(t)))) => t,
            Ok(Some(Ok(WsMsg::Ping(_) | WsMsg::Pong(_)))) => continue,
            _ => return,
        };
        let result = match serde_json::from_str::<ClientMsg>(text.as_str()) {
            Ok(msg) => authenticate(&app, msg).await,
            Err(_) => Err(ApiErr::new("invalid", "Mensaje no válido")),
        };
        match result {
            Ok(ok) => break ok,
            Err(e) => {
                tries += 1;
                if sink.send(encode(&error_msg(e))).await.is_err() || tries >= MAX_AUTH_TRIES {
                    return;
                }
            }
        }
    };

    let initial = async {
        let pref = db::presence_pref(&app.db, user.id).await?;
        let guilds = db::guilds_for(&app.db, user.id).await?;
        let friends = db::friends_of(&app.db, user.id).await?;
        let dms = db::dms_and_groups(&app.db, user.id).await?;
        let totp = crate::account::totp_on(&app.db, user.id).await?;
        let blocked = crate::account::blocked_list(&app.db, user.id).await?;
        let privacy = db::privacy(&app.db, user.id).await?;
        let profile = db::profile_extra(&app.db, user.id).await?;
        db::touch_session(&app.db, &token, &device).await?;
        Ok::<_, ApiErr>((pref, guilds, friends, dms, totp, blocked, privacy, profile))
    }
    .await;
    let (pref, guilds, friends, dms, totp, blocked, privacy, profile) = match initial {
        Ok(x) => x,
        Err(e) => {
            let _ = sink.send(encode(&error_msg(e))).await;
            return;
        }
    };
    let guild_ids: Vec<Id> = guilds.iter().map(|g| g.id).collect();
    let visible: Vec<Id> = guilds.iter().flat_map(|g| g.channels.iter().map(|c| c.id)).collect();
    let dm_ids: Vec<Id> = dms.iter().map(|d| d.channel_id).collect();
    let read_ids: Vec<Id> = visible.iter().chain(dm_ids.iter()).copied().collect();
    let unread = db::unread_for(&app.db, &user, &read_ids).await.unwrap_or_default();
    let friends: Vec<Friend> = friends
        .into_iter()
        .map(|(u, state)| Friend { status: app.hub.visible(u.id), activity: app.hub.activity(u.id), user: u, state })
        .collect();

    // 2) Registrar la conexión: un escritor dedicado vacía la cola hacia el socket.
    let (tx, mut rx) = mpsc::channel::<WsMsg>(1024);
    let session_token = token.clone();
    let _ = tx.try_send(encode(&ServerMsg::Ready { user: user.clone(), token, guilds, friends, dms, status: pref, totp, blocked, unread }));
    let _ = tx.try_send(encode(&ServerMsg::MyPrivacy(privacy)));
    let _ = tx.try_send(encode(&ServerMsg::MyProfile(profile)));
    // Ajustes de la cuenta (siempre, aunque estén vacíos: la app espera esto para guardar los suyos)
    let data = db::synced(&app.db, user.id).await.unwrap_or_default();
    let _ = tx.try_send(encode(&ServerMsg::Synced { data }));
    // Quién está ahora mismo en salas de voz que te interesan
    for channel_id in app.voice.active_channels(user.id, &guild_ids, &dm_ids) {
        if !visible.contains(&channel_id) && !dm_ids.contains(&channel_id) {
            continue;
        }
        let members = app.voice.members(channel_id);
        let _ = tx.try_send(encode(&ServerMsg::VoiceMembers { channel_id, members }));
    }
    let (conn_id, first) = app.hub.add(user.id, tx.clone(), pref);
    app.hub.set_session(conn_id, db::session_id(&session_token));
    tracing::info!("{} conectado", user.username);
    if first && pref != Status::Invisible {
        announce_presence(&app, user.id, false).await;
    }

    let writer = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if sink.send(msg).await.is_err() {
                break;
            }
        }
        let _ = sink.close().await;
    });

    // 3) Leer lo que manda la app
    let conn = Conn { id: conn_id, tx: tx.clone(), token: session_token };
    let mut bucket = Bucket::new();
    loop {
        let text = match timeout(IDLE_TIMEOUT, stream.next()).await {
            Ok(Some(Ok(WsMsg::Text(t)))) => t,
            Ok(Some(Ok(WsMsg::Binary(b)))) => {
                app.voice.handle_packet(&b, None, Some(user.id));
                continue;
            }
            Ok(Some(Ok(WsMsg::Ping(_) | WsMsg::Pong(_)))) => continue,
            _ => break,
        };
        let reply = match serde_json::from_str::<ClientMsg>(text.as_str()) {
            Ok(ClientMsg::Ping) => Some(ServerMsg::Pong),
            Ok(_) if !bucket.take() => Some(error_msg(ApiErr::new("slow_down", "Vas muy rápido, espera un momento"))),
            Ok(msg) => handle(&app, &user, &conn, msg).await.unwrap_or_else(|e| Some(error_msg(e))),
            Err(_) => Some(error_msg(ApiErr::new("invalid", "Mensaje no válido"))),
        };
        if let Some(r) = reply {
            if tx.try_send(encode(&r)).is_err() {
                break;
            }
        }
    }

    if let Some((channel, scope)) = app.voice.leave_conn(user.id, conn_id) {
        broadcast_voice(&app, channel, scope).await;
    }
    let was_visible = app.hub.visible(user.id) != Status::Offline;
    if app.hub.remove(user.id, conn_id) && was_visible {
        announce_presence(&app, user.id, false).await;
    }
    drop(conn);
    drop(tx);
    let _ = timeout(Duration::from_secs(5), writer).await;
    tracing::info!("{} desconectado", user.username);
}

async fn authenticate(app: &App, msg: ClientMsg) -> Res<(User, String, String)> {
    match msg {
        ClientMsg::Resume { token, device } => Ok((db::resume(&app.db, &token).await?, token, device)),
        ClientMsg::Login { username, password, totp, device } => {
            let user = db::login(&app.db, &username, &password).await?;
            crate::account::check_login(&app.db, user.id, totp.as_deref()).await?;
            let token = db::create_session(&app.db, user.id).await?;
            Ok((user, token, device))
        }
        ClientMsg::Register { username, password, device } => {
            let user = db::register(&app.db, &username, &password).await?;
            tracing::info!("cuenta nueva: {}", user.username);
            let token = db::create_session(&app.db, user.id).await?;
            Ok((user, token, device))
        }
        _ => Err(ApiErr::new("not_auth", "Primero inicia sesión")),
    }
}

/// Lo que devuelve es la respuesta solo para quien preguntó; lo que deben ver
/// todos se reparte por el hub.
/// Cada área tiene su archivo; aquí solo se decide a cuál va cada comando.
async fn handle(app: &Arc<App>, me: &User, conn: &Conn, msg: ClientMsg) -> Res<Option<ServerMsg>> {
    match msg {
        ClientMsg::Ping => Ok(Some(ServerMsg::Pong)),
        ClientMsg::Register { .. } | ClientMsg::Login { .. } | ClientMsg::Resume { .. } => {
            Err(ApiErr::new("already_auth", "Ya iniciaste sesión"))
        }
        m @ (ClientMsg::CreateGuild { .. }
            | ClientMsg::JoinGuild { .. }
            | ClientMsg::CreateChannel { .. }
            | ClientMsg::GuildRename { .. }
            | ClientMsg::NewInvite { .. }
            | ClientMsg::ChannelDelete { .. }
            | ClientMsg::CategoryCreate { .. }
            | ClientMsg::CategoryRename { .. }
            | ClientMsg::CategoryDelete { .. }
            | ClientMsg::CategoryMove { .. }
            | ClientMsg::ChannelEdit { .. }
            | ClientMsg::ChannelMove { .. }
            | ClientMsg::EmojiCreate { .. }
            | ClientMsg::EmojiDelete { .. }
            | ClientMsg::SoundCreate { .. }
            | ClientMsg::SoundDelete { .. }
            | ClientMsg::LeaveGuild { .. }
            | ClientMsg::GuildDelete { .. }
            | ClientMsg::Members { .. }
            | ClientMsg::GuildIcon { .. }
            | ClientMsg::GuildBanner { .. }
            | ClientMsg::GuildDescription { .. }
            | ClientMsg::GuildTransfer { .. }
            | ClientMsg::ChannelRename { .. }) => servers::handle(app, me, conn, m).await,
        m @ (ClientMsg::Kick { .. }
            | ClientMsg::Ban { .. }
            | ClientMsg::Unban { .. }
            | ClientMsg::Bans { .. }
            | ClientMsg::Timeout { .. }
            | ClientMsg::ServerMute { .. }
            | ClientMsg::ServerDeafen { .. }
            | ClientMsg::VoiceMove { .. }
            | ClientMsg::VoiceKick { .. }
            | ClientMsg::RoleCreate { .. }
            | ClientMsg::RoleUpdate { .. }
            | ClientMsg::RoleDelete { .. }
            | ClientMsg::RoleMove { .. }
            | ClientMsg::EveryonePerms { .. }
            | ClientMsg::MemberRole { .. }
            | ClientMsg::SetNick { .. }) => moderation::handle(app, me, conn, m).await,
        m @ (ClientMsg::ThreadCreate { .. }
            | ClientMsg::Forward { .. }
            | ClientMsg::Inbox { .. }
            | ClientMsg::MarkRead { .. }
            | ClientMsg::MarkUnread { .. }
            | ClientMsg::History { .. }
            | ClientMsg::Send { .. }
            | ClientMsg::EditMessage { .. }
            | ClientMsg::DeleteMessage { .. }
            | ClientMsg::React { .. }
            | ClientMsg::Typing { .. }
            | ClientMsg::Pin { .. }
            | ClientMsg::Pins { .. }
            | ClientMsg::Search { .. }) => chat::handle(app, me, conn, m).await,
        m @ (ClientMsg::ChangePassword { .. }
            | ClientMsg::ChangeUsername { .. }
            | ClientMsg::LogoutOthers { .. }
            | ClientMsg::TotpSetup { .. }
            | ClientMsg::TotpEnable { .. }
            | ClientMsg::TotpDisable { .. }
            | ClientMsg::Block { .. }
            | ClientMsg::SetActivity { .. }
            | ClientMsg::GroupCreate { .. }
            | ClientMsg::GroupAdd { .. }
            | ClientMsg::GroupRename { .. }
            | ClientMsg::GroupIcon { .. }
            | ClientMsg::GroupKick { .. }
            | ClientMsg::GroupOwner { .. }
            | ClientMsg::GroupLeave { .. }
            | ClientMsg::FriendRequest { .. }
            | ClientMsg::FriendAccept { .. }
            | ClientMsg::FriendRemove { .. }
            | ClientMsg::OpenDm { .. }
            | ClientMsg::SetProfile { .. }
            | ClientMsg::SetPresence { .. }
            | ClientMsg::Profile { .. }) => people::handle(app, me, conn, m).await,
        m @ (ClientMsg::VideoWatch { .. }
            | ClientMsg::SoundPlay { .. }
            | ClientMsg::VoiceJoin { .. }
            | ClientMsg::VoiceLeave { .. }
            | ClientMsg::VoiceSet { .. }
            | ClientMsg::VoiceTransport { .. }
            | ClientMsg::CallDecline { .. }
            | ClientMsg::VideoSet { .. }
            | ClientMsg::VideoKeyframe { .. }) => media::handle(app, me, conn, m).await,
        m @ (ClientMsg::SetPrivacy(..)
            | ClientMsg::SetProfileExtra(..)
            | ClientMsg::SetGuildAvatar { .. }
            | ClientMsg::EmojiLookup { .. }
            | ClientMsg::Sessions { .. }
            | ClientMsg::SessionRevoke { .. }
            | ClientMsg::SaveSynced { .. }) => settings::handle(app, me, conn, m).await,
    }
}

/// Anti-spam: ráfagas de hasta 20 acciones, luego 5 por segundo.
struct Bucket {
    tokens: f32,
    last: Instant,
}

impl Bucket {
    const BURST: f32 = 20.0;
    const RATE: f32 = 5.0;

    fn new() -> Self {
        Self { tokens: Self::BURST, last: Instant::now() }
    }

    fn take(&mut self) -> bool {
        let now = Instant::now();
        self.tokens = (self.tokens + now.duration_since(self.last).as_secs_f32() * Self::RATE).min(Self::BURST);
        self.last = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}
