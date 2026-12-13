//! Datos de ejemplo para las capturas del README (no es una prueba):
//!   demo_shots 127.0.0.1:8721 /tmp/demo/token
//! Crea "nico" (para la app) y a sus amigos, un servidor con la plantilla de
//! Amigos y una conversación con respuestas, reacciones, menciones y formato.
//! Después se queda conectado una hora para que todos salgan en línea.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async_with_config, tungstenite::Message};
use trokiu_proto::{ClientMsg, FriendState, ProfileExtra, ServerMsg, User};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn send(ws: &mut Ws, m: ClientMsg) {
    ws.send(Message::Text(serde_json::to_string(&m).unwrap().into())).await.unwrap();
    tokio::time::sleep(Duration::from_millis(350)).await; // anti-spam: 3 por segundo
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

async fn account(host: &str, name: &str) -> (Ws, User, String) {
    let mut ws = connect_async_with_config(format!("ws://{host}/ws"), None, true).await.unwrap().0;
    send(&mut ws, ClientMsg::Register { username: name.into(), password: "clave-segura-123".into(), device: String::new() }).await;
    match until(&mut ws, "Ready", |m| matches!(m, ServerMsg::Ready { .. })).await {
        ServerMsg::Ready { user, token, .. } => (ws, user, token),
        _ => unreachable!(),
    }
}

/// Manda un mensaje (respuesta opcional) y devuelve su id.
async fn say(ws: &mut Ws, channel_id: i64, content: &str, reply_to: Option<i64>) -> i64 {
    send(ws, ClientMsg::Send { channel_id, content: content.into(), reply_to, attachment: None, attachments: vec![] }).await;
    let text = content.to_string();
    match until(ws, "mensaje", move |m| matches!(m, ServerMsg::Message(x) if x.content == text)).await {
        ServerMsg::Message(m) => m.id,
        _ => unreachable!(),
    }
}

/// Sube un archivo como `token` (HTTP a mano: los ejemplos no traen cliente HTTP) y devuelve su id.
async fn upload(host: &str, token: &str, path: &str, name: &str) -> Option<String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let body = std::fs::read(path).ok()?;
    let mut s = TcpStream::connect(host).await.ok()?;
    let head = format!(
        "POST /api/upload HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-File-Name: {name}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes()).await.ok()?;
    s.write_all(&body).await.ok()?;
    let mut resp = String::new();
    s.read_to_string(&mut resp).await.ok()?;
    let json = resp.split("\r\n\r\n").nth(1)?;
    let v: serde_json::Value = serde_json::from_str(json.trim()).ok()?;
    v.get("id")?.as_str().map(str::to_owned)
}

async fn react(ws: &mut Ws, message_id: i64, emoji: &str) {
    send(ws, ClientMsg::React { message_id, emoji: emoji.into(), on: true }).await;
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let host = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:8721".into());
    let token_file = std::env::args().nth(2).unwrap_or_else(|| "/tmp/demo-token".into());
    let (mut nico, nico_u, token) = account(&host, "nico").await;
    let (mut sofia, _, sofia_token) = account(&host, "sofia").await;
    let (mut luis, _, _) = account(&host, "luis").await;
    let (mut maria, _, _) = account(&host, "maria").await;

    // Amistades con nico
    for (ws, name) in [(&mut sofia, "sofia"), (&mut luis, "luis"), (&mut maria, "maria")] {
        send(&mut nico, ClientMsg::FriendRequest { username: name.into() }).await;
        until(ws, "solicitud", |m| matches!(m, ServerMsg::FriendUpdate(f) if f.state == FriendState::Incoming)).await;
        send(ws, ClientMsg::FriendAccept { user_id: nico_u.id }).await;
    }
    // Perfiles
    send(&mut nico, ClientMsg::SetProfileExtra(ProfileExtra { bio: "Organizo las partidas de los viernes.".into(), pronouns: "él".into(), banner: None, accent: Some(0xff7a45) })).await;
    send(&mut sofia, ClientMsg::SetProfile { status_text: "jugando hasta tarde".into(), avatar: None }).await;
    send(&mut sofia, ClientMsg::SetProfileExtra(ProfileExtra { bio: "Siempre llevo las cartas.".into(), pronouns: "ella".into(), banner: None, accent: Some(0x36c2ff) })).await;

    // Servidor con la plantilla de Amigos
    send(&mut nico, ClientMsg::CreateGuild { name: "Los Panas".into(), template: "friends".into() }).await;
    let ServerMsg::GuildAdded(g) = until(&mut nico, "servidor", |m| matches!(m, ServerMsg::GuildAdded(_))).await else { unreachable!() };
    for ws in [&mut sofia, &mut luis, &mut maria] {
        send(ws, ClientMsg::JoinGuild { invite: g.invite.clone() }).await;
        until(ws, "dentro", |m| matches!(m, ServerMsg::GuildAdded(_))).await;
    }
    // Banner y descripción (v0.9.14): el banner lo genera demo-shots.sh
    if let Some(path) = std::env::args().nth(3) {
        match upload(&host, &token, &path, "banner.png").await {
            Some(id) => send(&mut nico, ClientMsg::GuildBanner { guild_id: g.id, banner: Some(id) }).await,
            None => println!("no se pudo subir el banner"),
        }
    }
    send(&mut nico, ClientMsg::GuildDescription { guild_id: g.id, description: "Los de siempre: partidas los viernes y planes el finde.".into() }).await;
    let general = g.channels.iter().find(|c| c.name == "general").unwrap().id;
    let planes = g.channels.iter().find(|c| c.name == "planes").unwrap().id;

    // La conversación
    let a = say(&mut sofia, general, "buenas gente, ¿quién juega hoy?", None).await;
    let b = say(&mut luis, general, "yo me apunto después de las 8", Some(a)).await;
    let c = say(&mut maria, general, "**yo también**, y esta vez traigo los snacks", None).await;
    let d = say(&mut nico, general, "jajaja dale, entonces somos 4 :fire:", Some(c)).await;
    say(&mut sofia, general, "listo, abro la *Sala general* a las 8:30", None).await;
    let e = say(&mut luis, general, "el código de la partida privada es `PANAS-2026`", None).await;
    say(&mut maria, general, "@nico no te vayas a dormir otra vez como el viernes", None).await;
    say(&mut sofia, planes, "sábado: cine y después pizza", None).await;
    say(&mut luis, general, "vi el final de la serie: ||el hermano era el traidor|| no lo puedo creer", None).await;
    // v0.9.14: imagen spoiler y enlace a un mensaje
    if let Some(path) = std::env::args().nth(3) {
        if let Some(id) = upload(&host, &sofia_token, &path, "SPOILER_atardecer.png").await {
            send(&mut sofia, ClientMsg::Send { channel_id: general, content: "la foto del finde".into(), reply_to: None, attachment: Some(id.clone()), attachments: vec![id] }).await;
            until(&mut sofia, "foto", |m| matches!(m, ServerMsg::Message(x) if x.content == "la foto del finde")).await;
        }
    }
    say(&mut maria, general, &format!("lo que dijo sofia trokiu://mensaje/{general}/{a}"), None).await;
    say(&mut maria, general, "plan:\n1. cenar\n2. jugar\n-# si llueve lo movemos", None).await;
    react(&mut luis, a, "like").await;
    react(&mut maria, a, "like").await;
    react(&mut nico, b, "party").await;
    react(&mut sofia, c, "!fire").await;
    react(&mut luis, c, "laugh").await;
    react(&mut maria, d, "love").await;
    react(&mut sofia, e, "eyes").await;
    // "Activo ahora" en la página de amigos
    send(&mut sofia, ClientMsg::SetActivity { text: Some("Minecraft".into()) }).await;
    send(&mut luis, ClientMsg::SetActivity { text: Some("Rocket League".into()) }).await;
    drop(nico); // sus mensajes quedan sin leer en #planes
    std::fs::write(&token_file, &token).unwrap();
    println!("[   0s] LISTO: conversación creada");
    // Que los demás sigan en línea un rato (con un ping cada 20 s)
    for _ in 0..180 {
        tokio::time::sleep(Duration::from_secs(20)).await;
        for ws in [&mut sofia, &mut luis, &mut maria] {
            send(ws, ClientMsg::Ping).await;
        }
    }
}
