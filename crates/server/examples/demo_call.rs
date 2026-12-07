//! Demo para revisar a ojo los no leídos y las llamadas en la app (no es una prueba automática):
//!   demo_call 127.0.0.1:8721 /tmp/demo/token
//! Crea "tú" (para la app) y "sofia", deja mensajes sin leer y luego Sofía llama:
//!   1. mensajes sin leer (3 en el privado, 2 en #general, 4 en #anuncios con una mención)
//!   2. si la llamas: la 1.ª vez no contesta (se cuelga sola), la 2.ª contesta y habla 30 s
//!   3. 15 s después te llama ella y nadie contesta durante 30 s → llamada perdida

use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async_with_config, tungstenite::Message};
use trokiu_proto::{ChannelKind, ClientMsg, FriendState, ServerMsg, User};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn send(ws: &mut Ws, m: ClientMsg) {
    ws.send(Message::Text(serde_json::to_string(&m).unwrap().into())).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
}

async fn until(ws: &mut Ws, what: &str, f: impl Fn(&ServerMsg) -> bool) -> ServerMsg {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(10), ws.next())
            .await
            .unwrap_or_else(|_| panic!("no llegó: {what}"))
            .unwrap()
            .unwrap();
        if let Message::Text(t) = msg {
            if let Ok(m) = serde_json::from_str::<ServerMsg>(t.as_str()) {
                if f(&m) {
                    return m;
                }
            }
        }
    }
}

/// Espera leyendo (y respondiendo pings) hasta `dur`, o hasta que `f` diga que sí.
async fn idle(ws: &mut Ws, dur: Duration, f: impl Fn(&ServerMsg) -> bool) -> Option<ServerMsg> {
    let end = Instant::now() + dur;
    let mut ping = Instant::now();
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        if ping.elapsed() > Duration::from_secs(20) {
            send(ws, ClientMsg::Ping).await;
            ping = Instant::now();
        }
        if let Ok(Some(Ok(Message::Text(t)))) = tokio::time::timeout(left.min(Duration::from_secs(5)), ws.next()).await {
            if let Ok(m) = serde_json::from_str::<ServerMsg>(t.as_str()) {
                if f(&m) {
                    return Some(m);
                }
            }
        }
    }
}

async fn account(host: &str, name: &str) -> (Ws, User, String) {
    let mut ws = connect_async_with_config(format!("ws://{host}/ws"), None, true).await.unwrap().0;
    send(&mut ws, ClientMsg::Register { username: name.into(), password: "clave-segura-123".into(), device: String::new() }).await;
    match until(&mut ws, "Ready", |m| matches!(m, ServerMsg::Ready { .. })).await {
        ServerMsg::Ready { user, token, .. } => (ws, user, token),
        _ => unreachable!(),
    }
}

fn text(channel_id: i64, content: &str) -> ClientMsg {
    ClientMsg::Send { channel_id, content: content.into(), reply_to: None, attachment: None, attachments: vec![] }
}

fn log(t0: Instant, what: &str) {
    println!("[{:>4}s] {what}", t0.elapsed().as_secs());
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let host = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:8721".into());
    let token_file = std::env::args().nth(2).unwrap_or_else(|| "/tmp/demo-token".into());
    let (mut yo, yo_u, token) = account(&host, "nico").await;
    let (mut sofia, sofia_u, _) = account(&host, "sofia").await;

    send(&mut yo, ClientMsg::FriendRequest { username: "sofia".into() }).await;
    until(&mut sofia, "solicitud", |m| matches!(m, ServerMsg::FriendUpdate(f) if f.state == FriendState::Incoming)).await;
    send(&mut sofia, ClientMsg::FriendAccept { user_id: yo_u.id }).await;
    send(&mut yo, ClientMsg::OpenDm { user_id: sofia_u.id }).await;
    let ServerMsg::DmOpened(dm) = until(&mut yo, "privado", |m| matches!(m, ServerMsg::DmOpened(_))).await else { unreachable!() };
    send(&mut yo, ClientMsg::CreateGuild { name: "Los Panas".into(), template: String::new() }).await;
    let ServerMsg::GuildAdded(g) = until(&mut yo, "servidor", |m| matches!(m, ServerMsg::GuildAdded(_))).await else { unreachable!() };
    send(&mut yo, ClientMsg::CreateChannel { guild_id: g.id, name: "anuncios".into(), kind: ChannelKind::Text, parent_id: None }).await;
    let ServerMsg::GuildUpdated(g) =
        until(&mut yo, "canal", |m| matches!(m, ServerMsg::GuildUpdated(x) if x.channels.iter().any(|c| c.name == "anuncios"))).await
    else {
        unreachable!()
    };
    send(&mut sofia, ClientMsg::JoinGuild { invite: g.invite.clone() }).await;
    until(&mut sofia, "dentro", |m| matches!(m, ServerMsg::GuildAdded(_))).await;
    let general = g.channels.iter().find(|c| c.name == "general").unwrap().id;
    let anuncios = g.channels.iter().find(|c| c.name == "anuncios").unwrap().id;
    drop(yo);
    tokio::time::sleep(Duration::from_millis(400)).await;

    for t in ["holaaa", "¿estás por ahí?", "te tengo que contar algo"] {
        send(&mut sofia, text(dm.channel_id, t)).await;
    }
    // v0.9.5: un mensaje viejo, más de una página de charla y una respuesta a él
    // (para probar "ir al mensaje respondido", que tiene que cargar lo anterior)
    send(&mut sofia, text(general, "¿quién trae las cartas el sábado?")).await;
    let ServerMsg::Message(old) =
        until(&mut sofia, "mensaje viejo", |m| matches!(m, ServerMsg::Message(x) if x.content.contains("cartas"))).await
    else {
        unreachable!()
    };
    for i in 1..=55 {
        send(&mut sofia, text(general, &format!("charla {i}"))).await;
        tokio::time::sleep(Duration::from_millis(150)).await; // anti-spam: 3 por segundo
    }
    send(&mut sofia, ClientMsg::Send { channel_id: general, content: "yo las llevo 🃏".into(), reply_to: Some(old.id), attachment: None, attachments: vec![] }).await;
    for t in ["buenas gente", "¿quién juega hoy?"] {
        send(&mut sofia, text(general, t)).await;
    }
    for t in ["aviso 1", "aviso 2", "@nico mira esto", "aviso 4"] {
        send(&mut sofia, text(anuncios, t)).await;
    }
    std::fs::write(&token_file, &token).unwrap();
    let t0 = Instant::now();
    log(t0, "LISTO: mensajes sin leer enviados");
    // En la sala de voz del servidor compartiendo pantalla (el servidor muestra el ícono arriba)
    if let Some(sala) = g.channels.iter().find(|c| c.kind == ChannelKind::Voice) {
        send(&mut sofia, ClientMsg::VoiceJoin { channel_id: sala.id }).await;
        send(&mut sofia, ClientMsg::VideoSet { camera: false, screen: true }).await;
    }

    let mut rings = 0;
    while rings < 2 {
        if idle(&mut sofia, Duration::from_secs(600), |m| matches!(m, ServerMsg::CallRing { .. })).await.is_none() {
            log(t0, "nadie llamó, fin");
            return;
        }
        rings += 1;
        if rings == 1 {
            log(t0, "te llaman: no contesto");
        } else {
            log(t0, "te llaman: contesto en 4 s");
            idle(&mut sofia, Duration::from_secs(4), |_| false).await;
            send(&mut sofia, ClientMsg::VoiceJoin { channel_id: dm.channel_id }).await;
            idle(&mut sofia, Duration::from_secs(30), |_| false).await;
            send(&mut sofia, ClientMsg::VoiceLeave).await;
            log(t0, "Sofía colgó");
        }
    }
    idle(&mut sofia, Duration::from_secs(15), |_| false).await;
    log(t0, "Sofía llama…");
    send(&mut sofia, ClientMsg::VoiceJoin { channel_id: dm.channel_id }).await;
    idle(&mut sofia, Duration::from_secs(30), |_| false).await;
    send(&mut sofia, ClientMsg::VoiceLeave).await;
    log(t0, "Sofía colgó (llamada perdida)");
    send(&mut sofia, text(dm.channel_id, "¿me llamas luego?")).await;
    idle(&mut sofia, Duration::from_secs(60), |_| false).await;
    log(t0, "fin");
}

