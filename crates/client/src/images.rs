//! Imágenes y archivos por HTTPS: fotos, miniaturas, visor, subidas y descargas.
//!
//! Lo que te mandan se guarda en "Documentos\Trokiu" con su nombre real: así lo
//! sigues teniendo aunque el servidor ya lo haya borrado (30 días, o 3 si es
//! grande). Esa carpeta se puede vaciar desde Ajustes.
//! Subidas y descargas van por partes: un archivo de 4 GB nunca está entero en memoria.

use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
};

use image::imageops::FilterType;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use trokiu_proto::{Attachment, MAX_UPLOAD};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// 96×96 recortada
    Avatar,
    /// Hasta 640×480 para el chat
    Thumb,
    /// Hasta 2000 px para el visor
    Full,
    /// Foto de perfil animada (GIF): todos sus cuadros en 96×96
    Anim,
}

pub struct Loaded {
    pub id: String,
    pub kind: Kind,
    pub buf: SharedPixelBuffer<Rgba8Pixel>,
    /// Solo en `Kind::Anim`: cuadros y cuánto dura cada uno (ms). Vacío = no se mueve.
    pub frames: Vec<(SharedPixelBuffer<Rgba8Pixel>, u32)>,
}

#[derive(Clone)]
pub struct Http {
    base: Arc<Mutex<String>>,
    tx: mpsc::Sender<(String, String, Kind)>,
}

pub fn spawn(emit: impl Fn(Loaded) + Send + Sync + 'static) -> Http {
    let (tx, rx) = mpsc::channel::<(String, String, Kind)>();
    let rx = Arc::new(Mutex::new(rx));
    let base = Arc::new(Mutex::new(String::new()));
    let emit = Arc::new(emit);
    for i in 0..3 {
        let (rx, base, emit) = (rx.clone(), base.clone(), emit.clone());
        let _ = thread::Builder::new().name(format!("trokiu-img{i}")).spawn(move || {
            loop {
                let job = rx.lock().ok().and_then(|r| r.recv().ok());
                let Some((id, name, kind)) = job else { return };
                let b = base.lock().map(|b| b.clone()).unwrap_or_default();
                if let Some((buf, frames)) = load(&b, &id, &name, kind) {
                    emit(Loaded { id, kind, buf, frames });
                }
            }
        });
    }
    Http { base, tx }
}

impl Http {
    pub fn set_server(&self, ws_url: &str) {
        if let Ok(mut b) = self.base.lock() {
            *b = http_base(ws_url);
        }
    }

    pub fn base(&self) -> String {
        self.base.lock().map(|b| b.clone()).unwrap_or_default()
    }

    pub fn request(&self, id: &str, name: &str, kind: Kind) {
        let _ = self.tx.send((id.to_owned(), name.to_owned(), kind));
    }
}

/// "wss://host/ws" → "https://host"
pub fn http_base(ws: &str) -> String {
    let (scheme, rest) = match ws.split_once("://") {
        Some(("wss", r)) => ("https", r),
        Some((_, r)) => ("http", r),
        None => ("https", ws),
    };
    let host = rest.split('/').next().unwrap_or(rest);
    format!("{scheme}://{host}")
}

/// Carpeta donde quedan los archivos recibidos.
pub fn files_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    let home = std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Documents"));
    #[cfg(not(windows))]
    let home = std::env::var_os("HOME").map(PathBuf::from);
    home.map(|h| h.join("Trokiu"))
}

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Nombre seguro para Windows: sin \ / : * ? " < > | ni controles.
fn safe_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c })
        .take(100)
        .collect();
    let s = s.trim().trim_end_matches('.').to_string();
    if s.is_empty() { "archivo".into() } else { s }
}

/// "foto.png" + id → "foto (3fa9c1).png"
pub fn local_path(id: &str, name: &str) -> Option<PathBuf> {
    if !valid_id(id) {
        return None;
    }
    let name = safe_name(name);
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && e.len() <= 8 => (s.to_string(), format!(".{e}")),
        _ => (name.clone(), String::new()),
    };
    Some(files_dir()?.join(format!("{stem} ({}){ext}", &id[..6])))
}

fn get(base: &str, id: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    match ureq::get(&format!("{base}/files/{id}")).call() {
        Ok(r) => Ok(r),
        Err(ureq::Error::StatusCode(410)) => Err("Este archivo ya caducó en el servidor".into()),
        Err(ureq::Error::StatusCode(404)) => Err("Este archivo ya no existe".into()),
        Err(e) => Err(format!("No se pudo descargar: {e}")),
    }
}

/// Caché interna (fotos de perfil, íconos, vistas previas): no ensucia tu carpeta.
fn cache_path(id: &str) -> Option<PathBuf> {
    if !valid_id(id) {
        return None;
    }
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Trokiu").join("cache"));
    #[cfg(not(windows))]
    let base = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache").join("trokiu"));
    Some(base?.join(id))
}

/// Descarga a la carpeta de Trokiu (o usa la copia que ya está). Avisa el progreso (bajado, total).
/// Sin nombre, va a la caché interna.
pub fn download(base: &str, id: &str, name: &str, progress: impl Fn(u64, u64)) -> Result<PathBuf, String> {
    let path = if name.is_empty() { cache_path(id) } else { local_path(id, name) }.ok_or("Archivo no válido")?;
    if path.exists() {
        return Ok(path);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("No se pudo crear la carpeta: {e}"))?;
    }
    let mut resp = get(base, id)?;
    let total: u64 = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let part = path.with_extension("parte");
    let mut out = std::fs::File::create(&part).map_err(|e| format!("No se pudo guardar: {e}"))?;
    let mut reader = resp.body_mut().with_config().limit(MAX_UPLOAD + 1024).reader();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done: u64 = 0;
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                return Err(format!("Se cortó la descarga: {e}"));
            }
        };
        if out.write_all(&buf[..n]).is_err() {
            let _ = std::fs::remove_file(&part);
            return Err("No se pudo guardar (¿disco lleno?)".into());
        }
        done += n as u64;
        progress(done, total);
    }
    drop(out);
    std::fs::rename(&part, &path).map_err(|e| format!("No se pudo guardar: {e}"))?;
    Ok(path)
}

/// Bytes de un archivo (copia local si existe; si no, lo baja y lo guarda).
pub fn fetch(base: &str, id: &str, name: &str) -> Result<Vec<u8>, String> {
    let path = download(base, id, name, |_, _| {})?;
    std::fs::read(path).map_err(|e| e.to_string())
}

type Frames = Vec<(SharedPixelBuffer<Rgba8Pixel>, u32)>;

fn to_buf(img: &image::DynamicImage) -> SharedPixelBuffer<Rgba8Pixel> {
    let rgba = img.to_rgba8();
    SharedPixelBuffer::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height())
}

/// Cuadros de un GIF animado en 96×96 (como mucho 150). Vacío si no se mueve.
fn gif_frames(bytes: &[u8]) -> Frames {
    use image::AnimationDecoder;
    if !bytes.starts_with(b"GIF8") {
        return Vec::new();
    }
    let Ok(dec) = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)) else { return Vec::new() };
    let mut out = Vec::new();
    for f in dec.into_frames().take(150) {
        let Ok(f) = f else { break };
        let (n, d) = f.delay().numer_denom_ms();
        // Como los navegadores: lo muy rápido se muestra a 100 ms
        let ms = if d == 0 { 100 } else { n / d };
        let ms = if ms < 20 { 100 } else { ms.min(5000) };
        let img = image::DynamicImage::ImageRgba8(f.into_buffer()).resize_to_fill(96, 96, FilterType::Triangle);
        out.push((to_buf(&img), ms));
    }
    if out.len() < 2 { Vec::new() } else { out }
}

fn load(base: &str, id: &str, name: &str, kind: Kind) -> Option<(SharedPixelBuffer<Rgba8Pixel>, Frames)> {
    let bytes = fetch(base, id, name).ok()?;
    if kind == Kind::Anim {
        let frames = gif_frames(&bytes);
        let first = match frames.first() {
            Some(f) => f.0.clone(),
            None => to_buf(&image::load_from_memory(&bytes).ok()?.resize_to_fill(96, 96, FilterType::Triangle)),
        };
        return Some((first, frames));
    }
    let img = image::load_from_memory(&bytes).ok()?;
    let img = match kind {
        Kind::Avatar | Kind::Anim => img.resize_to_fill(96, 96, FilterType::Triangle),
        Kind::Thumb if img.width() > 640 || img.height() > 480 => img.thumbnail(640, 480),
        Kind::Full if img.width() > 2000 || img.height() > 2000 => img.thumbnail(2000, 2000),
        _ => img,
    };
    Some((to_buf(&img), Vec::new()))
}

fn percent_encode(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// Lector que avisa cuánto se ha enviado.
struct Progress<R, F> {
    inner: R,
    sent: u64,
    total: u64,
    f: F,
}

impl<R: Read, F: Fn(u64, u64)> Read for Progress<R, F> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.sent += n as u64;
        (self.f)(self.sent, self.total);
        Ok(n)
    }
}

fn upload_reader(base: &str, token: &str, name: &str, len: u64, reader: impl Read, progress: impl Fn(u64, u64)) -> Result<Attachment, String> {
    if len == 0 {
        return Err("El archivo está vacío".into());
    }
    if len > MAX_UPLOAD {
        return Err("El archivo pasa de 4 GB".into());
    }
    let mut body = Progress { inner: reader, sent: 0, total: len, f: progress };
    let mut resp = ureq::post(&format!("{base}/api/upload"))
        .config()
        .http_status_as_error(false)
        .build()
        .header("Authorization", &format!("Bearer {token}"))
        .header("X-File-Name", &percent_encode(name))
        .header("Content-Length", &len.to_string())
        .send(ureq::SendBody::from_reader(&mut body))
        .map_err(|e| format!("No se pudo subir: {e}"))?;
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().unwrap_or_default();
    if status != 200 {
        return Err(if text.is_empty() { format!("No se pudo subir (error {status})") } else { text });
    }
    serde_json::from_str(&text).map_err(|_| "Respuesta rara del servidor".into())
}

pub fn upload(base: &str, token: &str, path: &Path, progress: impl Fn(u64, u64)) -> Result<Attachment, String> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("archivo");
    upload_as(base, token, path, name, progress)
}

/// Sube un archivo con otro nombre (p. ej. "SPOILER_foto.png").
pub fn upload_as(base: &str, token: &str, path: &Path, name: &str, progress: impl Fn(u64, u64)) -> Result<Attachment, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("No se pudo leer el archivo: {e}"))?;
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    upload_reader(base, token, name, len, std::io::BufReader::new(file), progress)
}

pub fn upload_bytes(base: &str, token: &str, name: &str, data: Vec<u8>) -> Result<Attachment, String> {
    let len = data.len() as u64;
    upload_reader(base, token, name, len, std::io::Cursor::new(data), |_, _| {})
}

/// Imagen RGBA (del portapapeles) → PNG.
pub fn encode_png(w: u32, h: u32, rgba: Vec<u8>) -> Option<Vec<u8>> {
    let img = image::RgbaImage::from_raw(w, h, rgba)?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// Espacio que ocupa la carpeta de Trokiu.
pub fn folder_size() -> u64 {
    let Some(dir) = files_dir() else { return 0 };
    std::fs::read_dir(dir)
        .map(|rd| rd.flatten().filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum())
        .unwrap_or(0)
}

/// Borra todo lo de la carpeta de Trokiu. Devuelve cuánto se liberó.
pub fn clear_folder() -> u64 {
    let Some(dir) = files_dir() else { return 0 };
    let mut freed = 0;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if let Ok(m) = e.metadata() {
                if m.is_file() && std::fs::remove_file(e.path()).is_ok() {
                    freed += m.len();
                }
            }
        }
    }
    freed
}

pub fn human_size(bytes: u64) -> String {
    match bytes {
        b if b >= 1024 * 1024 * 1024 => format!("{:.2} GB", b as f64 / 1024.0 / 1024.0 / 1024.0),
        b if b >= 1024 * 1024 => format!("{:.1} MB", b as f64 / 1024.0 / 1024.0),
        b if b >= 1024 => format!("{:.0} KB", b as f64 / 1024.0),
        b => format!("{b} bytes"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bases_names_sizes() {
        assert_eq!(http_base("wss://trokiu.ejemplo.com/ws"), "https://trokiu.ejemplo.com");
        assert_eq!(http_base("ws://127.0.0.1:8721/ws"), "http://127.0.0.1:8721");
        assert_eq!(human_size(2_500_000), "2.4 MB");
        assert_eq!(human_size(3 * 1024 * 1024 * 1024), "3.00 GB");
        assert!(!valid_id("../../etc"));
        let p = local_path("3fa9c1d2e3f4a5b6c7d8e9f0a1b2c3d4", "vacaciones: día 1?.png").unwrap();
        assert!(p.ends_with("vacaciones_ día 1_ (3fa9c1).png"), "{p:?}");
        let p = local_path("3fa9c1d2e3f4a5b6c7d8e9f0a1b2c3d4", "LEEME").unwrap();
        assert!(p.ends_with("LEEME (3fa9c1)"));
    }

    #[test]
    fn png_roundtrip() {
        let png = encode_png(2, 2, vec![255; 16]).unwrap();
        assert_eq!(image::load_from_memory(&png).unwrap().width(), 2);
    }
}

/// Versión publicada en el servidor (para actualizarse sola).
pub fn fetch_version(base: &str) -> Option<String> {
    let mut resp = ureq::get(&format!("{base}/api/version")).call().ok()?;
    let body = resp.body_mut().with_config().limit(4096).read_to_string().ok()?;
    let v: serde_json::Value = serde_json::from_str(&body).ok()?;
    v.get("version")?.as_str().map(str::to_owned)
}

/// Baja un archivo del servidor a `dest` (el instalador nuevo).
pub fn download_to(base: &str, path: &str, dest: &std::path::Path) -> Result<(), String> {
    let mut resp = ureq::get(&format!("{base}{path}")).call().map_err(|e| format!("No se pudo bajar la actualización: {e}"))?;
    let mut reader = resp.body_mut().with_config().limit(512 * 1024 * 1024).reader();
    let part = dest.with_extension("parte");
    let mut out = std::fs::File::create(&part).map_err(|e| format!("No se pudo guardar: {e}"))?;
    std::io::copy(&mut reader, &mut out).map_err(|e| format!("Se cortó la descarga: {e}"))?;
    drop(out);
    std::fs::rename(&part, dest).map_err(|e| format!("No se pudo guardar: {e}"))
}
