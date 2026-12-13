//! Prueba de lo "social" contra un servidor encendido (http/ws sin TLS, local):
//!   social_smoke 127.0.0.1:8721
//! Amigos, privados, editar, responder, reacciones, archivos, perfil, estados,
//! llamadas y administración de servidores.

use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async_with_config, tungstenite::Message};
use trokiu_proto::{AttachKind, Attachment, ClientMsg, FriendState, ServerMsg, Status};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn send(ws: &mut Ws, m: ClientMsg) {
    ws.send(Message::Text(serde_json::to_string(&m).unwrap().into())).await.unwrap();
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
            if let ServerMsg::Error { message, .. } = &m {
                if !f(&m) {
                    panic!("error inesperado esperando {what}: {message}");
                }
            }
            if f(&m) {
                return m;
            }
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

/// POST /api/upload con HTTP/1.1 a mano (la prueba no necesita un cliente HTTP).
async fn upload(host: &str, token: &str, name: &str, data: &[u8]) -> (u16, String) {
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
    let code: u16 = text.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (code, body)
}

async fn http_get(host: &str, path: &str) -> (u16, String, usize) {
    let mut s = TcpStream::connect(host).await.unwrap();
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
    let mut resp = Vec::new();
    s.read_to_end(&mut resp).await.unwrap();
    let split = resp.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(resp.len());
    let head = String::from_utf8_lossy(&resp[..split]).to_string();
    let code = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    (code, head, resp.len().saturating_sub(split + 4))
}

/// PNG válido de 3x2 píxeles.
fn tiny_png() -> Vec<u8> {
    vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00,
        0x00, 0x03, 0x00, 0x00, 0x00, 0x02, 0x08, 0x02, 0x00, 0x00, 0x00, 0x12, 0x16, 0xF1, 0x4D, 0x00, 0x00, 0x00,
        0x13, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0x00, 0x42, 0x0C, 0x0C, 0x30, 0x02, 0x00,
        0x2C, 0x2E, 0x04, 0xFC, 0x2B, 0xDC, 0x5E, 0x22, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42,
        0x60, 0x82,
    ]
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let host = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:8721".into());
    let tag = std::process::id() % 100000;
    let (mut ana, ana_u, ana_tok) = account(&host, &format!("sana{tag}")).await;
    let (mut beto, beto_u, _) = account(&host, &format!("sbeto{tag}")).await;

    // ---- amigos ----
    send(&mut ana, ClientMsg::FriendRequest { username: format!("SBETO{tag}") }).await; // sin distinguir mayúsculas
    until(&mut ana, "solicitud enviada", |m| matches!(m, ServerMsg::FriendUpdate(f) if f.state == FriendState::Outgoing)).await;
    until(&mut beto, "solicitud recibida", |m| {
        matches!(m, ServerMsg::FriendUpdate(f) if f.state == FriendState::Incoming && f.user.id == ana_u.id)
    })
    .await;
    println!("✔ Solicitud de amistad por nombre de usuario");
    send(&mut ana, ClientMsg::FriendRequest { username: format!("sana{tag}") }).await;
    until(&mut ana, "no a sí mismo", |m| matches!(m, ServerMsg::Error { .. })).await;
    send(&mut beto, ClientMsg::FriendAccept { user_id: ana_u.id }).await;
    until(&mut ana, "ya son amigos", |m| {
        matches!(m, ServerMsg::FriendUpdate(f) if f.state == FriendState::Friend && f.status == Status::Online)
    })
    .await;
    until(&mut beto, "ya son amigos (Beto)", |m| matches!(m, ServerMsg::FriendUpdate(f) if f.state == FriendState::Friend))
        .await;
    println!("✔ Aceptada: ahora son amigos y se ven en línea");

    // ---- privado ----
    send(&mut ana, ClientMsg::OpenDm { user_id: beto_u.id }).await;
    let ServerMsg::DmOpened(dm) = until(&mut ana, "DmOpened", |m| matches!(m, ServerMsg::DmOpened(_))).await else {
        unreachable!()
    };
    send(&mut ana, ClientMsg::Send { channel_id: dm.channel_id, content: "hola por privado".into(), reply_to: None, attachment: None, attachments: vec![] })
        .await;
    let ServerMsg::Message(first) = until(&mut beto, "mensaje privado", |m| matches!(m, ServerMsg::Message(x) if x.author.id != beto_u.id)).await else {
        unreachable!()
    };
    assert_eq!(first.content, "hola por privado");
    println!("✔ Mensaje directo entre amigos (sin servidor ni canal)");

    // Responder + mención
    send(
        &mut beto,
        ClientMsg::Send {
            channel_id: dm.channel_id,
            content: format!("claro @sana{tag}"),
            reply_to: Some(first.id),
            attachment: None,
            attachments: vec![],
        },
    )
    .await;
    let ServerMsg::Message(reply) = until(&mut ana, "respuesta", |m| matches!(m, ServerMsg::Message(x) if x.reply.is_some())).await else {
        unreachable!()
    };
    assert_eq!(reply.reply.as_ref().unwrap().snippet, "hola por privado");
    assert!(trokiu_proto::mentions(&reply.content, &ana_u.username));
    println!("✔ Responder a un mensaje (con cita) y mencionar con @");

    // Editar
    send(&mut ana, ClientMsg::EditMessage { message_id: first.id, content: "hola por privado (editado)".into() }).await;
    let ServerMsg::MessageUpdated(ed) = until(&mut beto, "editado", |m| matches!(m, ServerMsg::MessageUpdated(_))).await
    else {
        unreachable!()
    };
    assert!(ed.edited && ed.content.ends_with("(editado)"));
    send(&mut beto, ClientMsg::EditMessage { message_id: first.id, content: "hackeado".into() }).await;
    until(&mut beto, "no editar lo ajeno", |m| matches!(m, ServerMsg::Error { code, .. } if code == "forbidden")).await;
    println!("✔ Editar mensajes (solo los tuyos)");

    // Reacciones
    send(&mut beto, ClientMsg::React { message_id: first.id, emoji: "fire".into(), on: true }).await;
    send(&mut ana, ClientMsg::React { message_id: first.id, emoji: "fire".into(), on: true }).await;
    until(&mut ana, "2 reacciones", |m| {
        matches!(m, ServerMsg::MessageUpdated(x) if x.reactions.first().is_some_and(|r| r.emoji == "fire" && r.users.len() == 2))
    })
    .await;
    send(&mut ana, ClientMsg::React { message_id: first.id, emoji: "no-existe".into(), on: true }).await;
    until(&mut ana, "reacción inválida", |m| matches!(m, ServerMsg::Error { .. })).await;
    println!("✔ Reacciones");

    // Archivos
    let (code, _) = upload(&host, "token-malo", "x.png", &tiny_png()).await;
    assert_eq!(code, 401);
    let (code, body) = upload(&host, &ana_tok, "mi%20foto.png", &tiny_png()).await;
    assert_eq!(code, 200, "{body}");
    let img: Attachment = serde_json::from_str(&body).unwrap();
    assert_eq!((img.kind, img.width, img.height, img.name.as_str()), (AttachKind::Image, 3, 2, "mi foto.png"));
    let (code, _, len) = http_get(&host, &format!("/files/{}", img.id)).await;
    assert_eq!((code, len), (200, tiny_png().len()));
    let (code, body) = upload(&host, &ana_tok, "notas.html", b"<script>alert(1)</script>").await;
    assert_eq!(code, 200);
    let doc: Attachment = serde_json::from_str(&body).unwrap();
    let (_, head, _) = http_get(&host, &format!("/files/{}", doc.id)).await;
    assert!(head.to_lowercase().contains("application/octet-stream") && head.contains("attachment"), "{head}");
    send(
        &mut ana,
        ClientMsg::Send { channel_id: dm.channel_id, content: String::new(), reply_to: None, attachment: Some(img.id.clone()), attachments: vec![] },
    )
    .await;
    let ServerMsg::Message(with_img) = until(&mut beto, "imagen", |m| matches!(m, ServerMsg::Message(x) if x.attachment.is_some())).await else {
        unreachable!()
    };
    assert_eq!(with_img.attachment.as_ref().unwrap().id, img.id);
    println!("✔ Subir y enviar imágenes y archivos (los .html se descargan, no se abren)");

    // Perfil
    send(&mut ana, ClientMsg::SetProfile { status_text: "Programando Trokiu".into(), avatar: Some(img.id.clone()) }).await;
    until(&mut beto, "perfil actualizado", |m| {
        matches!(m, ServerMsg::UserUpdated(u) if u.id == ana_u.id && u.avatar.as_deref() == Some(img.id.as_str()) && u.status_text == "Programando Trokiu")
    })
    .await;
    send(&mut ana, ClientMsg::SetProfile { status_text: String::new(), avatar: Some(doc.id.clone()) }).await;
    until(&mut ana, "foto no imagen", |m| matches!(m, ServerMsg::Error { .. })).await;
    println!("✔ Foto de perfil y estado personalizado");

    // Estados
    send(&mut ana, ClientMsg::SetPresence { status: Status::Dnd }).await;
    until(&mut beto, "no molestar", |m| matches!(m, ServerMsg::Presence { user_id, status: Status::Dnd, .. } if *user_id == ana_u.id))
        .await;
    send(&mut ana, ClientMsg::SetPresence { status: Status::Invisible }).await;
    until(&mut beto, "invisible = desconectada", |m| {
        matches!(m, ServerMsg::Presence { user_id, online: false, status: Status::Offline } if *user_id == ana_u.id)
    })
    .await;
    send(&mut ana, ClientMsg::SetPresence { status: Status::Online }).await;
    until(&mut beto, "en línea otra vez", |m| matches!(m, ServerMsg::Presence { status: Status::Online, .. })).await;
    println!("✔ Estados: no molestar, invisible y en línea");

    // Llamada por privado
    send(&mut ana, ClientMsg::VoiceJoin { channel_id: dm.channel_id }).await;
    until(&mut ana, "VoiceReady privado", |m| matches!(m, ServerMsg::VoiceReady { .. })).await;
    until(&mut beto, "suena la llamada", |m| matches!(m, ServerMsg::CallRing { from, .. } if from.id == ana_u.id)).await;
    send(&mut beto, ClientMsg::CallDecline { channel_id: dm.channel_id }).await;
    until(&mut ana, "llamada rechazada", |m| matches!(m, ServerMsg::CallDeclined { .. })).await;
    send(&mut beto, ClientMsg::VoiceJoin { channel_id: dm.channel_id }).await;
    until(&mut ana, "Beto contestó", |m| matches!(m, ServerMsg::VoiceMembers { members, .. } if members.len() == 2)).await;
    send(&mut beto, ClientMsg::VideoSet { camera: true, screen: false }).await;
    until(&mut ana, "cámara encendida", |m| {
        matches!(m, ServerMsg::VoiceMembers { members, .. } if members.iter().any(|v| v.camera))
    })
    .await;
    send(&mut ana, ClientMsg::VideoKeyframe { user_id: beto_u.id }).await;
    until(&mut beto, "pedido de imagen completa", |m| matches!(m, ServerMsg::VideoKeyframeRequest)).await;
    send(&mut ana, ClientMsg::VoiceLeave).await;
    send(&mut beto, ClientMsg::VoiceLeave).await;
    println!("✔ Llamada por privado: suena, se rechaza, se contesta, cámara");

    // ---- administración de servidores ----
    tokio::time::sleep(Duration::from_secs(4)).await; // que se recargue el anti-spam
    let (mut carla, carla_u, _) = account(&host, &format!("scarla{tag}")).await;
    send(&mut ana, ClientMsg::CreateGuild { name: "Admin test".into(), template: String::new() }).await;
    let ServerMsg::GuildAdded(g) = until(&mut ana, "servidor", |m| matches!(m, ServerMsg::GuildAdded(_))).await else {
        unreachable!()
    };
    let old_invite = g.invite.clone();
    send(&mut carla, ClientMsg::JoinGuild { invite: g.invite.clone() }).await;
    until(&mut carla, "Carla dentro", |m| matches!(m, ServerMsg::GuildAdded(_))).await;
    send(&mut beto, ClientMsg::JoinGuild { invite: g.invite.clone() }).await;
    until(&mut beto, "Beto dentro", |m| matches!(m, ServerMsg::GuildAdded(_))).await;

    send(&mut ana, ClientMsg::GuildRename { guild_id: g.id, name: "Los Panas".into() }).await;
    until(&mut carla, "renombrado", |m| matches!(m, ServerMsg::GuildUpdated(x) if x.name == "Los Panas")).await;
    send(&mut ana, ClientMsg::NewInvite { guild_id: g.id }).await;
    until(&mut carla, "invitación nueva", |m| matches!(m, ServerMsg::GuildUpdated(x) if x.invite != old_invite)).await;
    send(&mut carla, ClientMsg::GuildRename { guild_id: g.id, name: "Hackeado".into() }).await;
    until(&mut carla, "no es dueña", |m| matches!(m, ServerMsg::Error { code, .. } if code == "forbidden")).await;
    println!("✔ Renombrar e invitación nueva (solo el dueño)");

    let text_id = g.channels.iter().find(|c| c.name == "general").unwrap().id;
    send(&mut ana, ClientMsg::ChannelDelete { channel_id: text_id }).await;
    until(&mut ana, "último canal de texto", |m| matches!(m, ServerMsg::Error { code, .. } if code == "invalid")).await;
    let voice_id = g.channels.iter().find(|c| c.name == "Sala de voz").unwrap().id;
    send(&mut ana, ClientMsg::ChannelDelete { channel_id: voice_id }).await;
    until(&mut carla, "canal borrado", |m| matches!(m, ServerMsg::GuildUpdated(x) if !x.channels.iter().any(|c| c.id == voice_id)))
        .await;
    println!("✔ Borrar canales (siempre queda uno de texto)");

    send(&mut ana, ClientMsg::Kick { guild_id: g.id, user_id: carla_u.id }).await;
    until(&mut carla, "expulsada", |m| matches!(m, ServerMsg::GuildRemoved { guild_id, .. } if *guild_id == g.id)).await;
    until(&mut beto, "aviso de salida", |m| matches!(m, ServerMsg::MemberLeft { user_id, .. } if *user_id == carla_u.id))
        .await;
    send(&mut carla, ClientMsg::History { channel_id: text_id, before: None }).await;
    until(&mut carla, "sin acceso tras expulsión", |m| matches!(m, ServerMsg::Error { code, .. } if code == "forbidden"))
        .await;
    send(&mut beto, ClientMsg::LeaveGuild { guild_id: g.id }).await;
    until(&mut beto, "salió", |m| matches!(m, ServerMsg::GuildRemoved { .. })).await;
    println!("✔ Expulsar y salir de un servidor");

    send(&mut ana, ClientMsg::GuildDelete { guild_id: g.id }).await;
    until(&mut ana, "servidor borrado", |m| matches!(m, ServerMsg::GuildRemoved { guild_id, .. } if *guild_id == g.id)).await;
    println!("✔ Borrar el servidor");

    // ---- v0.5: archivos grandes, fijados, búsqueda, perfil, ícono, renombrar, vistas previas ----
    tokio::time::sleep(Duration::from_secs(4)).await;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let day = 24 * 3600 * 1000i64;
    let big = vec![7u8; 30 * 1024 * 1024];
    let (code, body) = upload(&host, &ana_tok, "video.mp4", &big).await;
    assert_eq!(code, 200, "{body}");
    let bigf: Attachment = serde_json::from_str(&body).unwrap();
    assert!((bigf.expires_at - now - 3 * day).abs() < 120_000, "grande: {}", bigf.expires_at - now);
    assert!((doc.expires_at - now - 30 * day).abs() < 120_000, "normal: {}", doc.expires_at - now);
    let (code, _, len) = http_get(&host, &format!("/files/{}", bigf.id)).await;
    assert_eq!((code, len), (200, big.len()));
    println!("✔ Archivo de 30 MB: dura 3 días en el servidor; los normales, 30 días");

    send(&mut beto, ClientMsg::Pin { message_id: first.id, on: true }).await;
    until(&mut ana, "fijado", |m| matches!(m, ServerMsg::MessageUpdated(x) if x.id == first.id && x.pinned)).await;
    send(&mut ana, ClientMsg::Pins { channel_id: dm.channel_id }).await;
    let ServerMsg::Pins { messages, .. } = until(&mut ana, "lista de fijados", |m| matches!(m, ServerMsg::Pins { .. })).await
    else {
        unreachable!()
    };
    assert_eq!(messages.len(), 1);
    println!("✔ Fijar mensajes");

    send(&mut ana, ClientMsg::Search { guild_id: None, channel_id: Some(dm.channel_id), query: "PRIVADO".into(), offset: 0, order: 0, tz: 0 }).await;
    let ServerMsg::SearchResults { messages, .. } =
        until(&mut ana, "resultados", |m| matches!(m, ServerMsg::SearchResults { .. })).await
    else {
        unreachable!()
    };
    assert!(messages.iter().any(|m| m.id == first.id));
    send(&mut ana, ClientMsg::Search { guild_id: None, channel_id: Some(dm.channel_id), query: "%_%".into(), offset: 0, order: 0, tz: 0 }).await;
    let ServerMsg::SearchResults { messages, .. } =
        until(&mut ana, "resultados con comodines", |m| matches!(m, ServerMsg::SearchResults { .. })).await
    else {
        unreachable!()
    };
    assert!(messages.is_empty(), "los % y _ se buscan como texto, no como comodines");
    // Sin tildes y con filtro: el primero está fijado
    send(&mut ana, ClientMsg::Search { guild_id: None, channel_id: Some(dm.channel_id), query: "prívádo fijado:sí".into(), offset: 0, order: 2, tz: -240 }).await;
    let ServerMsg::SearchResults { messages, total, .. } =
        until(&mut ana, "resultados con filtro", |m| matches!(m, ServerMsg::SearchResults { .. })).await
    else {
        unreachable!()
    };
    assert!(messages.iter().any(|m| m.id == first.id) && total as usize == messages.len());
    println!("✔ Buscar mensajes (sin distinguir mayúsculas)");

    send(&mut ana, ClientMsg::Profile { user_id: beto_u.id }).await;
    let ServerMsg::Profile { user, friend, created_at, .. } =
        until(&mut ana, "perfil", |m| matches!(m, ServerMsg::Profile { .. })).await
    else {
        unreachable!()
    };
    assert_eq!((user.id, friend), (beto_u.id, Some(FriendState::Friend)));
    assert!(created_at > 0);
    println!("✔ Ver el perfil de alguien");

    send(&mut ana, ClientMsg::CreateGuild { name: "Iconos".into(), template: String::new() }).await;
    let ServerMsg::GuildAdded(g2) = until(&mut ana, "servidor 2", |m| matches!(m, ServerMsg::GuildAdded(_))).await else {
        unreachable!()
    };
    send(&mut ana, ClientMsg::GuildIcon { guild_id: g2.id, icon: Some(img.id.clone()) }).await;
    until(&mut ana, "ícono", |m| matches!(m, ServerMsg::GuildUpdated(x) if x.icon.as_deref() == Some(img.id.as_str()))).await;
    let ch = g2.channels.iter().find(|c| c.name == "general").unwrap().id;
    send(&mut ana, ClientMsg::ChannelRename { channel_id: ch, name: "Charla General".into() }).await;
    until(&mut ana, "canal renombrado", |m| matches!(m, ServerMsg::GuildUpdated(x) if x.channels.iter().any(|c| c.name == "charla-general"))).await;
    println!("✔ Ícono del servidor y renombrar canales");

    let send_text = |t: &str| ClientMsg::Send { channel_id: dm.channel_id, content: t.into(), reply_to: None, attachment: None, attachments: vec![] };
    send(&mut ana, send_text("esto no debe abrirse: http://127.0.0.1:8721/health")).await;
    send(&mut ana, send_text("https://example.com")).await;
    let ServerMsg::MessageUpdated(prev) = until(&mut beto, "vista previa", |m| {
        matches!(m, ServerMsg::MessageUpdated(x) if x.embed.as_ref().is_some_and(|e| e.title.contains("Example")))
    })
    .await
    else {
        unreachable!()
    };
    println!("✔ Vista previa de enlaces: «{}»", prev.embed.unwrap().title);
    send(&mut ana, ClientMsg::History { channel_id: dm.channel_id, before: None }).await;
    let ServerMsg::History { messages, .. } = until(&mut ana, "historial", |m| matches!(m, ServerMsg::History { .. })).await
    else {
        unreachable!()
    };
    let internal = messages.iter().find(|m| m.content.contains("127.0.0.1")).unwrap();
    assert!(internal.embed.is_none(), "¡el servidor visitó una dirección interna!");
    println!("✔ El servidor no visita direcciones internas (protección SSRF)");

    // Eliminar amigo
    send(&mut beto, ClientMsg::FriendRemove { user_id: ana_u.id }).await;
    until(&mut ana, "ya no son amigos", |m| matches!(m, ServerMsg::FriendRemoved { user_id } if *user_id == beto_u.id)).await;
    println!("✔ Eliminar amigo");

    // Al reconectar llega todo: amigos y privados
    let (mut again, _) = connect_async_with_config(format!("ws://{host}/ws"), None, true).await.unwrap();
    send(&mut again, ClientMsg::Resume { token: ana_tok, device: String::new() }).await;
    let ServerMsg::Ready { dms, user, .. } = until(&mut again, "Ready", |m| matches!(m, ServerMsg::Ready { .. })).await else {
        unreachable!()
    };
    assert!(dms.iter().any(|d| d.channel_id == dm.channel_id && d.user.id == beto_u.id));
    assert_eq!(user.avatar.as_deref(), Some(img.id.as_str()));
    println!("✔ Al volver a entrar aparecen tus privados y tu foto");

    println!("\nSOCIAL: TODO BIEN ✅");
}
