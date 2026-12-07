//! Actualizaciones de la app: el servidor guarda el último instalador
//! (TROKIU_DIST/TrokiuSetup.exe y version.txt) y la app pregunta si hay uno nuevo.
//! También sirve para la página de descarga.

use std::sync::Arc;

use axum::{
    Json,
    body::Body,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};

use crate::App;

async fn current(app: &App) -> Option<String> {
    let v = tokio::fs::read_to_string(app.dist_dir.join("version.txt")).await.ok()?;
    let v = v.trim().to_owned();
    (!v.is_empty() && v.len() < 20 && v.chars().all(|c| c.is_ascii_digit() || c == '.')).then_some(v)
}

/// GET /api/version → {"version":"0.9.0","url":"/download/TrokiuSetup.exe","size":123}
pub async fn version(State(app): State<Arc<App>>) -> Response {
    let Some(v) = current(&app).await else {
        return (StatusCode::NOT_FOUND, "Sin versión publicada").into_response();
    };
    let size = tokio::fs::metadata(app.dist_dir.join("TrokiuSetup.exe")).await.map(|m| m.len()).unwrap_or(0);
    let mut h = HeaderMap::new();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    (h, Json(serde_json::json!({ "version": v, "url": "/download/TrokiuSetup.exe", "size": size }))).into_response()
}

/// GET /download/TrokiuSetup.exe
pub async fn download(State(app): State<Arc<App>>) -> Response {
    let Ok(file) = tokio::fs::File::open(app.dist_dir.join("TrokiuSetup.exe")).await else {
        return (StatusCode::NOT_FOUND, "Sin instalador publicado").into_response();
    };
    let len = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    let v = current(&app).await.unwrap_or_default();
    let mut h = HeaderMap::new();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/vnd.microsoft.portable-executable"));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    if let Ok(d) = HeaderValue::from_str(&format!("attachment; filename=\"TrokiuSetup-{v}.exe\"")) {
        h.insert(header::CONTENT_DISPOSITION, d);
    }
    (h, Body::from_stream(tokio_util::io::ReaderStream::with_capacity(file, 64 * 1024))).into_response()
}
