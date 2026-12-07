//! Prueba de lo nuevo de mensajes (v0.7) contra un servidor local:
//!   msg_smoke 127.0.0.1:8721
//! Varios archivos, emojis propios y reacciones nuevas, @everyone y roles,
//! bandeja de menciones, hilos y reenviar.

use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async_with_config, tungstenite::Message};
use trokiu_proto::{Attachment, ClientMsg, Role, ServerMsg, perm};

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

async fn drain(ws: &mut Ws) {
    while let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(250), ws.next()).await {}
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

fn text(channel_id: i64, content: &str) -> ClientMsg {
    ClientMsg::Send { channel_id, content: content.into(), reply_to: None, attachment: None, attachments: vec![] }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let host = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:8721".into());
    let tag = std::process::id() % 100000;
    let (mut ana, _ana_u, ana_tok) = account(&host, &format!("xana{tag}")).await;
    let (mut beto, beto_u, _) = account(&host, &format!("xbeto{tag}")).await;

    send(&mut ana, ClientMsg::CreateGuild { name: "Mensajes".into(), template: String::new() }).await;
    let ServerMsg::GuildAdded(g) = until(&mut ana, "servidor", |m| matches!(m, ServerMsg::GuildAdded(_))).await else {
        unreachable!()
    };
    send(&mut beto, ClientMsg::JoinGuild { invite: g.invite.clone() }).await;
    until(&mut beto, "dentro", |m| matches!(m, ServerMsg::GuildAdded(_))).await;
    let general = g.channels.iter().find(|c| c.name == "general").unwrap().id;
    send(&mut ana, ClientMsg::CreateChannel { guild_id: g.id, name: "otro".into(), kind: trokiu_proto::ChannelKind::Text, parent_id: None }).await;
    let ServerMsg::GuildUpdated(g2) = until(&mut ana, "canal otro", |m| matches!(m, ServerMsg::GuildUpdated(x) if x.channels.iter().any(|c| c.name == "otro"))).await else {
        unreachable!()
    };
    let otro = g2.channels.iter().find(|c| c.name == "otro").unwrap().id;
    drain(&mut ana).await;
    drain(&mut beto).await;

    // ---- varios archivos ----
    let a1 = upload(&host, &ana_tok, "uno.png", &tiny_png()).await;
    let a2 = upload(&host, &ana_tok, "dos.png", &tiny_png()).await;
    let a3 = upload(&host, &ana_tok, "notas.txt", b"hola mundo").await;
    send(
        &mut ana,
        ClientMsg::Send {
            channel_id: general,
            content: "tres archivos".into(),
            reply_to: None,
            attachment: None,
            attachments: vec![a1.id.clone(), a2.id.clone(), a3.id.clone()],
        },
    )
    .await;
    let ServerMsg::Message(multi) = until(&mut beto, "mensaje con 3 archivos", |m| matches!(m, ServerMsg::Message(_))).await else {
        unreachable!()
    };
    assert_eq!(multi.attachments.len(), 3);
    assert_eq!(multi.attachment.as_ref().map(|a| a.id.as_str()), Some(a1.id.as_str()), "apps viejas ven el primero");
    send(&mut beto, ClientMsg::History { channel_id: general, before: None }).await;
    let ServerMsg::History { messages, .. } = until(&mut beto, "historial", |m| matches!(m, ServerMsg::History { .. })).await else {
        unreachable!()
    };
    assert_eq!(messages.last().unwrap().attachments.len(), 3, "el historial trae los 3");
    println!("✔ Varios archivos en un mensaje (y apps viejas ven el primero)");

    // ---- emojis ----
    send(&mut ana, ClientMsg::React { message_id: multi.id, emoji: "rocket".into(), on: true }).await;
    until(&mut beto, "reacción nueva", |m| matches!(m, ServerMsg::MessageUpdated(x) if x.reactions.iter().any(|r| r.emoji == "rocket"))).await;
    send(&mut ana, ClientMsg::React { message_id: multi.id, emoji: "inventado".into(), on: true }).await;
    until(&mut ana, "reacción que no existe", err()).await;
    let img = upload(&host, &ana_tok, "pana.png", &tiny_png()).await;
    send(&mut beto, ClientMsg::EmojiCreate { guild_id: g.id, name: "hack".into(), file: img.id.clone() }).await;
    until(&mut beto, "sin permiso para emojis", err()).await;
    send(&mut ana, ClientMsg::EmojiCreate { guild_id: g.id, name: "pana".into(), file: img.id.clone() }).await;
    let ServerMsg::GuildUpdated(g3) = until(&mut beto, "emoji del servidor", |m| matches!(m, ServerMsg::GuildUpdated(x) if !x.emojis.is_empty())).await else {
        unreachable!()
    };
    let pana = g3.emojis[0].clone();
    assert_eq!(pana.name, "pana");
    send(&mut beto, ClientMsg::React { message_id: multi.id, emoji: format!("c:{}", pana.id), on: true }).await;
    until(&mut ana, "reacción con emoji propio", |m| {
        matches!(m, ServerMsg::MessageUpdated(x) if x.reactions.iter().any(|r| r.emoji == format!("c:{}", pana.id)))
    })
    .await;
    send(&mut ana, ClientMsg::EmojiCreate { guild_id: g.id, name: "pana".into(), file: img.id.clone() }).await;
    until(&mut ana, "nombre repetido", err()).await;
    println!("✔ Reacciones con más emojis y emojis propios del servidor (solo con permiso)");

    // ---- menciones ----
    drain(&mut ana).await;
    drain(&mut beto).await;
    send(&mut ana, ClientMsg::RoleCreate { guild_id: g.id, name: "Panas".into() }).await;
    let ServerMsg::GuildUpdated(g4) = until(&mut ana, "rol", |m| matches!(m, ServerMsg::GuildUpdated(x) if !x.roles.is_empty())).await else {
        unreachable!()
    };
    let panas: Role = g4.roles[0].clone();
    send(&mut ana, ClientMsg::MemberRole { guild_id: g.id, user_id: beto_u.id, role_id: panas.id, on: true }).await;
    send(&mut ana, text(general, "atención @everyone")).await;
    until(&mut beto, "@everyone del dueño", |m| matches!(m, ServerMsg::Message(x) if x.mention_all)).await;
    send(&mut beto, text(general, "y yo digo @everyone")).await;
    until(&mut beto, "@everyone sin permiso no cuenta", |m| matches!(m, ServerMsg::Message(x) if x.content.starts_with("y yo") && !x.mention_all)).await;
    send(&mut ana, text(general, "hola @Panas, ¿juegan?")).await;
    until(&mut beto, "mención de rol", |m| matches!(m, ServerMsg::Message(x) if x.mention_roles.contains(&panas.id))).await;
    send(&mut ana, text(otro, &format!("oye @xbeto{tag} mira"))).await;
    drain(&mut beto).await;
    send(&mut beto, ClientMsg::Inbox).await;
    let ServerMsg::Inbox { messages } = until(&mut beto, "bandeja", |m| matches!(m, ServerMsg::Inbox { .. })).await else {
        unreachable!()
    };
    assert_eq!(messages.len(), 3, "everyone + rol + por nombre: {:?}", messages.iter().map(|m| &m.content).collect::<Vec<_>>());
    assert!(perm::DEFAULT & perm::MENTION_EVERYONE == 0);
    println!("✔ @everyone (solo con permiso), menciones de rol y bandeja de menciones");

    // ---- hilos ----
    send(&mut beto, ClientMsg::ThreadCreate { message_id: multi.id, name: "Sobre los archivos".into() }).await;
    let ServerMsg::ThreadOpened { thread, channel_id } = until(&mut beto, "hilo abierto", |m| matches!(m, ServerMsg::ThreadOpened { .. })).await else {
        unreachable!()
    };
    assert_eq!(channel_id, general);
    until(&mut ana, "el mensaje muestra el hilo", |m| matches!(m, ServerMsg::MessageUpdated(x) if x.thread.as_ref().is_some_and(|t| t.id == thread.id))).await;
    send(&mut ana, text(thread.id, "respuesta en el hilo")).await;
    // Primero llega el contador (así la app ya conoce el hilo), luego el mensaje
    until(&mut beto, "contador del hilo", |m| matches!(m, ServerMsg::MessageUpdated(x) if x.thread.as_ref().is_some_and(|t| t.count == 1))).await;
    until(&mut beto, "mensaje del hilo", |m| matches!(m, ServerMsg::Message(x) if x.channel_id == thread.id)).await;
    send(&mut beto, ClientMsg::History { channel_id: thread.id, before: None }).await;
    until(&mut beto, "historial del hilo", |m| matches!(m, ServerMsg::History { messages, .. } if messages.len() == 1)).await;
    send(&mut beto, ClientMsg::ThreadCreate { message_id: multi.id, name: "otro".into() }).await;
    until(&mut beto, "mismo hilo (no se duplica)", |m| matches!(m, ServerMsg::ThreadOpened { thread: t, .. } if t.id == thread.id)).await;
    println!("✔ Hilos: abrir, escribir, contador en el mensaje y sin duplicados");

    // ---- reenviar ----
    drain(&mut ana).await;
    send(&mut beto, ClientMsg::Forward { message_id: multi.id, channel_id: otro }).await;
    let ServerMsg::Message(f) = until(&mut ana, "reenviado", |m| matches!(m, ServerMsg::Message(x) if x.channel_id == otro && x.forwarded.is_some())).await else {
        unreachable!()
    };
    let fw = f.forwarded.unwrap();
    assert_eq!((fw.place.as_str(), f.attachments.len()), ("#general", 3));
    assert_eq!(f.author.id, beto_u.id);
    println!("✔ Reenviar un mensaje (con sus archivos y de dónde venía)");

    println!("MENSAJES: TODO BIEN ✅");
}
