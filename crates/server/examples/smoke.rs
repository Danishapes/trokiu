//! Prueba de punta a punta contra un servidor encendido:
//!   cargo run --release -p trokiu-server --example smoke -- ws://127.0.0.1:8720/ws
//! Dos usuarios: Ana crea un servidor, Beto se une con el código y chatean.

use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async_with_config, tungstenite::Message};
use trokiu_proto::{ChannelKind, ClientMsg, ServerMsg};

type Ws = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

async fn send(ws: &mut Ws, m: ClientMsg) {
    ws.send(Message::Text(serde_json::to_string(&m).unwrap().into())).await.unwrap();
}

async fn recv(ws: &mut Ws) -> ServerMsg {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("el servidor no respondió en 5 s")
            .expect("conexión cerrada")
            .unwrap();
        if let Message::Text(t) = msg {
            let m: ServerMsg = serde_json::from_str(t.as_str()).unwrap();
            // Ajustes propios que llegan al entrar (v0.9.4; Synced desde 0.9.14)
            if !matches!(m, ServerMsg::MyPrivacy(_) | ServerMsg::MyProfile(_) | ServerMsg::Synced { .. }) {
                return m;
            }
        }
    }
}

async fn account(url: &str, name: &str) -> (Ws, ServerMsg) {
    let (mut ws, _) = connect_async_with_config(url, None, true).await.expect("no conecta");
    send(&mut ws, ClientMsg::Register { username: name.into(), password: "clave-segura-123".into(), device: String::new() }).await;
    let r = recv(&mut ws).await;
    (ws, r)
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let url = std::env::args().nth(1).unwrap_or_else(|| "ws://127.0.0.1:8720/ws".into());

    // Modo "probe": solo comprueba que el WebSocket responde, sin crear nada en la base.
    if std::env::args().nth(2).as_deref() == Some("probe") {
        let t = Instant::now();
        let (mut ws, _) = connect_async_with_config(&url, None, true).await.expect("no conecta");
        send(&mut ws, ClientMsg::Resume { token: "prueba-invalida".into(), device: String::new() }).await;
        let r = recv(&mut ws).await;
        assert!(matches!(r, ServerMsg::Error { ref code, .. } if code == "bad_token"), "respuesta rara: {r:?}");
        println!("✔ {url} responde ({:.0} ms con TLS incluido)", t.elapsed().as_secs_f64() * 1000.0);
        return;
    }

    let tag = std::process::id() % 100000;
    let (ana_name, beto_name) = (format!("ana{tag}"), format!("beto{tag}"));

    let (mut ana, r) = account(&url, &ana_name).await;
    let ServerMsg::Ready { token: ana_token, .. } = r else { panic!("registro de Ana falló: {r:?}") };
    println!("✔ Ana registrada");

    // Contraseña mala → error y no entra
    let (mut bad, _) = connect_async_with_config(&url, None, true).await.unwrap();
    send(&mut bad, ClientMsg::Login { username: ana_name.clone(), password: "mala".into(), totp: None, device: String::new() }).await;
    assert!(matches!(recv(&mut bad).await, ServerMsg::Error { .. }));
    println!("✔ Contraseña incorrecta rechazada");

    // Nombre repetido
    let (_, r) = account(&url, &ana_name).await;
    assert!(matches!(r, ServerMsg::Error { ref code, .. } if code == "taken"));
    println!("✔ Usuario repetido rechazado");

    send(&mut ana, ClientMsg::CreateGuild { name: "Los Panas".into(), template: String::new() }).await;
    let ServerMsg::GuildAdded(guild) = recv(&mut ana).await else { panic!("no creó el servidor") };
    let general = guild.channels[0].id;
    println!("✔ Servidor creado con #{} · invitación {}", guild.channels[0].name, guild.invite);

    let (mut beto, r) = account(&url, &beto_name).await;
    assert!(matches!(r, ServerMsg::Ready { .. }));
    // Beto aún no es miembro: no puede escribir
    send(&mut beto, ClientMsg::Send { channel_id: general, content: "colado".into(), reply_to: None, attachment: None, attachments: vec![] }).await;
    assert!(matches!(recv(&mut beto).await, ServerMsg::Error { ref code, .. } if code == "forbidden"));
    println!("✔ Sin invitación no se puede escribir");

    send(&mut beto, ClientMsg::JoinGuild { invite: guild.invite.clone() }).await;
    assert!(matches!(recv(&mut beto).await, ServerMsg::GuildAdded(_)));
    assert!(matches!(recv(&mut ana).await, ServerMsg::MemberJoined { .. }));
    println!("✔ Beto se unió y Ana recibió el aviso");

    // Mensaje en tiempo real, medido
    let t = Instant::now();
    send(&mut ana, ClientMsg::Send { channel_id: general, content: "¡Epa Beto!".into(), reply_to: None, attachment: None, attachments: vec![] }).await;
    let ServerMsg::Message(m) = recv(&mut beto).await else { panic!("Beto no recibió el mensaje") };
    let latency = t.elapsed();
    assert_eq!(m.content, "¡Epa Beto!");
    assert!(matches!(recv(&mut ana).await, ServerMsg::Message(_)));
    println!("✔ Mensaje entregado en tiempo real ({:.2} ms)", latency.as_secs_f64() * 1000.0);

    // Lista de miembros con presencia
    send(&mut ana, ClientMsg::Members { guild_id: guild.id }).await;
    let ServerMsg::Members { members, .. } = recv(&mut ana).await else { panic!("sin lista de miembros") };
    assert_eq!(members.len(), 2);
    assert!(members.iter().all(|m| m.online));
    println!("✔ Lista de miembros: 2 en línea");

    // "Está escribiendo…"
    send(&mut beto, ClientMsg::Typing { channel_id: general }).await;
    let ServerMsg::Typing { user, .. } = recv(&mut ana).await else { panic!("no llegó el aviso de escritura") };
    assert_eq!(user.username, beto_name);
    println!("✔ Ana ve que Beto está escribiendo");

    // Borrar: Beto no puede borrar lo de Ana; Ana sí
    send(&mut beto, ClientMsg::DeleteMessage { message_id: m.id }).await;
    assert!(matches!(recv(&mut beto).await, ServerMsg::Error { ref code, .. } if code == "forbidden"));
    send(&mut ana, ClientMsg::DeleteMessage { message_id: m.id }).await;
    assert!(matches!(recv(&mut ana).await, ServerMsg::MessageDeleted { message_id, .. } if message_id == m.id));
    assert!(matches!(recv(&mut beto).await, ServerMsg::MessageDeleted { .. }));
    println!("✔ Borrar mensajes: solo el autor o el dueño");

    // Solo el dueño crea canales
    send(&mut beto, ClientMsg::CreateChannel { guild_id: guild.id, name: "hack".into(), kind: ChannelKind::Text, parent_id: None }).await;
    assert!(matches!(recv(&mut beto).await, ServerMsg::Error { ref code, .. } if code == "forbidden"));
    send(&mut ana, ClientMsg::CreateChannel { guild_id: guild.id, name: "Memes del Barrio".into(), kind: ChannelKind::Text, parent_id: None }).await;
    let ServerMsg::GuildUpdated(g) = recv(&mut ana).await else { panic!() };
    let c = g.channels.iter().find(|c| c.name == "memes-del-barrio").expect("canal nuevo").clone();
    assert!(matches!(recv(&mut beto).await, ServerMsg::GuildUpdated(g) if g.channels.iter().any(|x| x.id == c.id)));
    println!("✔ Canal #{} creado y visto por todos", c.name);

    // Historial con páginas
    for i in 0..60 {
        send(&mut beto, ClientMsg::Send { channel_id: c.id, content: format!("mensaje {i}"), reply_to: None, attachment: None, attachments: vec![] }).await;
        tokio::time::sleep(Duration::from_millis(340)).await; // respeta el anti-spam
    }
    while let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(300), ana.next()).await {}
    send(&mut ana, ClientMsg::History { channel_id: c.id, before: None }).await;
    let ServerMsg::History { messages, .. } = recv(&mut ana).await else { panic!() };
    assert_eq!(messages.len(), 50);
    assert_eq!(messages.last().unwrap().content, "mensaje 59");
    send(&mut ana, ClientMsg::History { channel_id: c.id, before: Some(messages[0].id) }).await;
    let ServerMsg::History { messages: older, .. } = recv(&mut ana).await else { panic!() };
    assert_eq!(older.len(), 10);
    assert_eq!(older[0].content, "mensaje 0");
    println!("✔ Historial: 50 + 10 mensajes en orden");

    // Anti-spam
    while let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(300), beto.next()).await {}
    let mut limited = false;
    for i in 0..40 {
        send(&mut beto, ClientMsg::Send { channel_id: c.id, content: format!("spam {i}"), reply_to: None, attachment: None, attachments: vec![] }).await;
    }
    for _ in 0..40 {
        if let ServerMsg::Error { code, .. } = recv(&mut beto).await {
            if code == "slow_down" {
                limited = true;
                break;
            }
        }
    }
    assert!(limited);
    println!("✔ Anti-spam activo");

    // Volver a entrar con el token guardado
    let (mut again, _) = connect_async_with_config(&url, None, true).await.unwrap();
    send(&mut again, ClientMsg::Resume { token: ana_token, device: String::new() }).await;
    let ServerMsg::Ready { guilds, .. } = recv(&mut again).await else { panic!() };
    assert_eq!(guilds[0].channels.len(), 3); // general + sala de voz + memes
    println!("✔ Sesión recuperada sin contraseña");

    // Beto se va → Ana lo ve desconectado
    while let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(300), ana.next()).await {}
    beto.close(None).await.unwrap();
    let saw_offline = loop {
        match recv(&mut ana).await {
            ServerMsg::Presence { online: false, .. } => break true,
            _ => continue,
        }
    };
    assert!(saw_offline);
    println!("✔ Presencia: Ana ve que Beto se desconectó");

    println!("\nTODO BIEN ✅");
}
