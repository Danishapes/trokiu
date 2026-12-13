//! v0.9.4: ajustes que se guardan en esta PC: accesibilidad, hora de 12/24,
//! sonidos uno por uno, barra de tareas, color de la app, ícono, calidad de video.

use std::sync::atomic::Ordering;

use slint::{Rgba8Pixel, SharedPixelBuffer};

use super::*;
use crate::{Prefs as PrefsUi, Theme};

/// Ícono de siempre (el resto son variantes con otro tono).
const ICON_PNG: &[u8] = include_bytes!("../../assets/icon-64.png");

/// Tono (grados) del color principal de cada paleta (ver `Theme.palettes`).
const PALETTE_HUES: [f32; 10] = [17.0, 217.0, 164.0, 272.0, 30.0, 135.0, 352.0, 220.0, 349.0, 41.0];

/// Gira el tono de cada pixel (deja igual el blanco, el negro y los grises).
fn hue_shift(rgba: &mut [u8], deg: f32) {
    for px in rgba.chunks_exact_mut(4) {
        let (r, g, b) = (px[0] as f32 / 255.0, px[1] as f32 / 255.0, px[2] as f32 / 255.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let d = max - min;
        if d < 0.02 {
            continue;
        }
        let mut h = if max == r {
            60.0 * (((g - b) / d) % 6.0)
        } else if max == g {
            60.0 * ((b - r) / d + 2.0)
        } else {
            60.0 * ((r - g) / d + 4.0)
        };
        h = (h + deg).rem_euclid(360.0);
        let (s, v) = (d / max, max);
        let c = v * s;
        let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
        let m = v - c;
        let (r2, g2, b2) = match (h / 60.0) as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        px[0] = ((r2 + m) * 255.0).round() as u8;
        px[1] = ((g2 + m) * 255.0).round() as u8;
        px[2] = ((b2 + m) * 255.0).round() as u8;
    }
}

/// Las 10 versiones del ícono (una por color de la app).
fn icon_variants() -> Vec<Image> {
    let Ok(base) = image::load_from_memory(ICON_PNG) else { return Vec::new() };
    let base = base.to_rgba8();
    PALETTE_HUES
        .iter()
        .map(|hue| {
            let mut px = base.as_raw().clone();
            hue_shift(&mut px, hue - PALETTE_HUES[0]);
            Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&px, base.width(), base.height()))
        })
        .collect()
}

pub(super) struct Local94 {
    icons: Vec<Image>,
}

impl Local94 {
    pub fn new() -> Self {
        Self { icons: icon_variants() }
    }

    pub fn attach(&self, ui: &AppWindow, cfg: &Config) {
        let t = ui.global::<Theme>();
        t.set_palette(cfg.palette.clamp(0, 9));
        t.set_chat_size(cfg.chat_size.unwrap_or(15).clamp(12, 22) as f32);
        t.set_reduce_motion(cfg.reduce_motion);
        let g = ui.global::<PrefsUi>();
        g.set_chat_size(cfg.chat_size.unwrap_or(15).clamp(12, 22));
        g.set_role_colors(!cfg.no_role_colors);
        g.set_reduce_motion(cfg.reduce_motion);
        g.set_clock_12(cfg.clock_12);
        util::CLOCK_12.store(cfg.clock_12, Ordering::Relaxed);
        g.set_taskbar_badge(!cfg.no_badge);
        g.set_taskbar_flash(!cfg.no_flash);
        let sounds: Vec<bool> = (0..5).map(|i| cfg.sounds_off & (1 << i) == 0).collect();
        g.set_sounds(ModelRc::new(VecModel::from(sounds)));
        g.set_stream_quality(cfg.stream_quality.unwrap_or(1).min(4) as i32);
        g.set_camera_quality(cfg.camera_quality.min(1) as i32);
        video::CAMERA_HD.store(cfg.camera_quality >= 1, Ordering::Relaxed);
        g.set_icon_variants(ModelRc::new(VecModel::from(self.icons.clone())));
        let icon = (cfg.app_icon.max(0) as usize).min(self.icons.len().saturating_sub(1));
        g.set_app_icon(icon as i32);
        if let Some(img) = self.icons.get(icon) {
            g.set_app_icon_image(img.clone());
        }
    }
}

impl State {
    // ---------- accesibilidad ----------

    pub fn set_chat_size(&mut self, px: i32) {
        let px = px.clamp(12, 22);
        self.cfg.chat_size = (px != 15).then_some(px);
        self.save_config();
        if let Some(ui) = self.ui() {
            ui.global::<Theme>().set_chat_size(px as f32);
            ui.global::<PrefsUi>().set_chat_size(px);
        }
    }

    pub fn set_role_colors(&mut self, on: bool) {
        self.cfg.no_role_colors = !on;
        self.save_config();
        if let Some(ui) = self.ui() {
            ui.global::<PrefsUi>().set_role_colors(on);
        }
        self.refresh_messages(false);
        self.refresh_members();
    }

    pub fn set_reduce_motion(&mut self, on: bool) {
        self.cfg.reduce_motion = on;
        self.save_config();
        if let Some(ui) = self.ui() {
            ui.global::<Theme>().set_reduce_motion(on);
            ui.global::<PrefsUi>().set_reduce_motion(on);
        }
        if !on {
            self.start_anims();
        }
    }

    // ---------- idioma y hora ----------

    pub fn set_clock_12(&mut self, on: bool) {
        self.cfg.clock_12 = on;
        util::CLOCK_12.store(on, Ordering::Relaxed);
        self.save_config();
        if let Some(ui) = self.ui() {
            ui.global::<PrefsUi>().set_clock_12(on);
        }
        self.refresh_messages(false);
    }

    // ---------- notificaciones ----------

    /// Pasa a `notify` qué sonidos suenan (según Ajustes y el modo streamer).
    pub(super) fn apply_notify(&self) {
        notify::configure(self.cfg.sounds_off, self.cfg.no_sounds, self.streamer_quiet(), !self.cfg.no_flash);
    }

    pub fn set_sound(&mut self, index: i32, on: bool) {
        if !(0..5).contains(&index) {
            return;
        }
        if on {
            self.cfg.sounds_off &= !(1 << index);
        } else {
            self.cfg.sounds_off |= 1 << index;
        }
        self.save_config();
        self.apply_notify();
        if let Some(ui) = self.ui() {
            let sounds: Vec<bool> = (0..5).map(|i| self.cfg.sounds_off & (1 << i) == 0).collect();
            ui.global::<PrefsUi>().set_sounds(ModelRc::new(VecModel::from(sounds)));
        }
    }

    pub fn set_taskbar(&mut self, badge: bool, flash: bool) {
        self.cfg.no_badge = !badge;
        self.cfg.no_flash = !flash;
        self.save_config();
        self.apply_notify();
        if let Some(ui) = self.ui() {
            ui.global::<PrefsUi>().set_taskbar_badge(badge);
            ui.global::<PrefsUi>().set_taskbar_flash(flash);
        }
        self.refresh_badges();
    }

    // ---------- apariencia (colores e ícono) ----------

    pub fn set_palette(&mut self, index: i32) {
        self.cfg.palette = index.clamp(0, 9);
        self.save_config();
        if let Some(ui) = self.ui() {
            ui.global::<Theme>().set_palette(self.cfg.palette);
        }
    }

    pub fn set_app_icon(&mut self, index: i32) {
        let Some(img) = self.local94.icons.get(index.max(0) as usize).cloned() else { return };
        self.cfg.app_icon = index;
        self.save_config();
        if let Some(ui) = self.ui() {
            ui.global::<PrefsUi>().set_app_icon(index);
            ui.global::<PrefsUi>().set_app_icon_image(img);
        }
    }

    // ---------- voz y video ----------

    pub fn set_stream_quality(&mut self, q: i32) {
        let q = q.clamp(0, 4) as u8;
        self.cfg.stream_quality = Some(q);
        self.save_config();
        if let Some(ui) = self.ui() {
            ui.global::<PrefsUi>().set_stream_quality(q as i32);
        }
    }

    pub fn set_camera_quality(&mut self, q: i32) {
        self.cfg.camera_quality = q.clamp(0, 1) as u8;
        video::CAMERA_HD.store(self.cfg.camera_quality >= 1, Ordering::Relaxed);
        self.save_config();
        if let Some(ui) = self.ui() {
            ui.global::<PrefsUi>().set_camera_quality(self.cfg.camera_quality as i32);
        }
        if self.camera {
            self.toast("La nueva calidad se usa la próxima vez que prendas la cámara".into());
        }
    }

    // ---------- Esc ----------

    /// Esc: cancela la tecla que se está grabando o cierra Ajustes.
    pub fn escape(&mut self) -> bool {
        let Some(ui) = self.ui() else { return false };
        if ui.global::<PrefsUi>().get_key_capturing() >= 0 {
            ui.global::<PrefsUi>().set_key_capturing(-1);
            return true;
        }
        if ui.global::<AppState>().get_ptt_capturing() {
            ui.global::<AppState>().set_ptt_capturing(false);
            return true;
        }
        if ui.global::<AppState>().get_settings_open() {
            ui.global::<AppState>().set_settings_open(false);
            return true;
        }
        // Editando o respondiendo: Esc lo cancela
        if ui.global::<AppState>().get_edit_active() || ui.global::<AppState>().get_reply_active() {
            self.cancel_compose();
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn hue_shift_keeps_grays_and_turns_colors() {
        let mut px = [128, 128, 128, 255, 255, 122, 69, 255];
        super::hue_shift(&mut px, 120.0);
        assert_eq!(&px[..4], &[128, 128, 128, 255]);
        assert!(px[5] > px[4], "el naranja girado 120° debería ser verde: {:?}", &px[4..]);
    }

    #[test]
    fn ten_icons() {
        assert_eq!(super::PALETTE_HUES.len(), 10);
    }
}
