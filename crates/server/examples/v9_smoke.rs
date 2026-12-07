//! Prueba de cuenta y seguridad (v0.9) contra un servidor local:
//!   v9_smoke 127.0.0.1:8721
//! Verificación en 2 pasos, cambiar contraseña y usuario, cerrar otras sesiones,
//! bloquear y la versión publicada para las actualizaciones.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use hmac::{Hmac, Mac};
use sha1::Sha1;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async_with_config, tungstenite::Message};
use trokiu_proto::{ClientMsg, FriendState, ServerMsg};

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

fn err(code: &'static str) -> impl Fn(&ServerMsg) -> bool {
    move |m| matches!(m, ServerMsg::Error { code: c, .. } if c == code)
}

async fn connect(host: &str) -> Ws {
    connect_async_with_config(format!("ws://{host}/ws"), None, true).await.unwrap().0
}

async fn account(host: &str, name: &str) -> (Ws, trokiu_proto::User) {
    let mut ws = connect(host).await;
    send(&mut ws, ClientMsg::Register { username: name.into(), password: "clave-segura-123".into(), device: String::new() }).await;
    match until(&mut ws, "Ready", |m| matches!(m, ServerMsg::Ready { .. })).await {
        ServerMsg::Ready { user, .. } => (ws, user),
        _ => unreachable!(),
    }
}

/// Código TOTP como lo calcularía Google Authenticator.
fn code_now(secret_b32: &str) -> String {
    const B32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let (mut buf, mut bits, mut key) = (0u32, 0, Vec::new());
    for c in secret_b32.chars() {
        buf = (buf << 5) | B32.iter().position(|&x| x as char == c).unwrap() as u32;
        bits += 5;
        if bits >= 8 {
            key.push((buf >> (bits - 8)) as u8);
            bits -= 8;
        }
    }
    let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() / 30;
    let mut mac = Hmac::<Sha1>::new_from_slice(&key).unwrap();
    mac.update(&t.to_be_bytes());
    let r = mac.finalize().into_bytes();
    let off = (r[19] & 0xf) as usize;
    let n = ((r[off] as u32 & 0x7f) << 24) | ((r[off + 1] as u32) << 16) | ((r[off + 2] as u32) << 8) | r[off + 3] as u32;
    format!("{:06}", n % 1_000_000)
}

async fn http_get(host: &str, path: &str) -> (u16, String) {
    let mut s = TcpStream::connect(host).await.unwrap();
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
    let mut resp = Vec::new();
    s.read_to_end(&mut resp).await.unwrap();
    let text = String::from_utf8_lossy(&resp).to_string();
    let code = text.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    (code, text.split("\r\n\r\n").nth(1).unwrap_or("").to_string())
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let host = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:8721".into());
    let tag = std::process::id() % 100000;
    let ana_name = format!("sana{tag}");
    let (mut ana, ana_u) = account(&host, &ana_name).await;

    // ---- verificación en 2 pasos ----
    send(&mut ana, ClientMsg::TotpSetup).await;
    let ServerMsg::TotpSecret { secret, uri } = until(&mut ana, "secreto", |m| matches!(m, ServerMsg::TotpSecret { .. })).await else {
        unreachable!()
    };
    assert!(uri.starts_with("otpauth://totp/Trokiu:") && uri.contains(&secret));
    send(&mut ana, ClientMsg::TotpEnable { code: "000000".into() }).await;
    until(&mut ana, "código malo", err("totp_bad")).await;
    send(&mut ana, ClientMsg::TotpEnable { code: code_now(&secret) }).await;
    until(&mut ana, "activada", |m| matches!(m, ServerMsg::Account { totp: true, .. })).await;
    let mut other = connect(&host).await;
    send(&mut other, ClientMsg::Login { username: ana_name.clone(), password: "clave-segura-123".into(), totp: None, device: String::new() }).await;
    until(&mut other, "pide el código", err("totp_required")).await;
    send(&mut other, ClientMsg::Login { username: ana_name.clone(), password: "clave-segura-123".into(), totp: Some("123456".into()), device: String::new() }).await;
    until(&mut other, "código incorrecto", err("totp_bad")).await;
    send(&mut other, ClientMsg::Login { username: ana_name.clone(), password: "clave-segura-123".into(), totp: Some(code_now(&secret)), device: String::new() }).await;
    until(&mut other, "entra con el código", |m| matches!(m, ServerMsg::Ready { totp: true, .. })).await;
    println!("✔ Verificación en 2 pasos: activar con código y pedirlo al iniciar sesión");

    // ---- cambiar contraseña (cierra las demás sesiones) ----
    send(&mut ana, ClientMsg::ChangePassword { old: "mala-clave-123".into(), new: "otra-clave-456".into() }).await;
    until(&mut ana, "contraseña actual mala", err("bad_password")).await;
    send(&mut ana, ClientMsg::ChangePassword { old: "clave-segura-123".into(), new: "otra-clave-456".into() }).await;
    until(&mut ana, "cambiada", |m| matches!(m, ServerMsg::Info { .. })).await;
    let closed = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match other.next().await {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => return true,
                _ => {}
            }
        }
    })
    .await
    .unwrap_or(false);
    assert!(closed, "la otra sesión se cerró");
    println!("✔ Cambiar contraseña cierra la sesión en los demás dispositivos");

    send(&mut ana, ClientMsg::TotpDisable { code: code_now(&secret) }).await;
    until(&mut ana, "desactivada", |m| matches!(m, ServerMsg::Account { totp: false, .. })).await;
    let new_name = format!("sanita{tag}");
    send(&mut ana, ClientMsg::ChangeUsername { username: new_name.clone(), password: "otra-clave-456".into() }).await;
    until(&mut ana, "nombre nuevo", |m| matches!(m, ServerMsg::UserUpdated(u) if u.username == new_name)).await;
    let mut again = connect(&host).await;
    send(&mut again, ClientMsg::Login { username: new_name.clone(), password: "otra-clave-456".into(), totp: None, device: String::new() }).await;
    until(&mut again, "entra con el nombre nuevo", |m| matches!(m, ServerMsg::Ready { .. })).await;
    send(&mut ana, ClientMsg::LogoutOthers).await;
    until(&mut ana, "cerrar las demás", |m| matches!(m, ServerMsg::Info { .. })).await;
    println!("✔ Cambiar el nombre de usuario y cerrar las demás sesiones");

    // ---- bloquear ----
    let (mut beto, beto_u) = account(&host, &format!("sbeto{tag}")).await;
    send(&mut beto, ClientMsg::FriendRequest { username: new_name.clone() }).await;
    until(&mut ana, "solicitud", |m| matches!(m, ServerMsg::FriendUpdate(f) if f.state == FriendState::Incoming)).await;
    send(&mut ana, ClientMsg::FriendAccept { user_id: beto_u.id }).await;
    until(&mut beto, "amigos", |m| matches!(m, ServerMsg::FriendUpdate(f) if f.state == FriendState::Friend)).await;
    send(&mut ana, ClientMsg::Block { user_id: beto_u.id, on: true }).await;
    until(&mut ana, "lista de bloqueados", |m| matches!(m, ServerMsg::Account { blocked, .. } if blocked.iter().any(|u| u.id == beto_u.id))).await;
    until(&mut beto, "ya no son amigos", |m| matches!(m, ServerMsg::FriendRemoved { user_id } if *user_id == ana_u.id)).await;
    send(&mut beto, ClientMsg::OpenDm { user_id: ana_u.id }).await;
    until(&mut beto, "no puede escribirle", err("forbidden")).await;
    send(&mut beto, ClientMsg::FriendRequest { username: new_name.clone() }).await;
    until(&mut beto, "ni mandarle solicitud", err("forbidden")).await;
    send(&mut ana, ClientMsg::Block { user_id: beto_u.id, on: false }).await;
    until(&mut ana, "desbloqueado", |m| matches!(m, ServerMsg::Account { blocked, .. } if blocked.is_empty())).await;
    send(&mut beto, ClientMsg::OpenDm { user_id: ana_u.id }).await;
    // Ya no son amigos ni comparten servidor: el privado sigue cerrado, pero por otra razón
    until(&mut beto, "sin bloqueo", |m| matches!(m, ServerMsg::Error { message, .. } if !message.contains("bloque") && !message.contains("esta persona"))).await;
    println!("✔ Bloquear: corta la amistad, los privados y las solicitudes; y desbloquear");

    // ---- actualizaciones ----
    let (code, body) = http_get(&host, "/api/version").await;
    assert_eq!(code, 200, "versión publicada: {body}");
    assert!(body.contains("\"version\":\"9.9.9\""), "{body}");
    let (code, _) = http_get(&host, "/download/TrokiuSetup.exe").await;
    assert_eq!(code, 200);
    println!("✔ Versión publicada y descarga del instalador (para actualizarse solo)");

    println!("V0.9: TODO BIEN ✅");
}
