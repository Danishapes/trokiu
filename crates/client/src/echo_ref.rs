//! Referencia para el cancelador de eco (v0.9.13): todo lo que suena por la
//! salida del PC, no solo las voces de la llamada.
//!
//! Si alguien ve un video o juega con parlantes, su micrófono capta ese sonido.
//! Antes el cancelador solo conocía lo que sonaba dentro de la app, así que el
//! video pasaba a la llamada. Ahora se graba la salida completa (loopback de
//! Windows) y el cancelador quita del micrófono todo lo que salió por ella.
//!
//! Al cancelador hay que darle exactamente un pedazo de 20 ms por cada pedazo
//! del micrófono. Windows entrega el loopback a ráfagas (y nada si no suena
//! nada), así que [`Framer`] lo reparte en pedazos parejos: rellena con silencio
//! si falta y tira lo viejo si se acumula.

use std::collections::VecDeque;

use crate::audio::{self, Input, Resampler};

/// Más de esto acumulado (100 ms) es retraso: se tira lo más viejo.
const MAX_BACKLOG: usize = 48 * 100;

/// Reparte audio que llega a ráfagas en pedazos parejos.
#[derive(Default)]
pub struct Framer {
    buf: VecDeque<f32>,
}

impl Framer {
    pub fn push(&mut self, samples: &[f32]) {
        self.buf.extend(samples.iter().copied());
        let extra = self.buf.len().saturating_sub(MAX_BACKLOG);
        self.buf.drain(..extra);
    }

    /// Llena `out` (su largo es el pedazo): lo que haya y silencio el resto.
    pub fn frame(&mut self, out: &mut [f32]) {
        for s in out.iter_mut() {
            *s = self.buf.pop_front().unwrap_or(0.0);
        }
    }
}

/// La salida del PC grabada y pasada a 48 kHz.
pub struct EchoRef {
    input: Input,
    rs: Resampler,
    tmp: Vec<f32>,
    framer: Framer,
}

impl EchoRef {
    /// `output`: la salida que usa la app (None = la predeterminada).
    pub fn open(output: Option<&str>) -> Option<Self> {
        let input = audio::open_loopback(output).map_err(|e| eprintln!("eco: {e}")).ok()?;
        let rs = Resampler::new(input.rate, trokiu_proto::voice::SAMPLE_RATE);
        Some(Self { input, rs, tmp: Vec::with_capacity(4096), framer: Framer::default() })
    }

    /// Un pedazo de referencia del largo de `out`.
    pub fn frame(&mut self, out: &mut [f32]) {
        let raw: Vec<f32> = match self.input.ring.lock() {
            Ok(mut q) => q.drain(..).collect(),
            Err(_) => Vec::new(),
        };
        if !raw.is_empty() {
            self.tmp.clear();
            self.rs.process(&raw, &mut self.tmp);
            self.framer.push(&self.tmp);
        }
        self.framer.frame(out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framer_keeps_a_steady_pace() {
        let mut f = Framer::default();
        let mut out = vec![1.0; 960];
        // Sin nada: silencio
        f.frame(&mut out);
        assert!(out.iter().all(|s| *s == 0.0));
        // Una ráfaga de 30 ms: sale en orden, lo que falta es silencio
        f.push(&vec![0.5; 1440]);
        f.frame(&mut out);
        assert!(out.iter().all(|s| *s == 0.5));
        f.frame(&mut out);
        assert!(out[..480].iter().all(|s| *s == 0.5) && out[480..].iter().all(|s| *s == 0.0));
        // Mucho acumulado: no pasa de 100 ms de retraso
        f.push(&vec![0.1; 48_000]);
        assert_eq!(f.buf.len(), MAX_BACKLOG);
    }
}
