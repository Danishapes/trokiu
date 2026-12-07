//! Prueba de las plantillas de servidor (v0.9.5) contra un servidor local:
//!   v95_smoke 127.0.0.1:8721

use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async_with_config, tungstenite::Message};
use trokiu_proto::{ChannelKind, ClientMsg, Guild, ServerMsg};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn send(ws: &mut Ws, m: ClientMsg) {
    ws.send(Message::Text(serde_json::to_string(&m).unwrap().into())).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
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

async fn guild(ws: &mut Ws, name: &str, template: &str) -> Guild {
    send(ws, ClientMsg::CreateGuild { name: name.into(), template: template.into() }).await;
    match until(ws, "servidor", |m| matches!(m, ServerMsg::GuildAdded(_))).await {
        ServerMsg::GuildAdded(g) => g,
        _ => unreachable!(),
    }
}

fn counts(g: &Guild) -> (usize, usize, usize) {
    let text = g.channels.iter().filter(|c| c.kind == ChannelKind::Text).count();
    let voice = g.channels.iter().filter(|c| c.kind == ChannelKind::Voice).count();
    (g.categories.len(), text, voice)
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let host = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:8721".into());
    let tag = std::process::id() % 100000;
    let mut ws = connect_async_with_config(format!("ws://{host}/ws"), None, true).await.unwrap().0;
    let reg = ClientMsg::Register { username: format!("plant{tag}"), password: "clave-segura-123".into(), device: "Prueba · PC".into() };
    send(&mut ws, reg).await;
    until(&mut ws, "Ready", |m| matches!(m, ServerMsg::Ready { .. })).await;

    // Sin plantilla: lo de siempre
    let g = guild(&mut ws, "Vacío", "").await;
    assert_eq!(counts(&g), (2, 1, 1), "servidor vacío");
    assert!(g.channels.iter().any(|c| c.name == "general"));

    // Cada plantilla trae sus categorías y canales, cada canal en su categoría
    for t in trokiu_proto::TEMPLATES.iter().filter(|t| !t.key.is_empty()) {
        let g = guild(&mut ws, t.name, t.key).await;
        let want_voice = t.categories.iter().flat_map(|(_, c)| c.iter()).filter(|(_, k)| *k == ChannelKind::Voice).count();
        let want_all = t.categories.iter().map(|(_, c)| c.len()).sum::<usize>();
        assert_eq!(counts(&g), (t.categories.len(), want_all - want_voice, want_voice), "plantilla {}", t.name);
        assert!(g.channels.iter().all(|c| c.parent_id.is_some()), "{}: canal sin categoría", t.name);
    }
    println!("✔ Plantillas: Juegos, Amigos, Estudio, Club, Creadores y Comunidad crean sus canales");

    // Una plantilla que no existe crea el servidor vacío (no falla)
    let g = guild(&mut ws, "Raro", "no-existe").await;
    assert_eq!(counts(&g), (2, 1, 1));
    println!("V0.9.5: TODO BIEN ✅");
}
