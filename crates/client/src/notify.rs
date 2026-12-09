//! Avisos: sonido corto (mensaje), timbre (llamada) y parpadeo en la barra de tareas.
//! Los sonidos se generan al vuelo (no hay archivos de audio dentro de la app).

use std::{
    f32::consts::TAU,
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
    thread,
    time::Duration,
};

use slint::ComponentHandle;

use crate::{AppWindow, audio, theme_sounds::{self, Event}};

/// Qué sonido es (para poder apagarlos uno por uno en Ajustes → Notificaciones).
#[derive(Clone, Copy)]
pub enum Sound {
    Message = 0,
    Ring = 1,
    Ringback = 2,
    Voice = 3,
    Mute = 4,
}

/// Sonidos apagados (un bit por `Sound`).
static OFF: AtomicU32 = AtomicU32::new(0);
static NO_FLASH: AtomicBool = AtomicBool::new(false);
/// Tema elegido (Theme.mode): los temas de juego tienen sus propios sonidos.
static THEME: AtomicU32 = AtomicU32::new(0);

/// Cambió el tema (Apariencia).
pub fn set_theme(mode: i32) {
    THEME.store(mode.max(0) as u32, Ordering::Relaxed);
}

/// Suena el del tema si tiene; si no, las notas de siempre.
fn play_event(event: theme_sounds::Event, notes: Vec<(f32, u32)>, volume: f32) {
    let mode = THEME.load(Ordering::Relaxed);
    if mode < 3 {
        play(notes, volume);
        return;
    }
    let _ = thread::Builder::new().name("trokiu-sonido".into()).spawn(move || {
        let Ok(out) = audio::open_preferred_output() else { return };
        // Si el tema no tiene uno propio, el de siempre
        let Some(samples) = theme_sounds::render(event, mode, out.rate as f32) else {
            drop(out);
            play(notes, volume);
            return;
        };
        let ms = samples.len() as u64 * 1000 / out.rate.max(1) as u64;
        if let Ok(mut q) = out.ring.lock() {
            q.extend(samples);
        }
        thread::sleep(Duration::from_millis(ms + 200));
    });
}

/// `off`: bits de los sonidos apagados (todos si `all_off`). `quiet`: modo streamer
/// sin sonidos (el timbre de llamada sí suena).
pub fn configure(off: u32, all_off: bool, quiet: bool, flash: bool) {
    let mut mask = off;
    if all_off {
        mask = u32::MAX;
    }
    if quiet {
        mask |= !(1 << Sound::Ring as u32);
    }
    OFF.store(mask, Ordering::Relaxed);
    NO_FLASH.store(!flash, Ordering::Relaxed);
}

fn allowed(s: Sound) -> bool {
    OFF.load(Ordering::Relaxed) & (1 << s as u32) == 0
}
/// Notas: (frecuencia Hz, duración ms). Frecuencia 0 = silencio.
fn play(notes: Vec<(f32, u32)>, volume: f32) {
    let _ = thread::Builder::new().name("trokiu-sonido".into()).spawn(move || {
        let Ok(out) = audio::open_preferred_output() else { return };
        let rate = out.rate as f32;
        let mut samples = Vec::new();
        for (freq, ms) in &notes {
            let n = (rate * *ms as f32 / 1000.0) as usize;
            let fade = (rate * 0.012) as usize;
            for i in 0..n {
                let env = (i.min(n - i) as f32 / fade.max(1) as f32).min(1.0);
                let s = if *freq > 0.0 { (TAU * freq * i as f32 / rate).sin() * volume * env } else { 0.0 };
                samples.push(s);
            }
        }
        let total_ms: u32 = notes.iter().map(|n| n.1).sum();
        if let Ok(mut q) = out.ring.lock() {
            q.extend(samples);
        }
        thread::sleep(Duration::from_millis(total_ms as u64 + 200));
    });
}

/// Mensaje nuevo (privado o mención).
pub fn ding() {
    if !allowed(Sound::Message) {
        return;
    }
    play_event(Event::Message, vec![(880.0, 70), (0.0, 15), (1318.5, 120)], 0.16);
}

/// Una vuelta del timbre de llamada.
pub fn ring() {
    if !allowed(Sound::Ring) {
        return;
    }
    play_event(Event::Ring, vec![(659.3, 160), (0.0, 40), (784.0, 160), (0.0, 40), (987.8, 260)], 0.18);
}

/// Lo que oye quien llama mientras le suena al otro: "pip… pip…".
pub fn ringback() {
    if !allowed(Sound::Ringback) {
        return;
    }
    play_event(Event::Ringback, vec![(425.0, 380), (0.0, 220), (425.0, 380)], 0.12);
}

/// ¿La ventana tiene el foco? (si no se sabe, se asume que sí)
pub fn focused(ui: &AppWindow) -> bool {
    use slint::winit_030::WinitWindowAccessor;
    ui.window().with_winit_window(|w| w.has_focus()).unwrap_or(true)
}

/// Hace parpadear el ícono en la barra de tareas.
pub fn flash(ui: &AppWindow) {
    if NO_FLASH.load(Ordering::Relaxed) {
        return;
    }
    use slint::winit_030::{WinitWindowAccessor, winit::window::UserAttentionType};
    ui.window().with_winit_window(|w| w.request_user_attention(Some(UserAttentionType::Informational)));
}

/// Alguien entró a tu sala de voz (o entraste tú).
pub fn voice_join() {
    if !allowed(Sound::Voice) {
        return;
    }
    play_event(Event::Join, vec![(523.3, 70), (783.99, 110)], 0.12);
}

/// Alguien salió de tu sala de voz.
pub fn voice_leave() {
    if !allowed(Sound::Voice) {
        return;
    }
    play_event(Event::Leave, vec![(783.99, 70), (523.3, 110)], 0.12);
}

/// Te silenciaste.
pub fn mute_on() {
    if !allowed(Sound::Mute) {
        return;
    }
    play_event(Event::MuteOn, vec![(440.0, 60), (329.6, 80)], 0.10);
}

/// Te quitaste el silencio.
pub fn mute_off() {
    if !allowed(Sound::Mute) {
        return;
    }
    play_event(Event::MuteOff, vec![(329.6, 60), (440.0, 80)], 0.10);
}
