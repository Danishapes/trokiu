//! Red: un hilo propio con un runtime tokio de un solo hilo (mínima RAM).
//! Habla con la interfaz solo mediante mensajes, nunca la bloquea.

use std::{
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use futures_util::{Sink, SinkExt, StreamExt};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_tungstenite::{connect_async_with_config, tungstenite::Message};
use trokiu_proto::{ClientMsg, ServerMsg};

/// Paquetes binarios (voz y video) esperando a salir por el WebSocket. El video
/// mira esto para no amontonar imágenes cuando la subida no da (eso era atraso).
pub static BIN_QUEUE: AtomicUsize = AtomicUsize::new(0);

/// Un paquete binario para el WebSocket (y lo cuenta en [`BIN_QUEUE`]).
pub fn bin(b: Vec<u8>) -> Cmd {
    BIN_QUEUE.fetch_add(1, Ordering::Relaxed);
    Cmd::SendBinary(b)
}

pub enum Cmd {
    Connect { url: String, first: ClientMsg },
    Send(ClientMsg),
    /// Paquete de voz por el WebSocket (respaldo cuando no hay UDP).
    SendBinary(Vec<u8>),
    Disconnect,
}

pub enum Event {
    Server(ServerMsg),
    Reconnecting,
    Failed(String),
}

/// `on_voice` recibe los paquetes de voz que llegan por el WebSocket (van directo
/// al motor de voz, sin pasar por la interfaz).
pub fn spawn(
    rx: UnboundedReceiver<Cmd>,
    emit: impl Fn(Event) + Send + 'static,
    on_voice: impl Fn(Vec<u8>) + Send + 'static,
) {
    std::thread::Builder::new()
        .name("trokiu-net".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("no se pudo iniciar tokio");
            rt.block_on(run(rx, emit, on_voice));
        })
        .expect("no se pudo crear el hilo de red");
}

enum End {
    /// Cerrada a propósito (salir de la cuenta o login fallido).
    Closed,
    /// Se cayó: hay que reconectar.
    Lost,
}

async fn run(mut rx: UnboundedReceiver<Cmd>, emit: impl Fn(Event), on_voice: impl Fn(Vec<u8>)) {
    let mut pending: Option<(String, ClientMsg)> = None;
    let mut token: Option<String> = None;
    let mut backoff = 1u64;

    loop {
        let (url, first) = match pending.take() {
            Some(p) => p,
            None => loop {
                match rx.recv().await {
                    Some(Cmd::Connect { url, first }) => break (url, first),
                    Some(_) => {}
                    None => return,
                }
            },
        };

        match session(&url, first, &mut rx, &emit, &on_voice, &mut token, &mut backoff).await {
            End::Closed => token = None,
            End::Lost => {
                let Some(t) = token.clone() else {
                    emit(Event::Failed("Se perdió la conexión con el servidor".into()));
                    continue;
                };
                emit(Event::Reconnecting);
                let wait = tokio::time::sleep(Duration::from_secs(backoff));
                tokio::pin!(wait);
                backoff = (backoff * 2).min(30);
                let mut next = Some((url, ClientMsg::Resume { token: t, device: device_name() }));
                loop {
                    tokio::select! {
                        _ = &mut wait => break,
                        cmd = rx.recv() => match cmd {
                            Some(Cmd::Disconnect) => { token = None; next = None; break }
                            Some(Cmd::Connect { url, first }) => { token = None; next = Some((url, first)); break }
                            Some(Cmd::Send(_) | Cmd::SendBinary(_)) => {}
                            None => return,
                        }
                    }
                }
                pending = next;
            }
        }
    }
}

async fn send<S>(sink: &mut S, m: &ClientMsg) -> Result<(), ()>
where
    S: Sink<Message> + Unpin,
{
    let json = serde_json::to_string(m).map_err(|_| ())?;
    sink.send(Message::Text(json.into())).await.map_err(|_| ())
}

async fn session(
    url: &str,
    first: ClientMsg,
    rx: &mut UnboundedReceiver<Cmd>,
    emit: &impl Fn(Event),
    on_voice: &impl Fn(Vec<u8>),
    token: &mut Option<String>,
    backoff: &mut u64,
) -> End {
    let connect = connect_async_with_config(url, None, true); // true = sin Nagle
    let ws = match tokio::time::timeout(Duration::from_secs(10), connect).await {
        Ok(Ok((ws, _))) => ws,
        Ok(Err(e)) if token.is_none() => {
            emit(Event::Failed(format!("No se pudo conectar: {e}")));
            return End::Closed;
        }
        Err(_) if token.is_none() => {
            emit(Event::Failed("El servidor no respondió a tiempo".into()));
            return End::Closed;
        }
        _ => return End::Lost,
    };
    let (mut sink, mut stream) = ws.split();
    BIN_QUEUE.store(0, Ordering::Relaxed);
    if send(&mut sink, &first).await.is_err() {
        return End::Lost;
    }

    let mut authed = false;
    let mut ping = tokio::time::interval(Duration::from_secs(25));
    ping.tick().await;

    loop {
        tokio::select! {
            cmd = rx.recv() => match cmd {
                Some(Cmd::Send(m)) => if send(&mut sink, &m).await.is_err() { return End::Lost },
                Some(Cmd::SendBinary(b)) => {
                    let r = sink.send(Message::Binary(b.into())).await;
                    // Solo esta tarea resta (y pone a 0 al reconectar): no puede bajar de 0
                    if BIN_QUEUE.load(Ordering::Relaxed) > 0 { BIN_QUEUE.fetch_sub(1, Ordering::Relaxed); }
                    if r.is_err() { return End::Lost }
                }
                Some(Cmd::Disconnect) | None => {
                    let _ = sink.close().await;
                    return End::Closed;
                }
                Some(Cmd::Connect { .. }) => {}
            },
            msg = stream.next() => match msg {
                Some(Ok(Message::Text(t))) => {
                    let Ok(m) = serde_json::from_str::<ServerMsg>(t.as_str()) else { continue };
                    let auth_error = !authed && matches!(m, ServerMsg::Error { .. });
                    if let ServerMsg::Ready { token: t, .. } = &m {
                        *token = Some(t.clone());
                        authed = true;
                        *backoff = 1;
                    }
                    emit(Event::Server(m));
                    if auth_error {
                        let _ = sink.close().await;
                        return End::Closed;
                    }
                }
                Some(Ok(Message::Binary(b))) => on_voice(b.to_vec()),
                Some(Ok(_)) => {}
                Some(Err(_)) | None => return End::Lost,
            },
            _ = ping.tick() => if send(&mut sink, &ClientMsg::Ping).await.is_err() { return End::Lost },
        }
    }
}

/// Nombre de este dispositivo para la lista de "Dispositivos": "Windows · NOMBRE-PC".
pub fn device_name() -> String {
    let os = if cfg!(windows) { "Windows" } else if cfg!(target_os = "macos") { "macOS" } else { "Linux" };
    let host = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_default();
    if host.is_empty() { os.to_string() } else { format!("{os} · {host}") }
}
