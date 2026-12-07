//! Cancelación de eco (v0.9.10): si usas parlantes, tu micrófono capta lo que
//! suena y los demás se escuchan a sí mismos. Con el cancelador AEC3 de WebRTC
//! (la librería `sonora`, en Rust puro) se le da lo que sale por los parlantes y
//! se le quita eso al micrófono.
//!
//! Todo va a 48 kHz mono, en pedazos de 10 ms (480 muestras); el motor de voz
//! trabaja con 20 ms, así que cada pedazo suyo son dos de estos.

use sonora::{
    AudioProcessing, Config, StreamConfig,
    config::{EchoCanceller, HighPassFilter},
};

/// Muestras por pedazo de 10 ms a 48 kHz.
pub const CHUNK: usize = 480;

/// Retraso aproximado entre que la app manda el sonido y el micrófono lo capta
/// (colchón de salida, parlantes, aire y micrófono). El cancelador lo afina solo.
const DELAY_MS: i32 = 80;

pub struct EchoCanceller3 {
    apm: AudioProcessing,
    out: Vec<f32>,
}

impl EchoCanceller3 {
    pub fn new() -> Self {
        let config = Config {
            echo_canceller: Some(EchoCanceller::default()),
            // quita zumbidos graves que confunden al cancelador
            high_pass_filter: Some(HighPassFilter::default()),
            ..Default::default()
        };
        let apm = AudioProcessing::builder()
            .config(config)
            .capture_config(StreamConfig::new(48_000, 1))
            .render_config(StreamConfig::new(48_000, 1))
            .build();
        Self { apm, out: vec![0.0; CHUNK] }
    }

    /// Lo que va a sonar por los parlantes (múltiplos de 10 ms).
    pub fn render(&mut self, played: &[f32]) {
        for chunk in played.chunks_exact(CHUNK) {
            let _ = self.apm.process_render_f32(&[chunk], &mut [&mut self.out[..]]);
        }
    }

    /// Lo que captó el micrófono: le quita el eco en el mismo lugar.
    pub fn capture(&mut self, mic: &mut [f32]) {
        for chunk in mic.chunks_exact_mut(CHUNK) {
            let _ = self.apm.set_stream_delay_ms(DELAY_MS);
            if self.apm.process_capture_f32(&[&chunk[..]], &mut [&mut self.out[..]]).is_ok() {
                chunk.copy_from_slice(&self.out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    /// Una "voz" (ruido con forma) que suena por los parlantes y vuelve al
    /// micrófono atenuada y atrasada: al rato, el cancelador la quita casi toda.
    #[test]
    fn removes_speaker_echo_from_the_mic() {
        let mut aec = EchoCanceller3::new();
        let mut seed = 12345u32;
        let mut noise = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed as f32 / u32::MAX as f32) * 2.0 - 1.0
        };
        let delay = 48 * 40; // 40 ms entre parlante y micrófono
        let total = 48_000 * 8; // 8 segundos
        let far: Vec<f32> = (0..total)
            .map(|i| {
                let env = 0.5 + 0.5 * ((i as f32 / 48_000.0) * 3.0 * std::f32::consts::TAU).sin();
                noise() * 0.3 * env
            })
            .collect();
        let mut before = 0f32;
        let mut after = 0f32;
        for (k, start) in (0..total).step_by(CHUNK).enumerate() {
            let end = (start + CHUNK).min(total);
            if end - start < CHUNK {
                break;
            }
            aec.render(&far[start..end]);
            let mut mic: Vec<f32> = (start..end).map(|i| if i >= delay { far[i - delay] * 0.5 } else { 0.0 }).collect();
            let level_in = rms(&mic);
            aec.capture(&mut mic);
            // se mide en los últimos 3 segundos, cuando ya se adaptó
            if k * CHUNK > 48_000 * 5 {
                before += level_in;
                after += rms(&mic);
            }
        }
        assert!(after < before * 0.3, "el eco no bajó lo suficiente: {after} de {before}");
    }
}
