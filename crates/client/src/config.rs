//! Guarda el servidor y la sesión para no pedir la contraseña cada vez.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Config {
    pub server: Option<String>,
    pub token: Option<String>,
    /// La supresión de ruido viene activada; esto guarda si la apagaste.
    #[serde(default)]
    pub noise_off: bool,
    #[serde(default)]
    pub input_device: Option<String>,
    #[serde(default)]
    pub output_device: Option<String>,
    /// Volumen por persona (id de usuario → 0.0..2.0).
    #[serde(default)]
    pub volumes: std::collections::HashMap<i64, f32>,
    /// Avisos por servidor: 0 todos los mensajes · 1 solo menciones · 2 nada.
    #[serde(default)]
    pub guild_notify: std::collections::HashMap<i64, u8>,
    /// Canales y privados silenciados.
    #[serde(default)]
    pub muted_channels: Vec<i64>,
    /// Hasta cuándo dura el silencio de un canal o privado (ms). Sin fecha = siempre.
    #[serde(default)]
    pub mute_until: std::collections::HashMap<i64, i64>,
    /// Servidores silenciados → hasta cuándo (0 = hasta que lo vuelvas a activar).
    #[serde(default)]
    pub muted_guilds: std::collections::HashMap<i64, i64>,
    /// Servidores donde  y  no cuentan como mención.
    #[serde(default)]
    pub no_everyone: Vec<i64>,
    /// Servidores donde las menciones de rol no cuentan.
    #[serde(default)]
    pub no_role_mentions: Vec<i64>,
    /// Privados cerrados → id del último mensaje al cerrarlo (vuelven si llega otro).
    #[serde(default)]
    pub closed_dms: std::collections::HashMap<i64, i64>,
    /// Emojis usados hace poco (clave: "fire" o "c:12"), el más reciente primero.
    #[serde(default)]
    pub recent_emojis: Vec<String>,
    /// Últimas búsquedas (la más reciente primero).
    #[serde(default)]
    pub recent_searches: Vec<String>,
    /// No guardar solos los archivos que te mandan.
    #[serde(default)]
    pub no_autosave: bool,
    #[serde(default)]
    pub no_sounds: bool,
    #[serde(default)]
    pub no_toasts: bool,
    /// Categorías contraídas en la barra lateral.
    #[serde(default)]
    pub collapsed: Vec<i64>,
    /// Pulsar para hablar: (tecla virtual de Windows, nombre para mostrar).
    #[serde(default)]
    pub ptt: bool,
    #[serde(default)]
    pub ptt_key: Option<(u32, String)>,
    /// Sensibilidad manual del micrófono en dB (None = automática).
    #[serde(default)]
    pub gate_db: Option<f32>,
    #[serde(default)]
    pub no_share_activity: bool,
    /// 0 oscuro · 1 claro · 2 negro (AMOLED)
    #[serde(default)]
    pub theme: i32,
    /// La X cierra del todo (en vez de quedarse junto al reloj).
    #[serde(default)]
    pub no_close_to_tray: bool,
    /// Trokiu arranca con Windows por defecto; esto guarda si lo apagaste.
    #[serde(default)]
    pub no_autostart: bool,
    /// Al arrancar con Windows, quedarse junto al reloj en vez de abrir la ventana.
    #[serde(default)]
    pub start_minimized: bool,
    // ---------- v0.9.4 ----------
    /// Color de acento (0 = el de Trokiu).
    #[serde(default)]
    pub palette: i32,
    /// Ícono de la app (0 = el de siempre).
    #[serde(default)]
    pub app_icon: i32,
    /// Tamaño del texto del chat en px (None = 15).
    #[serde(default)]
    pub chat_size: Option<i32>,
    #[serde(default)]
    pub no_role_colors: bool,
    #[serde(default)]
    pub reduce_motion: bool,
    #[serde(default)]
    pub clock_12: bool,
    /// Sonidos apagados (bits: 0 mensajes · 1 llamada entrante · 2 llamando · 3 entrar/salir · 4 silenciar).
    #[serde(default)]
    pub sounds_off: u32,
    #[serde(default)]
    pub no_badge: bool,
    #[serde(default)]
    pub no_flash: bool,
    /// Atajos globales.
    #[serde(default)]
    pub key_mute: Option<Hotkey>,
    #[serde(default)]
    pub key_deafen: Option<Hotkey>,
    #[serde(default)]
    pub key_streamer: Option<Hotkey>,
    /// Modo streamer encendido a mano.
    #[serde(default)]
    pub streamer: bool,
    #[serde(default)]
    pub no_streamer_auto: bool,
    #[serde(default)]
    pub streamer_show_info: bool,
    #[serde(default)]
    pub streamer_sounds: bool,
    /// Juegos agregados a mano: (programa en minúsculas, nombre que se muestra).
    #[serde(default)]
    pub games: Vec<(String, String)>,
    /// Calidad al compartir pantalla (0..=4, None = 1080p 30).
    #[serde(default)]
    pub stream_quality: Option<u8>,
    /// Cámara: 0 360p · 1 720p.
    #[serde(default)]
    pub camera_quality: u8,
    // ----- v0.9.5 -----
    /// Última versión cuyas novedades ya viste (la hoja sale una vez por versión).
    #[serde(default)]
    pub seen_version: Option<String>,
    /// Volumen automático del micrófono apagado (v0.9.6; viene encendido).
    #[serde(default)]
    pub no_agc: bool,
    /// Cancelación de eco apagada (v0.9.10; viene encendida).
    #[serde(default)]
    pub no_aec: bool,
}

/// Combinación de teclas global (tecla virtual de Windows + modificadores).
#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hotkey {
    pub vk: u32,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub alt: bool,
    /// "Ctrl+Shift+M"
    pub name: String,
}

fn path() -> Option<PathBuf> {
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
    base.map(|b| b.join("Trokiu").join("config.json"))
}

pub fn load() -> Config {
    path()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save(c: &Config) {
    let Some(p) = path() else { return };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_vec_pretty(c) {
        let _ = std::fs::write(p, json);
    }
}
