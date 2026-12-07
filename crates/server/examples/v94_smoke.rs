//! Prueba de los ajustes nuevos y extras (v0.9.4) contra un servidor local:
//!   v94_smoke 127.0.0.1:8721

use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async_with_config, tungstenite::Message};
use trokiu_proto::{Attachment, ChannelKind, ClientMsg, Guild, Id, Privacy, ProfileExtra, ServerMsg, User};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn send(ws: &mut Ws, m: ClientMsg) {
    ws.send(Message::Text(serde_json::to_string(&m).unwrap().into())).await.unwrap();
    tokio::time::sleep(Duration::from_millis(220)).await;
}

async fn until(ws: &mut Ws, what: &str, f: impl Fn(&ServerMsg) -> bool) -> ServerMsg {
    let end = Instant::now() + Duration::from_secs(6);
    loop {
        let left = end.saturating_duration_since(Instant::now());
        let msg = tokio::time::timeout(left, ws.next())
            .await
            .unwrap_or_else(|_| panic!("no llegó: {what}"))
            .unwrap_or_else(|| panic!("conexión cerrada esperando {what}"))
            .unwrap();
        if let Message::Text(t) = msg {
            let m: ServerMsg = serde_json::from_str(t.as_str()).unwrap();
            if f(&m) {
                return m;
            }
            if let ServerMsg::Error { message, .. } = &m {
                panic!("error inesperado esperando {what}: {message}");
            }
        }
    }
}

/// Espera un error (lo que debe fallar).
async fn refused(ws: &mut Ws, what: &str) -> String {
    match until(ws, what, |m| matches!(m, ServerMsg::Error { .. })).await {
        ServerMsg::Error { message, .. } => message,
        _ => unreachable!(),
    }
}

async fn drain(ws: &mut Ws) {
    while let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(250), ws.next()).await {}
}

async fn connect(host: &str) -> Ws {
    connect_async_with_config(format!("ws://{host}/ws"), None, true).await.unwrap().0
}

async fn account(host: &str, name: &str) -> (Ws, User, String) {
    let mut ws = connect(host).await;
    let reg = ClientMsg::Register { username: name.into(), password: "clave-segura-123".into(), device: "Prueba · PC".into() };
    send(&mut ws, reg).await;
    match until(&mut ws, "Ready", |m| matches!(m, ServerMsg::Ready { .. })).await {
        ServerMsg::Ready { user, token, .. } => (ws, user, token),
        _ => unreachable!(),
    }
}

async fn upload(host: &str, token: &str, name: &str, data: &[u8]) -> Attachment {
    let mut s = TcpStream::connect(host).await.unwrap();
    let head = format!(
        "POST /api/upload HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-File-Name: {name}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        data.len()
    );
    s.write_all(head.as_bytes()).await.unwrap();
    s.write_all(data).await.unwrap();
    let mut resp = Vec::new();
    s.read_to_end(&mut resp).await.unwrap();
    let text = String::from_utf8_lossy(&resp).to_string();
    let body = text.split("\r\n\r\n").nth(1).unwrap_or("");
    serde_json::from_str(body).unwrap_or_else(|_| panic!("subida falló: {text}"))
}

fn tiny_png() -> Vec<u8> {
    vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00,
        0x00, 0x03, 0x00, 0x00, 0x00, 0x02, 0x08, 0x02, 0x00, 0x00, 0x00, 0x12, 0x16, 0xF1, 0x4D, 0x00, 0x00, 0x00,
        0x13, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0x00, 0x42, 0x0C, 0x0C, 0x30, 0x02, 0x00,
        0x2C, 0x2E, 0x04, 0xFC, 0x2B, 0xDC, 0x5E, 0x22, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42,
        0x60, 0x82,
    ]
}

fn text(channel_id: Id, content: &str) -> ClientMsg {
    ClientMsg::Send { channel_id, content: content.into(), reply_to: None, attachment: None, attachments: vec![] }
}

async fn new_guild(ws: &mut Ws, name: &str) -> Guild {
    send(ws, ClientMsg::CreateGuild { name: name.into(), template: String::new() }).await;
    match until(ws, "servidor", |m| matches!(m, ServerMsg::GuildAdded(_))).await {
        ServerMsg::GuildAdded(g) => g,
        _ => unreachable!(),
    }
}

fn privacy(dm_from_servers: bool, friend_requests: u8) -> ClientMsg {
    ClientMsg::SetPrivacy(Privacy { dm_from_servers, friend_requests })
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let host = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:8721".into());
    let tag = std::process::id() % 100000;
    let (mut ana, ana_u, ana_tok) = account(&host, &format!("pana{tag}")).await;
    let (mut beto, beto_u, _) = account(&host, &format!("pbeto{tag}")).await;
    let (mut carla, _, _) = account(&host, &format!("pcarla{tag}")).await;
    // Ana y Beto comparten un servidor; no son amigos. Carla no comparte nada.
    let g = new_guild(&mut ana, "Comunes").await;
    send(&mut beto, ClientMsg::JoinGuild { invite: g.invite.clone() }).await;
    until(&mut beto, "dentro", |m| matches!(m, ServerMsg::GuildAdded(_))).await;
    let general = g.channels.iter().find(|c| c.kind == ChannelKind::Text).unwrap().id;
    drain(&mut ana).await;

    // ---- privacidad: mensajes privados ----
    send(&mut beto, privacy(false, 0)).await;
    until(&mut beto, "privacidad guardada", |m| matches!(m, ServerMsg::MyPrivacy(p) if !p.dm_from_servers)).await;
    send(&mut ana, ClientMsg::OpenDm { user_id: beto_u.id }).await;
    let why = refused(&mut ana, "privado bloqueado").await;
    assert!(why.contains("amigos"), "{why}");
    send(&mut beto, privacy(true, 0)).await;
    send(&mut ana, ClientMsg::OpenDm { user_id: beto_u.id }).await;
    let ServerMsg::DmOpened(dm) = until(&mut ana, "privado abierto", |m| matches!(m, ServerMsg::DmOpened(_))).await else { unreachable!() };
    send(&mut beto, privacy(false, 0)).await;
    send(&mut ana, text(dm.channel_id, "hola")).await;
    refused(&mut ana, "no le llega al privado").await;
    send(&mut beto, privacy(true, 0)).await;
    println!("✔ Privacidad: quien no es tu amigo solo te escribe por privado si lo permites");

    // ---- privacidad: solicitudes de amistad ----
    send(&mut beto, privacy(true, 2)).await;
    send(&mut ana, ClientMsg::FriendRequest { username: beto_u.username.clone() }).await;
    refused(&mut ana, "nadie puede mandarle solicitud").await;
    send(&mut beto, privacy(true, 1)).await;
    send(&mut carla, ClientMsg::FriendRequest { username: beto_u.username.clone() }).await;
    refused(&mut carla, "Carla no comparte servidor").await;
    send(&mut ana, ClientMsg::FriendRequest { username: beto_u.username.clone() }).await;
    until(&mut beto, "solicitud de Ana", |m| matches!(m, ServerMsg::FriendUpdate(f) if f.user.id == ana_u.id)).await;
    send(&mut beto, privacy(true, 0)).await;
    println!("✔ Solicitudes de amistad: de cualquiera, solo de tus servidores o de nadie");

    // ---- perfil completo y foto por servidor ----
    let img = upload(&host, &ana_tok, "banner.png", &tiny_png()).await;
    let extra = ProfileExtra { bio: "Hola, soy Ana".into(), pronouns: "ella".into(), banner: Some(img.id.clone()), accent: Some(0xff7a45) };
    send(&mut ana, ClientMsg::SetProfileExtra(extra.clone())).await;
    until(&mut ana, "perfil guardado", |m| matches!(m, ServerMsg::MyProfile(p) if p.bio == "Hola, soy Ana")).await;
    send(&mut beto, ClientMsg::Profile { user_id: ana_u.id }).await;
    let ServerMsg::Profile { extra: seen, .. } = until(&mut beto, "perfil de Ana", |m| matches!(m, ServerMsg::Profile { .. })).await else { unreachable!() };
    assert_eq!(seen, extra);
    send(&mut ana, ClientMsg::SetProfileExtra(ProfileExtra { bio: "x".repeat(191), ..extra.clone() })).await;
    refused(&mut ana, "sobre mí muy largo").await;
    send(&mut ana, ClientMsg::SetGuildAvatar { guild_id: g.id, avatar: Some(img.id.clone()) }).await;
    until(&mut beto, "foto de Ana en el servidor", |m| {
        matches!(m, ServerMsg::MemberUpdated { member, .. } if member.user.id == ana_u.id && member.avatar.as_deref() == Some(img.id.as_str()))
    })
    .await;
    println!("✔ Perfil con banner, color, sobre mí y pronombres; foto distinta por servidor");

    // ---- emojis de otro servidor y súper reacciones ----
    let mine = new_guild(&mut ana, "Solo Ana").await;
    send(&mut ana, ClientMsg::EmojiCreate { guild_id: mine.id, name: "pana".into(), file: img.id.clone() }).await;
    let ServerMsg::GuildUpdated(mine2) = until(&mut ana, "emoji creado", |m| matches!(m, ServerMsg::GuildUpdated(x) if !x.emojis.is_empty())).await else {
        unreachable!()
    };
    let emoji = mine2.emojis[0].clone();
    send(&mut beto, text(general, "reaccionen")).await;
    let ServerMsg::Message(msg) = until(&mut ana, "mensaje de Beto", |m| matches!(m, ServerMsg::Message(x) if x.content == "reaccionen")).await else {
        unreachable!()
    };
    let key = format!("c:{}", emoji.id);
    send(&mut ana, ClientMsg::React { message_id: msg.id, emoji: key.clone(), on: true }).await;
    until(&mut beto, "reacción con emoji de otro servidor", |m| {
        matches!(m, ServerMsg::MessageUpdated(x) if x.reactions.iter().any(|r| r.emoji == key))
    })
    .await;
    send(&mut beto, ClientMsg::EmojiLookup { ids: vec![emoji.id] }).await;
    let ServerMsg::EmojiInfo { emojis } = until(&mut beto, "datos del emoji", |m| matches!(m, ServerMsg::EmojiInfo { .. })).await else {
        unreachable!()
    };
    assert_eq!(emojis.first().map(|e| e.file.clone()), Some(emoji.file.clone()));
    send(&mut beto, ClientMsg::React { message_id: msg.id, emoji: key.clone(), on: true }).await;
    refused(&mut beto, "Beto no está en ese servidor").await;
    send(&mut ana, ClientMsg::React { message_id: msg.id, emoji: "!fire".into(), on: true }).await;
    until(&mut beto, "súper reacción", |m| matches!(m, ServerMsg::MessageUpdated(x) if x.reactions.iter().any(|r| r.emoji == "!fire"))).await;
    println!("✔ Emojis de cualquiera de tus servidores en todas partes, y súper reacciones");

    // ---- mensajes de 4000 caracteres ----
    send(&mut ana, text(general, &"a".repeat(3900))).await;
    until(&mut beto, "mensaje largo", |m| matches!(m, ServerMsg::Message(x) if x.content.len() == 3900)).await;
    send(&mut ana, text(general, &"a".repeat(4001))).await;
    refused(&mut ana, "más de 4000").await;
    println!("✔ Mensajes de hasta 4000 caracteres");

    // ---- sonidos de otro servidor en una llamada privada ----
    let wav = upload(&host, &ana_tok, "risa.wav", &[0u8; 2000]).await;
    send(&mut ana, ClientMsg::SoundCreate { guild_id: mine.id, name: "Risa".into(), file: wav.id.clone() }).await;
    let ServerMsg::GuildUpdated(mine3) = until(&mut ana, "sonido creado", |m| matches!(m, ServerMsg::GuildUpdated(x) if !x.sounds.is_empty())).await else {
        unreachable!()
    };
    let sound = mine3.sounds[0].id;
    send(&mut ana, ClientMsg::VoiceJoin { channel_id: dm.channel_id }).await;
    send(&mut beto, ClientMsg::VoiceJoin { channel_id: dm.channel_id }).await;
    drain(&mut beto).await;
    send(&mut ana, ClientMsg::SoundPlay { sound_id: sound }).await;
    until(&mut beto, "sonido en la llamada", |m| matches!(m, ServerMsg::SoundPlayed { sound_id, file, .. } if *sound_id == sound && *file == wav.id)).await;
    send(&mut beto, ClientMsg::SoundPlay { sound_id: sound }).await;
    refused(&mut beto, "sonido de un servidor ajeno").await;
    send(&mut ana, ClientMsg::VoiceLeave).await;
    send(&mut beto, ClientMsg::VoiceLeave).await;
    println!("✔ Mesa de sonidos con sonidos de cualquiera de tus servidores, también en privados");

    // ---- dispositivos ----
    let mut other = connect(&host).await;
    let login = ClientMsg::Login { username: ana_u.username.clone(), password: "clave-segura-123".into(), totp: None, device: "Prueba · Laptop".into() };
    send(&mut other, login).await;
    until(&mut other, "otro dispositivo", |m| matches!(m, ServerMsg::Ready { .. })).await;
    drain(&mut ana).await;
    send(&mut ana, ClientMsg::Sessions).await;
    let ServerMsg::Sessions { list } = until(&mut ana, "lista de dispositivos", |m| matches!(m, ServerMsg::Sessions { .. })).await else {
        unreachable!()
    };
    assert_eq!(list.len(), 2, "dos dispositivos");
    let here = list.iter().find(|s| s.current).expect("este dispositivo");
    let laptop = list.iter().find(|s| s.device == "Prueba · Laptop").expect("la laptop");
    send(&mut ana, ClientMsg::SessionRevoke { id: here.id.clone() }).await;
    refused(&mut ana, "no se cierra este desde aquí").await;
    send(&mut ana, ClientMsg::SessionRevoke { id: laptop.id.clone() }).await;
    until(&mut ana, "queda uno", |m| matches!(m, ServerMsg::Sessions { list } if list.len() == 1)).await;
    let closed = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match other.next().await {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => break,
                _ => {}
            }
        }
    })
    .await;
    assert!(closed.is_ok(), "la laptop debe quedar desconectada");
    println!("✔ Dispositivos: lista con nombre y última conexión; cerrar la sesión de otro lo desconecta");

    println!("V0.9.4: TODO BIEN ✅");
}
