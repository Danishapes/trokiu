//! Sonidos de cada tema (v0.9.8), sintetizados al vuelo: no hay grabaciones ni
//! sonidos de ningún juego. Oscuro, Claro y Negro usan los de siempre (notify.rs).
//!
//! - Pandemia: máquina de escribir, latido de corazón y bip de monitor.
//! - Bloques: todo en 8 bits (onda cuadrada): "pop", arpegio y blips.
//! - Neón tropical: sintetizador de los 80 (sierra filtrada) y barridos.
//! Tormenta usa los de siempre (sus sonidos sonaban mal y fuerte).

use std::f32::consts::TAU;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Event {
    Message,
    Ring,
    Ringback,
    Join,
    Leave,
    MuteOn,
    MuteOff,
}

#[derive(Clone, Copy)]
enum Wave {
    Sine,
    Square,
    Saw,
}

/// Generador de ruido simple (sin depender de nada).
struct Noise(u32);
impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// Un buffer que se va llenando (todo en una sola pista, mezclando encima).
struct Synth {
    rate: f32,
    out: Vec<f32>,
}

impl Synth {
    fn new(rate: f32) -> Self {
        Self { rate, out: Vec::new() }
    }

    fn at(&mut self, ms: f32) -> usize {
        let i = (ms / 1000.0 * self.rate) as usize;
        if self.out.len() < i {
            self.out.resize(i, 0.0);
        }
        i
    }

    fn add(&mut self, start: usize, s: &[f32]) {
        if self.out.len() < start + s.len() {
            self.out.resize(start + s.len(), 0.0);
        }
        for (o, x) in self.out[start..].iter_mut().zip(s) {
            *o += x;
        }
    }

    /// Nota con caída exponencial. `f1` ≠ `f0` hace un barrido de tono.
    #[allow(clippy::too_many_arguments)]
    fn tone(&mut self, at_ms: f32, ms: f32, f0: f32, f1: f32, wave: Wave, vol: f32, decay: f32, cutoff: Option<f32>) {
        let start = self.at(at_ms);
        let n = (ms / 1000.0 * self.rate) as usize;
        let attack = (self.rate * 0.004) as usize;
        let mut phase = 0f32;
        let mut lp = 0f32;
        let a = cutoff.map(|c| 1.0 - (-TAU * c / self.rate).exp());
        let mut s = Vec::with_capacity(n);
        for i in 0..n {
            let t = i as f32 / n.max(1) as f32;
            let f = f0 + (f1 - f0) * t;
            phase = (phase + f / self.rate).fract();
            let raw = match wave {
                Wave::Sine => (phase * TAU).sin(),
                Wave::Square => {
                    if phase < 0.5 {
                        0.8
                    } else {
                        -0.8
                    }
                }
                Wave::Saw => phase * 2.0 - 1.0,
            };
            let x = match a {
                Some(a) => {
                    lp += (raw - lp) * a;
                    lp
                }
                None => raw,
            };
            let env = (i as f32 / attack.max(1) as f32).min(1.0) * (-decay * t).exp() * (1.0 - t).min(1.0).max(0.0).powf(0.3);
            s.push(x * vol * env);
        }
        self.add(start, &s);
    }

    /// Ráfaga de ruido (golpes, viento). `bright`: 0 grave … 1 agudo.
    fn noise(&mut self, at_ms: f32, ms: f32, vol: f32, decay: f32, bright: f32, seed: u32) {
        let start = self.at(at_ms);
        let n = (ms / 1000.0 * self.rate) as usize;
        let mut rng = Noise(seed.max(1));
        let mut lp = 0f32;
        let mut s = Vec::with_capacity(n);
        for i in 0..n {
            let t = i as f32 / n.max(1) as f32;
            let w = rng.next();
            lp += (w - lp) * (0.05 + bright * 0.6);
            // agudo = ruido menos su parte grave
            let x = if bright > 0.5 { w - lp } else { lp };
            s.push(x * vol * (-decay * t).exp());
        }
        self.add(start, &s);
    }

    fn finish(mut self) -> Vec<f32> {
        // un poco de silencio al final
        let tail = (self.rate * 0.03) as usize;
        self.out.extend(std::iter::repeat_n(0.0, tail));
        // Mismo volumen que los avisos de siempre: el pico nunca pasa de MAX_PEAK
        let peak = self.out.iter().fold(0f32, |m, x| m.max(x.abs()));
        if peak > MAX_PEAK {
            let k = MAX_PEAK / peak;
            for x in self.out.iter_mut() {
                *x *= k;
            }
        }
        self.out
    }
}

/// Volumen máximo de un sonido de tema (los avisos de siempre van a 0,10–0,18).
const MAX_PEAK: f32 = 0.16;

/// Las notas en Hz.
const C5: f32 = 523.25;
const E5: f32 = 659.25;
const G5: f32 = 783.99;
const C6: f32 = 1046.5;
const A4: f32 = 440.0;
const CS5: f32 = 554.37;
const B5: f32 = 987.77;

/// El sonido de ese evento en ese tema (`mode` como en Theme.mode), o None
/// para usar el de siempre.
pub fn render(event: Event, mode: u32, rate: f32) -> Option<Vec<f32>> {
    let mut s = Synth::new(rate);
    match mode {
        // ---------- Pandemia ----------
        5 => match event {
            Event::Message => {
                // dos teclazos de máquina de escribir
                for (k, at) in [0.0, 95.0].into_iter().enumerate() {
                    s.noise(at, 35.0, 0.5, 9.0, 0.9, 77 + k as u32);
                    s.tone(at, 45.0, 180.0, 120.0, Wave::Sine, 0.35, 8.0, None);
                }
                // y la campanita del final de línea
                s.tone(210.0, 380.0, 2093.0, 2093.0, Wave::Sine, 0.12, 6.0, None);
            }
            Event::Ring => {
                // latido: lub-dub, lub-dub
                for at in [0.0, 520.0] {
                    s.tone(at, 140.0, 75.0, 48.0, Wave::Sine, 0.75, 4.0, None);
                    s.tone(at + 170.0, 120.0, 65.0, 42.0, Wave::Sine, 0.6, 5.0, None);
                }
            }
            Event::Ringback => s.tone(0.0, 150.0, 1000.0, 1000.0, Wave::Sine, 0.18, 1.0, None),
            Event::Join => {
                s.tone(0.0, 110.0, 1000.0, 1000.0, Wave::Sine, 0.16, 1.0, None);
                s.tone(150.0, 140.0, 1250.0, 1250.0, Wave::Sine, 0.16, 1.0, None);
            }
            Event::Leave => {
                s.tone(0.0, 110.0, 1000.0, 1000.0, Wave::Sine, 0.16, 1.0, None);
                s.tone(150.0, 420.0, 800.0, 760.0, Wave::Sine, 0.14, 2.0, None);
            }
            Event::MuteOn | Event::MuteOff => {
                // clic metálico (gatillo)
                s.noise(0.0, 18.0, 0.45, 10.0, 0.9, 5);
                let f = if event == Event::MuteOn { 2400.0 } else { 3000.0 };
                s.tone(0.0, 90.0, f, f * 0.97, Wave::Sine, 0.12, 9.0, None);
            }
        },
        // ---------- Bloques (8 bits) ----------
        4 => match event {
            Event::Message => {
                s.tone(0.0, 60.0, 420.0, 880.0, Wave::Square, 0.13, 1.5, None);
                s.tone(75.0, 70.0, 880.0, 1320.0, Wave::Square, 0.11, 2.0, None);
            }
            Event::Ring => {
                for (k, f) in [C5, E5, G5, C6, G5, C6].into_iter().enumerate() {
                    s.tone(k as f32 * 95.0, 90.0, f, f, Wave::Square, 0.11, 1.0, None);
                }
            }
            Event::Ringback => s.tone(0.0, 220.0, A4, A4, Wave::Square, 0.08, 0.5, None),
            Event::Join => {
                s.tone(0.0, 70.0, C5, C5, Wave::Square, 0.1, 1.0, None);
                s.tone(80.0, 110.0, G5, G5, Wave::Square, 0.1, 1.0, None);
            }
            Event::Leave => {
                s.tone(0.0, 70.0, G5, G5, Wave::Square, 0.1, 1.0, None);
                s.tone(80.0, 110.0, C5, C5, Wave::Square, 0.1, 1.0, None);
            }
            Event::MuteOn => s.tone(0.0, 60.0, 300.0, 150.0, Wave::Square, 0.1, 2.0, None),
            Event::MuteOff => s.tone(0.0, 60.0, 150.0, 300.0, Wave::Square, 0.1, 2.0, None),
        },
        // ---------- Neón tropical (sintetizador de los 80) ----------
        3 => match event {
            Event::Message => {
                for (f, d) in [(E5, 0.0), (B5, 0.0)] {
                    s.tone(d, 320.0, f, f, Wave::Saw, 0.09, 5.0, Some(2200.0));
                    s.tone(d, 320.0, f * 1.006, f * 1.006, Wave::Saw, 0.07, 5.0, Some(2200.0));
                }
            }
            Event::Ring => {
                for (k, f) in [A4, CS5, E5, A4 * 2.0, E5, CS5].into_iter().enumerate() {
                    s.tone(k as f32 * 110.0, 200.0, f, f, Wave::Saw, 0.1, 4.0, Some(1800.0));
                }
            }
            Event::Ringback => s.tone(0.0, 300.0, A4, A4, Wave::Saw, 0.08, 3.0, Some(1200.0)),
            Event::Join => s.tone(0.0, 260.0, 300.0, 900.0, Wave::Saw, 0.1, 1.5, Some(2000.0)),
            Event::Leave => s.tone(0.0, 260.0, 900.0, 300.0, Wave::Saw, 0.1, 1.5, Some(2000.0)),
            Event::MuteOn => s.tone(0.0, 140.0, 330.0, 330.0, Wave::Saw, 0.1, 6.0, Some(900.0)),
            Event::MuteOff => s.tone(0.0, 140.0, 440.0, 440.0, Wave::Saw, 0.1, 6.0, Some(1400.0)),
        },
        _ => return None,
    }
    Some(s.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Event; 7] = [Event::Message, Event::Ring, Event::Ringback, Event::Join, Event::Leave, Event::MuteOn, Event::MuteOff];

    #[test]
    fn every_game_theme_has_every_sound_and_they_are_safe() {
        for mode in 3..=5 {
            for ev in ALL {
                let s = render(ev, mode, 48_000.0).unwrap_or_else(|| panic!("falta {ev:?} en el tema {mode}"));
                let secs = s.len() as f32 / 48_000.0;
                assert!(secs > 0.05 && secs < 2.0, "{ev:?} tema {mode}: {secs} s");
                let peak = s.iter().fold(0f32, |m, x| m.max(x.abs()));
                assert!(peak > 0.03 && peak <= MAX_PEAK + 1e-4, "{ev:?} tema {mode}: pico {peak}");
            }
        }
    }

    #[test]
    fn plain_themes_keep_the_usual_sounds() {
        // Oscuro, Claro, Negro y Tormenta: los de siempre
        for mode in [0, 1, 2, 6] {
            assert!(render(Event::Message, mode, 48_000.0).is_none());
        }
    }
}
