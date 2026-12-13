//! Ayudantes sin estado y diálogos de Windows.

use super::*;

// ---------- ayudantes sin estado ----------

/// Acepta "ip:puerto", "dominio.com", "https://…" o "ws(s)://…/ws".
pub fn normalize_url(s: &str) -> String {
    let s = s.trim().trim_end_matches('/');
    let (scheme, rest) = if let Some(r) = s.strip_prefix("wss://") {
        ("wss", r)
    } else if let Some(r) = s.strip_prefix("ws://") {
        ("ws", r)
    } else if let Some(r) = s.strip_prefix("https://") {
        ("wss", r)
    } else if let Some(r) = s.strip_prefix("http://") {
        ("ws", r)
    } else if s.contains(':') {
        ("ws", s)
    } else {
        ("wss", s)
    };
    let rest = if rest.contains('/') { rest.to_owned() } else { format!("{rest}/ws") };
    format!("{scheme}://{rest}")
}

/// "wss://trokiu.ejemplo.com/ws" → "trokiu.ejemplo.com" (para el UDP de voz).
pub(super) fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let hostport = rest.split('/').next().unwrap_or(rest);
    match hostport.rsplit_once(':') {
        Some((h, port)) if port.chars().all(|c| c.is_ascii_digit()) => h.to_owned(),
        _ => hostport.to_owned(),
    }
}

pub(super) fn color_for(name: &str) -> Color {
    const PALETTE: [u32; 10] =
        [0xff7a45, 0x4fc3f7, 0x81c784, 0xce93d8, 0xffd54f, 0xf48fb1, 0x4db6ac, 0x9fa8da, 0xffab91, 0x80deea];
    let h = name.to_lowercase().bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619));
    let c = PALETTE[h as usize % PALETTE.len()];
    Color::from_rgb_u8((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// Reloj de 12 horas (Ajustes → Idioma y hora).
pub(super) static CLOCK_12: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// "21:30" o "9:30 p. m."
pub(super) fn fmt_hm(t: &chrono::DateTime<Local>) -> String {
    use chrono::Timelike;
    if CLOCK_12.load(std::sync::atomic::Ordering::Relaxed) {
        let h = t.hour() % 12;
        let h = if h == 0 { 12 } else { h };
        format!("{h}:{:02} {}", t.minute(), if t.hour() < 12 { "a. m." } else { "p. m." })
    } else {
        t.format("%H:%M").to_string()
    }
}

pub(super) fn fmt_time(ms: i64) -> String {
    let Some(t) = Local.timestamp_millis_opt(ms).single() else { return String::new() };
    let today = Local::now().date_naive();
    if t.date_naive() == today {
        format!("hoy a las {}", fmt_hm(&t))
    } else if today.pred_opt() == Some(t.date_naive()) {
        format!("ayer a las {}", fmt_hm(&t))
    } else {
        format!("{} {}", t.format("%d/%m/%Y"), fmt_hm(&t))
    }
}

pub(super) fn day_of(ms: i64) -> Option<chrono::NaiveDate> {
    Local.timestamp_millis_opt(ms).single().map(|t| t.date_naive())
}

const MONTHS: [&str; 12] =
    ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];

pub(super) fn fmt_date(d: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    format!("{} de {} de {}", d.day(), MONTHS[d.month0() as usize], d.year())
}

/// "Hoy", "Ayer" o "30 de noviembre de 2026".
pub(super) fn day_label(ms: i64) -> String {
    let Some(d) = day_of(ms) else { return String::new() };
    let today = Local::now().date_naive();
    if d == today {
        "Hoy".into()
    } else if today.pred_opt() == Some(d) {
        "Ayer".into()
    } else {
        fmt_date(d)
    }
}

/// "caduca en 3 días" / "caduca en 5 horas"
pub(super) fn expiry_note(expires_at: i64) -> String {
    let left = expires_at - chrono::Utc::now().timestamp_millis();
    let hours = left / 3_600_000;
    if left <= 0 {
        "caduca pronto".into()
    } else if hours >= 48 {
        format!("caduca en {} días", hours / 24)
    } else if hours >= 1 {
        format!("caduca en {hours} horas")
    } else {
        "caduca en menos de 1 hora".into()
    }
}

/// HWND de la ventana (para el número en la barra de tareas).
pub(super) fn hwnd_of(ui: &AppWindow) -> Option<isize> {
    use slint::winit_030::{
        WinitWindowAccessor,
        winit::raw_window_handle::{HasWindowHandle, RawWindowHandle},
    };
    ui.window()
        .with_winit_window(|w| match w.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
            _ => None,
        })
        .flatten()
}

pub(super) fn initial(name: &str) -> String {
    let words: Vec<&str> = name.split(|c: char| c.is_whitespace() || c == '_' || c == '.').filter(|w| !w.is_empty()).collect();
    words.iter().filter_map(|w| w.chars().next()).take(2).flat_map(char::to_uppercase).collect()
}

pub(super) fn typing_text(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [a] => format!("{a} está escribiendo…"),
        [a, b] => format!("{a} y {b} están escribiendo…"),
        _ => "Varias personas están escribiendo…".into(),
    }
}

pub(super) fn status_int(s: Status) -> i32 {
    match s {
        Status::Online => 0,
        Status::Idle => 1,
        Status::Dnd => 2,
        Status::Invisible | Status::Offline => 3,
    }
}

/// Tamaño en pantalla de una imagen adjunta (máximo 400×300, respetando la forma).
pub(super) fn thumb_size(w: u32, h: u32) -> (f32, f32) {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let k = (400.0 / w).min(300.0 / h).min(1.0);
    ((w * k).max(60.0), (h * k).max(40.0))
}

// ---------- diálogos de Windows (archivos y portapapeles) ----------

#[cfg(windows)]
pub(super) fn pick_file(images_only: bool) -> Option<std::path::PathBuf> {
    let d = rfd::FileDialog::new().set_title(if images_only { "Elige una foto" } else { "Elige un archivo" });
    let d = if images_only { d.add_filter("Imágenes", &["png", "jpg", "jpeg", "gif", "webp"]) } else { d };
    d.pick_file()
}

#[cfg(not(windows))]
pub(super) fn pick_file(_images_only: bool) -> Option<std::path::PathBuf> {
    None
}

#[cfg(windows)]
pub(super) fn pick_files() -> Vec<std::path::PathBuf> {
    rfd::FileDialog::new().set_title("Elige archivos para enviar").pick_files().unwrap_or_default()
}

#[cfg(not(windows))]
pub(super) fn pick_files() -> Vec<std::path::PathBuf> {
    Vec::new()
}

/// Una imagen del portapapeles: ancho, alto y píxeles RGBA.
type ClipImage = (u32, u32, Vec<u8>);

/// Lo que haya en el portapapeles: archivos copiados en el Explorador o una imagen.
#[cfg(windows)]
pub(super) fn clipboard_contents() -> Option<(Vec<std::path::PathBuf>, Option<ClipImage>)> {
    let mut c = arboard::Clipboard::new().ok()?;
    if let Ok(files) = c.get().file_list() {
        let files: Vec<_> = files.into_iter().filter(|p| p.is_file()).collect();
        if !files.is_empty() {
            return Some((files, None));
        }
    }
    let img = c.get_image().ok()?;
    Some((Vec::new(), Some((img.width as u32, img.height as u32, img.bytes.into_owned()))))
}

#[cfg(not(windows))]
pub(super) fn clipboard_contents() -> Option<(Vec<std::path::PathBuf>, Option<ClipImage>)> {
    None
}

#[cfg(windows)]
pub(super) fn copy_to_clipboard(text: &str) -> bool {
    arboard::Clipboard::new().and_then(|mut c| c.set_text(text.to_owned())).is_ok()
}

#[cfg(not(windows))]
pub(super) fn copy_to_clipboard(_text: &str) -> bool {
    false
}

/// Ahora, en milisegundos desde 1970.
pub(super) fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}
