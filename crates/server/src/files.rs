//! Archivos adjuntos, fotos de perfil e íconos.
//!   POST /api/upload   (Authorization: Bearer <token>, X-File-Name: nombre%20codificado)
//!   GET  /files/<id>
//!
//! Se escriben y se leen por partes (streaming): un archivo de 4 GB nunca
//! está entero en la memoria del servidor.
//! Duración en el servidor: hasta 25 MB → 30 días; más grande → 3 días.
//! Fotos de perfil e íconos de servidor no caducan.

use std::{sync::Arc, time::Duration};

use axum::{
    Json,
    body::Body,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use futures_util::StreamExt;
use tokio::io::AsyncWriteExt;
use trokiu_proto::{AttachKind, Attachment, BIG_FILE_DAYS, BIG_FILES_QUOTA, MAX_UPLOAD, SMALL_FILE, SMALL_FILE_DAYS};

use crate::{App, db};

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent_encode(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// Nombre seguro: sin rutas ni caracteres de control, máximo 120 caracteres.
pub fn clean_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let name: String = base.chars().filter(|c| !c.is_control()).take(120).collect();
    let name = name.trim().to_string();
    if name.is_empty() || name == "." || name == ".." { "archivo".into() } else { name }
}

pub fn image_mime(data: &[u8]) -> Option<&'static str> {
    match imagesize::image_type(data).ok()? {
        imagesize::ImageType::Png => Some("image/png"),
        imagesize::ImageType::Jpeg => Some("image/jpeg"),
        imagesize::ImageType::Gif => Some("image/gif"),
        imagesize::ImageType::Webp => Some("image/webp"),
        _ => None,
    }
}

fn err(code: StatusCode, msg: &str) -> Response {
    (code, msg.to_string()).into_response()
}

pub fn expiry_for(size: u64) -> i64 {
    let days = if size <= SMALL_FILE { SMALL_FILE_DAYS } else { BIG_FILE_DAYS };
    db::now_ms() + days * 24 * 3600 * 1000
}

/// Guarda bytes que ya están en memoria (imágenes de vistas previas).
pub async fn store_bytes(app: &App, owner: i64, name: &str, data: &[u8]) -> Option<Attachment> {
    let (w, h) = imagesize::blob_size(data).ok().map(|s| (s.width as u32, s.height as u32))?;
    image_mime(data)?;
    let att = Attachment {
        id: db::random_hex::<16>(),
        name: clean_name(name),
        size: data.len() as u64,
        kind: AttachKind::Image,
        width: w,
        height: h,
        expires_at: expiry_for(data.len() as u64),
        expired: false,
    };
    tokio::fs::write(app.files_dir.join(&att.id), data).await.ok()?;
    db::save_file(&app.db, owner, &att).await.ok()?;
    Some(att)
}

pub async fn upload(State(app): State<Arc<App>>, headers: HeaderMap, body: Body) -> Response {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    let Ok(user) = db::user_for_token(&app.db, token).await else {
        return err(StatusCode::UNAUTHORIZED, "Sesión no válida");
    };
    let declared: Option<u64> =
        headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
    if declared.is_some_and(|n| n > MAX_UPLOAD) {
        return err(StatusCode::PAYLOAD_TOO_LARGE, "El archivo pasa de 4 GB");
    }
    // Antes de recibir un archivo grande, ver si cabe
    if let Some(n) = declared.filter(|n| *n > SMALL_FILE) {
        let used = db::big_files_total(&app.db).await.unwrap_or(u64::MAX);
        if used.saturating_add(n) > BIG_FILES_QUOTA {
            return err(StatusCode::INSUFFICIENT_STORAGE, "El servidor está lleno de archivos grandes. Prueba en unos días.");
        }
    }
    let name = clean_name(&percent_decode(
        headers.get("x-file-name").and_then(|v| v.to_str().ok()).unwrap_or("archivo"),
    ));
    let id = db::random_hex::<16>();
    let path = app.files_dir.join(&id);
    let tmp = app.files_dir.join(format!("{id}.part"));
    let Ok(mut file) = tokio::fs::File::create(&tmp).await else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "No se pudo guardar el archivo");
    };
    let mut size: u64 = 0;
    let mut head: Vec<u8> = Vec::new();
    let mut stream = body.into_data_stream();
    async fn abort(tmp: &std::path::Path, msg: &str, code: StatusCode) -> Response {
        let _ = tokio::fs::remove_file(tmp).await;
        err(code, msg)
    }
    let fail = |msg: &'static str, code: StatusCode| abort(&tmp, msg, code);
    while let Some(chunk) = stream.next().await {
        let Ok(chunk) = chunk else { return fail("Se cortó la subida", StatusCode::BAD_REQUEST).await };
        size += chunk.len() as u64;
        if size > MAX_UPLOAD {
            return fail("El archivo pasa de 4 GB", StatusCode::PAYLOAD_TOO_LARGE).await;
        }
        if head.len() < 64 * 1024 {
            head.extend_from_slice(&chunk[..chunk.len().min(64 * 1024 - head.len())]);
        }
        if file.write_all(&chunk).await.is_err() {
            return fail("No se pudo guardar el archivo (¿disco lleno?)", StatusCode::INSUFFICIENT_STORAGE).await;
        }
    }
    if size == 0 {
        return fail("El archivo está vacío", StatusCode::BAD_REQUEST).await;
    }
    if file.flush().await.is_err() || tokio::fs::rename(&tmp, &path).await.is_err() {
        return fail("No se pudo guardar el archivo", StatusCode::INTERNAL_SERVER_ERROR).await;
    }
    let (kind, width, height) = match (image_mime(&head), imagesize::blob_size(&head)) {
        (Some(_), Ok(sz)) if sz.width > 0 && sz.height > 0 => (AttachKind::Image, sz.width as u32, sz.height as u32),
        _ => (AttachKind::File, 0, 0),
    };
    let att = Attachment { id, name, size, kind, width, height, expires_at: expiry_for(size), expired: false };
    if db::save_file(&app.db, user, &att).await.is_err() {
        let _ = tokio::fs::remove_file(&path).await;
        return err(StatusCode::INTERNAL_SERVER_ERROR, "No se pudo guardar el archivo");
    }
    Json(att).into_response()
}

pub async fn download(State(app): State<Arc<App>>, Path(id): Path<String>) -> Response {
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return err(StatusCode::NOT_FOUND, "No existe");
    }
    let Ok(Some((name, is_image))) = db::file_meta(&app.db, &id).await else {
        return err(StatusCode::GONE, "Este archivo ya caducó en el servidor");
    };
    let Ok(file) = tokio::fs::File::open(app.files_dir.join(&id)).await else {
        return err(StatusCode::NOT_FOUND, "No existe");
    };
    let len = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    let mut file = file;
    let mut head = [0u8; 64];
    let mime = if is_image {
        use tokio::io::{AsyncReadExt, AsyncSeekExt};
        let n = file.read(&mut head).await.unwrap_or(0);
        let _ = file.seek(std::io::SeekFrom::Start(0)).await;
        image_mime(&head[..n]).unwrap_or("application/octet-stream")
    } else {
        "application/octet-stream"
    };
    let mut h = HeaderMap::new();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=31536000, immutable"));
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    let disp = format!("{}; filename*=UTF-8''{}", if is_image { "inline" } else { "attachment" }, percent_encode(&name));
    if let Ok(v) = HeaderValue::from_str(&disp) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    (h, Body::from_stream(tokio_util::io::ReaderStream::with_capacity(file, 64 * 1024))).into_response()
}

/// Cada hora: borra del disco lo que caducó y restos de subidas cortadas.
pub async fn cleanup_loop(app: Arc<App>) {
    let mut tick = tokio::time::interval(Duration::from_secs(3600));
    loop {
        tick.tick().await;
        let mut n = 0;
        if let Ok(ids) = db::expired_files(&app.db).await {
            for id in ids {
                let _ = tokio::fs::remove_file(app.files_dir.join(&id)).await;
                if db::mark_gone(&app.db, &id).await.is_ok() {
                    n += 1;
                }
            }
        }
        if let Ok(mut dir) = tokio::fs::read_dir(&app.files_dir).await {
            while let Ok(Some(e)) = dir.next_entry().await {
                let old = e.metadata().await.ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok());
                if e.file_name().to_string_lossy().ends_with(".part") && old.is_some_and(|d| d > Duration::from_secs(86400)) {
                    let _ = tokio::fs::remove_file(e.path()).await;
                }
            }
        }
        if n > 0 {
            tracing::info!("limpieza: {n} archivos caducados borrados del disco");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(clean_name("C:\\Users\\x\\foto vacaciones.png"), "foto vacaciones.png");
        assert_eq!(clean_name("../../etc/passwd"), "passwd");
        assert_eq!(clean_name(".."), "archivo");
        assert_eq!(percent_decode("foto%20de%20m%C3%AD.png"), "foto de mí.png");
        assert_eq!(percent_encode("mí foto.png"), "m%C3%AD%20foto.png");
    }

    #[test]
    fn expiry() {
        let now = db::now_ms();
        let day = 24 * 3600 * 1000;
        assert!((expiry_for(10) - now - 30 * day).abs() < 5000);
        assert!((expiry_for(SMALL_FILE + 1) - now - 3 * day).abs() < 5000);
    }
}
