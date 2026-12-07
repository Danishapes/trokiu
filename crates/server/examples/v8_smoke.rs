//! Prueba de lo nuevo de voz y social (v0.8) contra un servidor local:
//!   v8_smoke 127.0.0.1:8721
//! Grupos de privados, llamada de grupo, mesa de sonidos, "Jugando a…",
//! elegir qué pantalla ver y audio de la pantalla.

use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async_with_config, tungstenite::Message};
use trokiu_proto::{
    Attachment, ChannelKind, ClientMsg, FriendState, ServerMsg,
    voice::{self, Crypt, KIND_SCREEN_AUDIO, KIND_VIDEO, STREAM_SCREEN},
};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn send(ws: &mut Ws, m: ClientMsg) {
    ws.send(Message::Text(serde_json::to_string(&m).unwrap().into())).await.unwrap();
    tokio::time::sleep(Duration::from_millis(220)).await;
}

async fn until(ws: &mut Ws, what: &str, f: impl Fn(&ServerMsg) -> bool) -> ServerMsg {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let left = end.saturating_duration_since(Instant::now());
        let msg = tokio::time::timeout(left, ws.next())
            .await
            .unwrap_or_else(|_| panic!("no llegó: {what}"))
            .expect("conexión cerrada")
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

fn err() -> impl Fn(&ServerMsg) -> bool {
    |m| matches!(m, ServerMsg::Error { .. })
}

/// Paquetes binarios (voz/video) que lleguen en ese rato, ya descifrados: (tipo, cuerpo).
async fn packets(ws: &mut Ws, crypt: &Crypt, wait: Duration) -> Vec<(u8, Vec<u8>)> {
    let end = Instant::now() + wait;
    let mut out = Vec::new();
    loop {
        let left = end.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, ws.next()).await {
            Ok(Some(Ok(Message::Binary(b)))) => {
                if let Some((kind, _, body)) = crypt.open_s2c(&b) {
                    out.push((kind, body));
                }
            }
            Ok(Some(Ok(_))) => continue,
            _ => return out,
        }
    }
}

async fn account(host: &str, name: &str) -> (Ws, trokiu_proto::User, String) {
    let (mut ws, _) = connect_async_with_config(format!("ws://{host}/ws"), None, true).await.unwrap();
    send(&mut ws, ClientMsg::Register { username: name.into(), password: "clave-segura-123".into(), device: String::new() }).await;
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
    serde_json::from_str(text.split("\r\n\r\n").nth(1).unwrap_or("")).unwrap_or_else(|_| panic!("subida falló: {text}"))
}

async fn befriend(a: &mut Ws, b: &mut Ws, b_name: &str, a_id: i64) {
    send(a, ClientMsg::FriendRequest { username: b_name.into() }).await;
    until(b, "solicitud", |m| matches!(m, ServerMsg::FriendUpdate(f) if f.state == FriendState::Incoming)).await;
    send(b, ClientMsg::FriendAccept { user_id: a_id }).await;
    until(a, "amigos", |m| matches!(m, ServerMsg::FriendUpdate(f) if f.state == FriendState::Friend)).await;
}

/// Entra a una sala de voz y devuelve (sesión, cifrado).
async fn join(ws: &mut Ws, channel_id: i64) -> (u32, Crypt) {
    send(ws, ClientMsg::VoiceJoin { channel_id }).await;
    match until(ws, "VoiceReady", |m| matches!(m, ServerMsg::VoiceReady { .. })).await {
        ServerMsg::VoiceReady { session, key, .. } => (session, Crypt::new(&voice::parse_key_hex(&key).unwrap())),
        _ => unreachable!(),
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let host = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:8721".into());
    let tag = std::process::id() % 100000;
    let (mut ana, ana_u, ana_tok) = account(&host, &format!("gana{tag}")).await;
    let (mut beto, beto_u, _) = account(&host, &format!("gbeto{tag}")).await;
    let (mut carla, carla_u, _) = account(&host, &format!("gcarla{tag}")).await;
    let (_dani, dani_u, _) = account(&host, &format!("gdani{tag}")).await;
    befriend(&mut ana, &mut beto, &format!("gbeto{tag}"), ana_u.id).await;
    befriend(&mut ana, &mut carla, &format!("gcarla{tag}"), ana_u.id).await;

    // ---- grupos ----
    send(&mut ana, ClientMsg::GroupCreate { user_ids: vec![beto_u.id, dani_u.id], name: "x".into() }).await;
    until(&mut ana, "solo amigos", err()).await;
    send(&mut ana, ClientMsg::GroupCreate { user_ids: vec![beto_u.id, carla_u.id], name: "Los tres".into() }).await;
    let ServerMsg::DmOpened(g) = until(&mut beto, "grupo creado", |m| matches!(m, ServerMsg::DmOpened(d) if d.group.is_some())).await else {
        unreachable!()
    };
    let gi = g.group.clone().unwrap();
    assert_eq!((gi.name.as_str(), gi.members.len(), gi.owner), ("Los tres", 3, ana_u.id));
    until(&mut carla, "Carla también", |m| matches!(m, ServerMsg::DmOpened(d) if d.channel_id == g.channel_id)).await;
    send(&mut ana, ClientMsg::Send { channel_id: g.channel_id, content: "hola grupo".into(), reply_to: None, attachment: None, attachments: vec![] }).await;
    until(&mut carla, "mensaje en el grupo", |m| matches!(m, ServerMsg::Message(x) if x.channel_id == g.channel_id)).await;
    send(&mut beto, ClientMsg::GroupRename { channel_id: g.channel_id, name: "Panas".into() }).await;
    until(&mut ana, "renombrado", |m| matches!(m, ServerMsg::DmOpened(d) if d.group.as_ref().is_some_and(|x| x.name == "Panas"))).await;
    println!("✔ Grupo de privados: crear (solo con amigos), escribir y renombrar");

    // Llamada de grupo: les suena a los demás
    let _ = join(&mut ana, g.channel_id).await;
    until(&mut beto, "timbre a Beto", |m| matches!(m, ServerMsg::CallRing { channel_id, .. } if *channel_id == g.channel_id)).await;
    until(&mut carla, "timbre a Carla", |m| matches!(m, ServerMsg::CallRing { channel_id, .. } if *channel_id == g.channel_id)).await;
    let _ = join(&mut carla, g.channel_id).await;
    until(&mut ana, "Carla en la llamada", |m| {
        matches!(m, ServerMsg::VoiceMembers { channel_id, members } if *channel_id == g.channel_id && members.len() == 2)
    })
    .await;
    send(&mut carla, ClientMsg::GroupLeave { channel_id: g.channel_id }).await;
    until(&mut carla, "Carla fuera", |m| matches!(m, ServerMsg::DmRemoved { .. })).await;
    until(&mut ana, "quedan 2", |m| matches!(m, ServerMsg::DmOpened(d) if d.group.as_ref().is_some_and(|x| x.members.len() == 2))).await;
    send(&mut carla, ClientMsg::History { channel_id: g.channel_id, before: None }).await;
    until(&mut carla, "sin acceso tras salir", err()).await;
    send(&mut ana, ClientMsg::VoiceLeave).await;
    println!("✔ Llamada de grupo (timbre a todos) y salir del grupo");

    // ---- "Jugando a…" ----
    send(&mut beto, ClientMsg::SetActivity { text: Some("Minecraft".into()) }).await;
    until(&mut ana, "Beto juega", |m| matches!(m, ServerMsg::Activity { user_id, text } if *user_id == beto_u.id && text.as_deref() == Some("Minecraft"))).await;
    println!("✔ \"Jugando a…\" llega a los amigos");

    // ---- servidor con mesa de sonidos ----
    send(&mut ana, ClientMsg::CreateGuild { name: "Sonidos".into(), template: String::new() }).await;
    let ServerMsg::GuildAdded(sg) = until(&mut ana, "servidor", |m| matches!(m, ServerMsg::GuildAdded(_))).await else {
        unreachable!()
    };
    send(&mut beto, ClientMsg::JoinGuild { invite: sg.invite.clone() }).await;
    until(&mut beto, "Beto dentro", |m| matches!(m, ServerMsg::GuildAdded(_))).await;
    send(&mut beto, ClientMsg::Members { guild_id: sg.id }).await;
    until(&mut beto, "miembros con actividad", |m| {
        matches!(m, ServerMsg::Members { members, .. } if members.iter().any(|x| x.user.id == beto_u.id && x.activity.as_deref() == Some("Minecraft")))
    })
    .await;
    let wav = upload(&host, &ana_tok, "risa.wav", &[0u8; 2000]).await;
    send(&mut beto, ClientMsg::SoundCreate { guild_id: sg.id, name: "hack".into(), file: wav.id.clone() }).await;
    until(&mut beto, "sin permiso para sonidos", err()).await;
    send(&mut ana, ClientMsg::SoundCreate { guild_id: sg.id, name: "Risa".into(), file: wav.id.clone() }).await;
    let ServerMsg::GuildUpdated(sg2) = until(&mut beto, "sonido nuevo", |m| matches!(m, ServerMsg::GuildUpdated(x) if !x.sounds.is_empty())).await else {
        unreachable!()
    };
    let sound = sg2.sounds[0].id;
    let vc = sg.channels.iter().find(|c| c.kind == ChannelKind::Voice).unwrap().id;
    let (ana_s, ana_c) = join(&mut ana, vc).await;
    let (_beto_s, beto_c) = join(&mut beto, vc).await;
    send(&mut ana, ClientMsg::SoundPlay { sound_id: sound }).await;
    until(&mut beto, "suena para Beto", |m| matches!(m, ServerMsg::SoundPlayed { sound_id, user_id, .. } if *sound_id == sound && *user_id == ana_u.id)).await;
    send(&mut ana, ClientMsg::SoundPlay { sound_id: sound }).await;
    until(&mut ana, "anti-spam de sonidos", err()).await;
    println!("✔ Mesa de sonidos (solo con permiso, se escucha en la sala, con anti-spam)");

    // ---- pantalla: elegir qué ver + audio de la pantalla ----
    send(&mut ana, ClientMsg::VideoSet { camera: false, screen: true }).await;
    let mut ctr = 0u64;
    let mut seq = 0u32;
    let screen_burst = |ctr: &mut u64, seq: &mut u32| -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for body in voice::split_frame(STREAM_SCREEN, *seq, voice::FLAG_KEYFRAME, b"imagen") {
            out.push(ana_c.seal_c2s(KIND_VIDEO, ana_s, *ctr, &body));
            *ctr += 1;
        }
        out.push(ana_c.seal_c2s(KIND_SCREEN_AUDIO, ana_s, *ctr, &voice::audio_c2s(*seq, 0, b"opus-musica")));
        *ctr += 1;
        *seq += 1;
        out
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    let _ = packets(&mut beto, &beto_c, Duration::from_millis(200)).await;
    for p in screen_burst(&mut ctr, &mut seq) {
        ana.send(Message::Binary(p.into())).await.unwrap();
    }
    let got = packets(&mut beto, &beto_c, Duration::from_millis(600)).await;
    assert!(got.iter().any(|(k, _)| *k == KIND_VIDEO), "app vieja recibe la pantalla");
    assert!(got.iter().any(|(k, _)| *k == KIND_SCREEN_AUDIO), "y su audio");
    // Beto elige no verla
    send(&mut beto, ClientMsg::VideoWatch { user_id: ana_u.id, on: false }).await;
    for p in screen_burst(&mut ctr, &mut seq) {
        ana.send(Message::Binary(p.into())).await.unwrap();
    }
    let got = packets(&mut beto, &beto_c, Duration::from_millis(600)).await;
    assert!(!got.iter().any(|(k, _)| *k == KIND_VIDEO || *k == KIND_SCREEN_AUDIO), "ya no le llega");
    // Y luego sí
    send(&mut beto, ClientMsg::VideoWatch { user_id: ana_u.id, on: true }).await;
    until(&mut ana, "piden imagen completa", |m| matches!(m, ServerMsg::VideoKeyframeRequest)).await;
    for p in screen_burst(&mut ctr, &mut seq) {
        ana.send(Message::Binary(p.into())).await.unwrap();
    }
    let got = packets(&mut beto, &beto_c, Duration::from_millis(600)).await;
    assert!(got.iter().any(|(k, _)| *k == KIND_VIDEO) && got.iter().any(|(k, _)| *k == KIND_SCREEN_AUDIO), "vuelve a llegar");
    println!("✔ Elegir qué pantalla ver (y su audio): sin verla no gasta internet");

    println!("V0.8: TODO BIEN ✅");
}
