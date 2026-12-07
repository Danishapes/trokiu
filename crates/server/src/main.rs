mod account;
mod call_log;
mod admin;
mod db;
mod guild;
mod groups;
mod files;
mod hub;
mod release;
mod unfurl;
mod voice;
mod ws;

use std::{env, path::PathBuf, sync::Arc};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    routing::{get, post},
    serve::ListenerExt,
};
use sqlx::SqlitePool;
use tokio::net::{TcpListener, UdpSocket};
use tracing::info;

pub struct App {
    pub db: SqlitePool,
    pub hub: hub::Hub,
    pub voice: voice::Voice,
    pub files_dir: PathBuf,
    /// Último instalador de la app (TrokiuSetup.exe + version.txt).
    pub dist_dir: PathBuf,
    /// Llamadas abiertas en privados y grupos (para el aviso en el chat).
    pub calls: call_log::CallLog,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_target(false)
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stdout()))
        .init();

    let addr = env::var("TROKIU_ADDR").unwrap_or_else(|_| "0.0.0.0:8720".into());
    let db_url = env::var("TROKIU_DB").unwrap_or_else(|_| "sqlite://trokiu.db".into());

    let voice_port: u16 = env::var("TROKIU_VOICE_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(trokiu_proto::voice::DEFAULT_UDP_PORT);

    let files_dir = PathBuf::from(env::var("TROKIU_FILES").unwrap_or_else(|_| "files".into()));
    std::fs::create_dir_all(&files_dir)?;

    let app = Arc::new(App {
        db: db::open(&db_url).await?,
        hub: hub::Hub::default(),
        voice: voice::Voice::new(voice_port),
        files_dir,
        dist_dir: PathBuf::from(env::var("TROKIU_DIST").unwrap_or_else(|_| "dist".into())),
        calls: Default::default(),
    });
    match db::close_open_calls(&app.db).await {
        Ok(0) => {}
        Ok(n) => info!("{n} llamadas quedaron cerradas al reiniciar"),
        Err(e) => tracing::warn!("no se pudieron cerrar las llamadas viejas: {}", e.msg),
    }

    // Voz por UDP
    let udp = Arc::new(UdpSocket::bind(("0.0.0.0", voice_port)).await?);
    // Buffers grandes: una imagen completa de video son cientos de paquetes seguidos
    let sr = socket2::SockRef::from(&*udp);
    let _ = sr.set_recv_buffer_size(4 << 20);
    let _ = sr.set_send_buffer_size(4 << 20);
    app.voice.set_socket(udp.clone());
    let voice_app = app.clone();
    tokio::spawn(async move { voice::serve_udp(&voice_app.voice, udp).await });
    info!("voz por UDP en el puerto {voice_port}");
    tokio::spawn(files::cleanup_loop(app.clone()));

    let router = Router::new()
        .route("/ws", get(ws::upgrade))
        // Mismo servicio detrás de un proxy con prefijo (p. ej. Tailscale Funnel en /trokiu)
        .route("/trokiu/ws", get(ws::upgrade))
        .route("/health", get(|| async { "ok" }))
        .route("/stats", get(stats))
        .route(
            "/api/upload",
            post(files::upload).layer(DefaultBodyLimit::disable()),
        )
        .route("/files/{id}", get(files::download))
        .route("/api/version", get(release::version))
        .route("/download/TrokiuSetup.exe", get(release::download))
        .with_state(app);

    // Sin Nagle: cada mensaje sale al instante en vez de esperar ~40 ms a juntar más.
    let listener = TcpListener::bind(&addr).await?.tap_io(|tcp| {
        let _ = tcp.set_nodelay(true);
    });
    info!("Trokiu escuchando en {addr} (base de datos: {db_url})");
    axum::serve(listener, router).with_graceful_shutdown(shutdown()).await?;
    info!("Trokiu apagado");
    Ok(())
}

/// Conectados y RAM real del proceso, para medir lo prometido.
async fn stats(State(app): State<Arc<App>>) -> Json<serde_json::Value> {
    let rss_kb = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|n| n.parse::<u64>().ok())
        })
        .unwrap_or(0);
    let (users, conns) = app.hub.online();
    Json(serde_json::json!({
        "online_users": users,
        "connections": conns,
        "in_voice": app.voice.stats(),
        "ram_mb": (rss_kb as f64 / 1024.0 * 10.0).round() / 10.0,
    }))
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
}
