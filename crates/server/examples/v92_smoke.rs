//! Prueba de no leídos guardados y avisos de llamada (v0.9.2) contra un servidor local:
//!   v92_smoke 127.0.0.1:8721

use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async_with_config, tungstenite::Message};
use trokiu_proto::{ClientMsg, FriendState, Id, ServerMsg, User};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn send(ws: &mut Ws, m: ClientMsg) {
    ws.send(Message::Text(serde_json::to_string(&m).unwrap().into())).await.unwrap();
    tokio::time::sleep(Duration::from_millis(220)).await;
}

async fn until(ws: &mut Ws, what: &str, f: impl Fn(&ServerMsg) -> bool) -> ServerMsg {
    let end = Instant::now() + Duration::from_secs(8);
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

async fn connect(host: &str) -> Ws {
    connect_async_with_config(format!("ws://{host}/ws"), None, true).await.unwrap().0
}

async fn account(host: &str, name: &str) -> (Ws, User, String) {
    let mut ws = connect(host).await;
    send(&mut ws, ClientMsg::Register { username: name.into(), password: "clave-segura-123".into(), device: String::new() }).await;
    match until(&mut ws, "Ready", |m| matches!(m, ServerMsg::Ready { .. })).await {
        ServerMsg::Ready { user, token, .. } => (ws, user, token),
        _ => unreachable!(),
    }
}

/// Vuelve a entrar con la sesión y devuelve los no leídos de ese canal (cantidad, menciones).
async fn unread_after_resume(host: &str, token: &str, channel: Id) -> (Ws, u32, u32) {
    let mut ws = connect(host).await;
    send(&mut ws, ClientMsg::Resume { token: token.into(), device: String::new() }).await;
    let ServerMsg::Ready { unread, .. } = until(&mut ws, "Ready", |m| matches!(m, ServerMsg::Ready { .. })).await else {
        unreachable!()
    };
    let u = unread.iter().find(|u| u.channel_id == channel).copied().unwrap_or_default();
    (ws, u.count, u.mentions)
}

fn text(channel_id: Id, content: &str) -> ClientMsg {
    ClientMsg::Send { channel_id, content: content.into(), reply_to: None, attachment: None, attachments: vec![] }
}

fn is_call(m: &ServerMsg, check: impl Fn(&trokiu_proto::CallInfo) -> bool) -> bool {
    match m {
        ServerMsg::Message(x) | ServerMsg::MessageUpdated(x) => x.call.as_ref().is_some_and(check),
        _ => false,
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let host = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:8721".into());
    let tag = std::process::id() % 100000;
    let (mut ana, ana_u, _) = account(&host, &format!("rana{tag}")).await;
    let beto_name = format!("rbeto{tag}");
    let (mut beto, beto_u, beto_tok) = account(&host, &beto_name).await;

    send(&mut ana, ClientMsg::FriendRequest { username: beto_name.clone() }).await;
    until(&mut beto, "solicitud", |m| matches!(m, ServerMsg::FriendUpdate(f) if f.state == FriendState::Incoming)).await;
    send(&mut beto, ClientMsg::FriendAccept { user_id: ana_u.id }).await;
    until(&mut ana, "amigos", |m| matches!(m, ServerMsg::FriendUpdate(f) if f.state == FriendState::Friend)).await;
    send(&mut ana, ClientMsg::OpenDm { user_id: beto_u.id }).await;
    let ServerMsg::DmOpened(dm) = until(&mut ana, "privado", |m| matches!(m, ServerMsg::DmOpened(_))).await else { unreachable!() };
    let ch = dm.channel_id;

    // ---- no leídos guardados en el servidor ----
    drop(beto);
    tokio::time::sleep(Duration::from_millis(300)).await;
    send(&mut ana, text(ch, "hola")).await;
    send(&mut ana, text(ch, "¿estás?")).await;
    send(&mut ana, text(ch, &format!("oye @{beto_name}"))).await;
    let (mut beto, n, mentions) = unread_after_resume(&host, &beto_tok, ch).await;
    assert_eq!((n, mentions), (3, 1), "Beto debería ver 3 sin leer (1 mención)");
    println!("✔ Los mensajes que llegan con la app cerrada salen como no leídos (3, con 1 mención)");

    // Leer en un dispositivo avisa a los demás
    let (mut beto2, _, _) = unread_after_resume(&host, &beto_tok, ch).await;
    send(&mut beto, ClientMsg::MarkRead { channel_id: ch }).await;
    until(&mut beto2, "leído en el otro", |m| matches!(m, ServerMsg::ReadAck { channel_id } if *channel_id == ch)).await;
    drop(beto2);
    let (beto3, n, _) = unread_after_resume(&host, &beto_tok, ch).await;
    assert_eq!(n, 0, "después de leer no queda nada");
    drop(beto3);
    // Lo que escribes tú no cuenta, y responder marca lo anterior como leído
    send(&mut ana, text(ch, "uno más")).await;
    send(&mut beto, text(ch, "ya te leí")).await;
    let (beto4, n, _) = unread_after_resume(&host, &beto_tok, ch).await;
    assert_eq!(n, 0, "responder deja todo leído");
    drop(beto4);
    println!("✔ Marcar leído se guarda, llega a tus otros dispositivos y responder también cuenta");

    // ---- aviso de llamada contestada ----
    send(&mut ana, ClientMsg::VoiceJoin { channel_id: ch }).await;
    let start = until(&mut beto, "aviso de llamada", |m| is_call(m, |c| c.started_by == ana_u.id && c.ended_at.is_none())).await;
    until(&mut beto, "le suena", |m| matches!(m, ServerMsg::CallRing { .. })).await;
    let ServerMsg::Message(call_msg) = start else { panic!("el aviso debe llegar como mensaje nuevo") };
    send(&mut beto, ClientMsg::VoiceJoin { channel_id: ch }).await;
    until(&mut ana, "Beto contestó", |m| is_call(m, |c| c.joined.len() == 2 && c.ended_at.is_none())).await;
    send(&mut ana, ClientMsg::VoiceLeave).await;
    send(&mut beto, ClientMsg::VoiceLeave).await;
    let end = until(&mut ana, "llamada terminada", |m| is_call(m, |c| c.ended_at.is_some())).await;
    let ServerMsg::MessageUpdated(m) = end else { unreachable!() };
    assert_eq!(m.id, call_msg.id);
    assert!(!m.call.unwrap().missed(), "una llamada contestada no es perdida");
    println!("✔ Llamada contestada: aviso en el chat con quién entró y cuándo terminó");

    // ---- llamada perdida ----
    send(&mut ana, ClientMsg::VoiceJoin { channel_id: ch }).await;
    until(&mut beto, "nueva llamada", |m| is_call(m, |c| c.ended_at.is_none() && c.joined.len() == 1)).await;
    send(&mut beto, ClientMsg::CallDecline { channel_id: ch }).await;
    until(&mut ana, "no puede contestar", |m| matches!(m, ServerMsg::CallDeclined { .. })).await;
    send(&mut ana, ClientMsg::VoiceLeave).await;
    let ServerMsg::MessageUpdated(m) = until(&mut beto, "perdida", |m| is_call(m, |c| c.ended_at.is_some())).await else {
        unreachable!()
    };
    assert!(m.call.as_ref().unwrap().missed(), "nadie contestó: perdida");
    let (beto5, n, _) = unread_after_resume(&host, &beto_tok, ch).await;
    assert!(n >= 1, "la llamada perdida cuenta como no leído");
    drop(beto5);
    println!("✔ Llamada perdida: queda marcada y cuenta como no leído para quien no contestó");

    println!("V0.9.2: TODO BIEN ✅");
}
