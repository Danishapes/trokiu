//! v0.9.4: atajos de teclado globales (silenciar, ensordecer, modo streamer).
//! Funcionan aunque Trokiu esté detrás: se mira el teclado cada 40 ms.

use super::*;
use crate::{Prefs as PrefsUi, config::Hotkey};

const VK_SHIFT: u32 = 0x10;
const VK_CONTROL: u32 = 0x11;
const VK_MENU: u32 = 0x12;

/// ¿Está apretada justo esa combinación (ni más ni menos modificadores)?
fn pressed(k: &Hotkey) -> bool {
    winsys::key_down(k.vk)
        && winsys::key_down(VK_CONTROL) == k.ctrl
        && winsys::key_down(VK_SHIFT) == k.shift
        && winsys::key_down(VK_MENU) == k.alt
}

pub(super) struct Hotkeys {
    timer: Timer,
    /// Estaba apretada en la vuelta anterior (para actuar una sola vez).
    down: [bool; 3],
}

impl Hotkeys {
    pub fn new() -> Self {
        Self { timer: Timer::default(), down: [false; 3] }
    }
}

impl State {
    fn hotkey(&self, which: usize) -> Option<&Hotkey> {
        match which {
            0 => self.cfg.key_mute.as_ref(),
            1 => self.cfg.key_deafen.as_ref(),
            _ => self.cfg.key_streamer.as_ref(),
        }
    }

    /// Prende o apaga el reloj que mira el teclado (solo si hay algún atajo).
    pub(super) fn start_hotkeys(&self) {
        let any = (0..3).any(|i| self.hotkey(i).is_some());
        if any && !self.hotkeys.timer.running() {
            self.hotkeys.timer.start(TimerMode::Repeated, Duration::from_millis(40), || {
                with(|s| s.poll_hotkeys());
            });
        } else if !any {
            self.hotkeys.timer.stop();
        }
        if let Some(ui) = self.ui() {
            let name = |k: Option<&Hotkey>| k.map(|k| k.name.clone()).unwrap_or_else(|| "Sin asignar".into());
            ui.global::<PrefsUi>().set_key_mute(name(self.hotkey(0)).into());
            ui.global::<PrefsUi>().set_key_deafen(name(self.hotkey(1)).into());
            ui.global::<PrefsUi>().set_key_streamer(name(self.hotkey(2)).into());
        }
    }

    fn poll_hotkeys(&mut self) {
        // Mientras se graba un atajo nuevo, no se dispara ninguno
        if self.ui().is_some_and(|ui| ui.global::<PrefsUi>().get_key_capturing() >= 0) {
            return;
        }
        for i in 0..3 {
            let now = self.hotkey(i).is_some_and(pressed);
            let was = std::mem::replace(&mut self.hotkeys.down[i], now);
            if now && !was {
                match i {
                    0 => self.toggle_mute(),
                    1 => self.toggle_deafen(),
                    _ => self.toggle_streamer(),
                }
            }
        }
    }

    pub fn key_captured(&mut self, which: i32, text: &str, ctrl: bool, shift: bool, alt: bool) {
        let Some((vk, key)) = voice8::vk_of(text) else {
            self.toast("Esa tecla no sirve; prueba con una letra, un número, F1-F12 o un botón lateral del ratón".into());
            return;
        };
        let mut name = String::new();
        for (on, m) in [(ctrl, "Ctrl+"), (shift, "Shift+"), (alt, "Alt+")] {
            if on {
                name.push_str(m);
            }
        }
        name.push_str(&key);
        // Una letra sola se dispararía al escribir en cualquier lado
        let plain = !ctrl && !alt && !(0x70..=0x87).contains(&vk) && vk != 0x05 && vk != 0x06;
        if plain {
            self.toast("Usa Ctrl, Alt o una tecla F para que no se active mientras escribes".into());
            return;
        }
        let k = Hotkey { vk, ctrl, shift, alt, name };
        match which {
            0 => self.cfg.key_mute = Some(k),
            1 => self.cfg.key_deafen = Some(k),
            _ => self.cfg.key_streamer = Some(k),
        }
        self.save_config();
        if let Some(ui) = self.ui() {
            ui.global::<PrefsUi>().set_key_capturing(-1);
        }
        self.start_hotkeys();
    }

    pub fn key_clear(&mut self, which: i32) {
        match which {
            0 => self.cfg.key_mute = None,
            1 => self.cfg.key_deafen = None,
            _ => self.cfg.key_streamer = None,
        }
        self.save_config();
        if let Some(ui) = self.ui() {
            ui.global::<PrefsUi>().set_key_capturing(-1);
        }
        self.start_hotkeys();
    }
}
