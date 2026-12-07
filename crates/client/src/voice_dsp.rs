//! Procesado de la voz: volumen automático del micrófono, limitador suave de la
//! mezcla y los ajustes del codificador Opus.

/// Ajustes de Opus para la voz: 64 kbps (antes 32) y corrección de errores
/// (FEC): cada paquete lleva una copia ligera del anterior, así un paquete
/// perdido se recupera de verdad en vez de inventarse.
pub fn voice_encoder() -> opus::Encoder {
    let mut enc = opus::Encoder::new(trokiu_proto::voice::SAMPLE_RATE, opus::Channels::Mono, opus::Application::Voip)
        .expect("Opus siempre crea el codificador");
    let _ = enc.set_bitrate(opus::Bitrate::Bits(64_000));
    let _ = enc.set_complexity(10);
    let _ = enc.set_signal(opus::Signal::Voice);
    let _ = enc.set_inband_fec(true);
    let _ = enc.set_packet_loss_perc(10);
    enc
}

pub fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// Recorte suave: igual hasta 0.8 y después se curva sin pasar nunca de 1
/// (el recorte seco de antes sonaba roto cuando hablaban varios a la vez).
pub fn soft_clip(x: f32) -> f32 {
    const T: f32 = 0.8;
    let a = x.abs();
    if a <= T { x } else { x.signum() * (T + (1.0 - T) * ((a - T) / (1.0 - T)).tanh()) }
}

/// Volumen automático: sube los micrófonos bajitos y baja a quien grita hacia
/// un nivel parejo. Solo se ajusta mientras hay voz (el ruido de fondo no lo mueve).
pub struct Agc {
    gain: f32,
}

impl Agc {
    /// Nivel buscado al hablar (~ -20 dBFS).
    const TARGET: f32 = 0.1;
    /// Como mucho +18 dB y -6 dB.
    const MAX_GAIN: f32 = 8.0;
    const MIN_GAIN: f32 = 0.5;

    pub fn new() -> Self {
        Self { gain: 1.0 }
    }

    #[cfg(test)]
    pub fn gain(&self) -> f32 {
        self.gain
    }

    /// `voiced`: este pedazo tiene voz.
    pub fn process(&mut self, frame: &mut [f32], voiced: bool) {
        let old = self.gain;
        let level = rms(frame);
        if voiced && level > 1e-4 {
            let want = (Self::TARGET / level).clamp(Self::MIN_GAIN, Self::MAX_GAIN);
            // Baja rápido (que no sature) y sube despacio (~1,5 s, que no "respire")
            let k = if want < self.gain { 0.25 } else { 0.015 };
            self.gain += (want - self.gain) * k;
        }
        // La ganancia cambia poco a poco dentro del pedazo (sin chasquidos)
        let n = frame.len().max(1) as f32;
        for (i, s) in frame.iter_mut().enumerate() {
            let g = old + (self.gain - old) * (i as f32 / n);
            *s = soft_clip(*s * g);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amp: f32) -> Vec<f32> {
        (0..960).map(|i| (i as f32 * 0.05).sin() * amp).collect()
    }

    #[test]
    fn soft_clip_is_transparent_then_bounded() {
        assert_eq!(soft_clip(0.5), 0.5);
        assert_eq!(soft_clip(-0.8), -0.8);
        assert!(soft_clip(3.0) <= 1.0 && soft_clip(3.0) > 0.95);
        assert!(soft_clip(-3.0) >= -1.0);
        assert!(soft_clip(100.0) <= 1.0);
    }

    #[test]
    fn agc_raises_quiet_voice_and_ignores_silence() {
        let mut agc = Agc::new();
        // Ruido sin voz: no cambia
        for _ in 0..50 {
            agc.process(&mut tone(0.01), false);
        }
        assert_eq!(agc.gain(), 1.0);
        // Voz bajita (~ -37 dBFS): sube hacia el objetivo, sin pasarse del tope
        for _ in 0..300 {
            agc.process(&mut tone(0.02), true);
        }
        assert!(agc.gain() > 4.0 && agc.gain() <= Agc::MAX_GAIN, "{}", agc.gain());
        let mut f = tone(0.02);
        agc.process(&mut f, true);
        let level = rms(&f);
        assert!((level - Agc::TARGET).abs() < 0.03, "{level}");
        // Alguien grita: baja enseguida
        for _ in 0..10 {
            agc.process(&mut tone(0.9), true);
        }
        assert!(agc.gain() < 1.0, "{}", agc.gain());
    }

    #[test]
    fn encoder_settings_apply() {
        let mut enc = voice_encoder();
        assert!(matches!(enc.get_bitrate(), Ok(opus::Bitrate::Bits(b)) if b >= 60_000), "{:?}", enc.get_bitrate());
    }
}
