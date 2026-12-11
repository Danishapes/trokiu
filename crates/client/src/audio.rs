//! Micrófono y altavoces (cpal → WASAPI en Windows).
//! Solo se abren mientras estás en voz o probando el micrófono: fuera de eso
//! no se gasta nada.

use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
};

use cpal::{
    SampleFormat, SizedSample,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};

/// Muestras mono entre el hilo de audio del sistema y el motor de voz.
pub type Ring = Arc<Mutex<VecDeque<f32>>>;

pub struct Input {
    _stream: cpal::Stream,
    pub ring: Ring,
    pub rate: u32,
}

pub struct Output {
    _stream: cpal::Stream,
    pub ring: Ring,
    pub rate: u32,
    /// Nombre del dispositivo donde de verdad está sonando.
    device: String,
    /// Cómo va el dispositivo (lo escribe el hilo de audio de Windows).
    health: Arc<Health>,
    /// Vueltas del audio vistas en la revisión anterior.
    seen: AtomicU32,
}

impl Output {
    /// Nombre del dispositivo abierto.
    pub fn device(&self) -> &str {
        &self.device
    }

    /// ¿Hay que reabrirlo? Pasa si el dispositivo se cayó o si ya no es el que
    /// toca: con "Predeterminado del sistema" Windows cambió de salida (el
    /// bluetooth se conectó o se fue), o el elegido volvió tras desconectarse.
    /// También si Windows dejó de pedirle audio (pasa al cambiar el bluetooth
    /// entre estéreo y manos libres): se llama cada 2 s, y en ese tiempo el
    /// audio da cientos de vueltas.
    pub fn stale(&self, wanted: Option<&str>) -> bool {
        let beats = self.health.beats.load(Ordering::Relaxed);
        let stalled = self.seen.swap(beats, Ordering::Relaxed) == beats;
        stalled
            || self.health.failed.load(Ordering::Relaxed)
            || pick(wanted, false).and_then(|d| d.name().ok()).is_some_and(|n| n != self.device)
    }
}

/// Lo que el hilo de audio de Windows cuenta de la salida.
#[derive(Default)]
struct Health {
    /// Windows avisó que el dispositivo se cayó (p. ej. bluetooth desconectado).
    failed: AtomicBool,
    /// Vueltas del audio: si deja de subir, el dispositivo se quedó mudo.
    beats: AtomicU32,
}

/// Salida elegida en Ajustes (None = predeterminado). La usan también los
/// avisos y timbres, no solo la voz.
static PREFERRED_OUT: Mutex<Option<String>> = Mutex::new(None);

pub fn set_preferred_output(name: Option<String>) {
    if let Ok(mut p) = PREFERRED_OUT.lock() {
        *p = name;
    }
}

/// Abre la salida elegida en Ajustes.
pub fn open_preferred_output() -> Result<Output, String> {
    let name = PREFERRED_OUT.lock().ok().and_then(|p| p.clone());
    open_output(name.as_deref())
}

fn log_err(e: cpal::StreamError) {
    eprintln!("audio: {e}");
}

fn build_in<T: SizedSample + Send + 'static>(
    dev: &cpal::Device,
    cfg: &cpal::StreamConfig,
    ring: Ring,
    max: usize,
    conv: fn(T) -> f32,
) -> Result<cpal::Stream, cpal::BuildStreamError> {
    let ch = cfg.channels.max(1) as usize;
    dev.build_input_stream(
        cfg,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            let Ok(mut q) = ring.lock() else { return };
            for frame in data.chunks(ch) {
                let s: f32 = frame.iter().map(|&x| conv(x)).sum::<f32>() / ch as f32;
                q.push_back(s);
            }
            let extra = q.len().saturating_sub(max);
            q.drain(..extra);
        },
        log_err,
        None,
    )
}

fn build_out<T: SizedSample + Send + 'static>(
    dev: &cpal::Device,
    cfg: &cpal::StreamConfig,
    ring: Ring,
    health: Arc<Health>,
    conv: fn(f32) -> T,
) -> Result<cpal::Stream, cpal::BuildStreamError> {
    let ch = cfg.channels.max(1) as usize;
    let alive = health.clone();
    dev.build_output_stream(
        cfg,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            alive.beats.fetch_add(1, Ordering::Relaxed);
            let mut q = ring.lock().ok();
            for frame in data.chunks_mut(ch) {
                let s = q.as_mut().and_then(|q| q.pop_front()).unwrap_or(0.0).clamp(-1.0, 1.0);
                let v = conv(s);
                for x in frame.iter_mut() {
                    *x = v;
                }
            }
        },
        move |e| {
            log_err(e);
            health.failed.store(true, Ordering::Relaxed);
        },
        None,
    )
}

/// Nombre que muestra la app para usar el dispositivo predeterminado de Windows.
pub const DEFAULT_DEVICE: &str = "Predeterminado del sistema";

pub fn list_inputs() -> Vec<String> {
    let mut v = vec![DEFAULT_DEVICE.to_owned()];
    if let Ok(devs) = cpal::default_host().input_devices() {
        v.extend(devs.filter_map(|d| d.name().ok()));
    }
    v
}

pub fn list_outputs() -> Vec<String> {
    let mut v = vec![DEFAULT_DEVICE.to_owned()];
    if let Ok(devs) = cpal::default_host().output_devices() {
        let mut names: Vec<String> = devs.filter_map(|d| d.name().ok()).collect();
        // Los de manos libres al final: casi nunca son los que se quieren
        names.sort_by_key(|n| is_hands_free(n));
        v.extend(names);
    }
    v
}

/// ¿Es el modo llamada (manos libres) de unos audífonos o corneta bluetooth?
/// Ese modo suena en calidad de teléfono y, mientras está abierto, Windows
/// calla todo lo que suena por el modo estéreo del mismo aparato.
pub fn is_hands_free(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains("hands-free") || n.contains("handsfree") || n.contains("manos libres")
}

/// Aviso para Ajustes → Voz y video según los dispositivos elegidos.
/// Recibe los nombres reales (ya resueltos con [`resolved_name`]).
pub fn device_hint(input: Option<&str>, output: Option<&str>) -> &'static str {
    if input.is_some_and(is_hands_free) {
        "El micrófono del bluetooth pasa tus audífonos al modo llamada: todo suena en calidad de teléfono y se callan el juego y los demás programas. Si tienes otro micrófono, úsalo."
    } else if output.is_some_and(is_hands_free) {
        "Esta salida es el modo llamada del bluetooth: suena en calidad de teléfono y calla el juego y los demás programas. Elige la versión «Stereo» o «Predeterminado del sistema»."
    } else {
        ""
    }
}

/// Graba lo que está sonando por una salida (todo el PC: videos, música, juegos
/// y la propia app). Windows lo permite abriendo la salida como si fuera un
/// micrófono ("loopback"). El cancelador de eco lo usa como referencia.
pub fn open_loopback(output: Option<&str>) -> Result<Input, String> {
    let dev = pick(output, false).ok_or("No hay salida de audio")?;
    let sup = dev.default_output_config().map_err(|e| format!("Salida: {e}"))?;
    let rate = sup.sample_rate().0;
    let cfg: cpal::StreamConfig = sup.config();
    let ring: Ring = Arc::new(Mutex::new(VecDeque::with_capacity(rate as usize / 2)));
    let max = rate as usize / 2;
    let stream = match sup.sample_format() {
        SampleFormat::F32 => build_in::<f32>(&dev, &cfg, ring.clone(), max, |x| x),
        SampleFormat::I16 => build_in::<i16>(&dev, &cfg, ring.clone(), max, |x| x as f32 / 32768.0),
        SampleFormat::I32 => build_in::<i32>(&dev, &cfg, ring.clone(), max, |x| x as f32 / 2147483648.0),
        other => return Err(format!("Formato no soportado: {other:?}")),
    }
    .map_err(|e| format!("No se pudo escuchar la salida: {e}"))?;
    stream.play().map_err(|e| format!("No se pudo escuchar la salida: {e}"))?;
    Ok(Input { _stream: stream, ring, rate })
}

/// El dispositivo que de verdad se abriría con lo elegido (None = predeterminado).
pub fn resolved_name(name: Option<&str>, input: bool) -> Option<String> {
    pick(name, input).and_then(|d| d.name().ok())
}

fn pick(name: Option<&str>, input: bool) -> Option<cpal::Device> {
    let host = cpal::default_host();
    if let Some(n) = name.filter(|n| *n != DEFAULT_DEVICE) {
        let found = if input {
            host.input_devices().ok().and_then(|mut d| d.find(|x| x.name().is_ok_and(|x| x == n)))
        } else {
            host.output_devices().ok().and_then(|mut d| d.find(|x| x.name().is_ok_and(|x| x == n)))
        };
        if found.is_some() {
            return found;
        }
    }
    if input { host.default_input_device() } else { host.default_output_device() }
}

pub fn open_input(name: Option<&str>) -> Result<Input, String> {
    let dev = pick(name, true).ok_or("No se encontró ningún micrófono")?;
    let sup = dev.default_input_config().map_err(|e| format!("Micrófono: {e}"))?;
    let rate = sup.sample_rate().0;
    let cfg: cpal::StreamConfig = sup.config();
    let ring: Ring = Arc::new(Mutex::new(VecDeque::with_capacity(rate as usize / 2)));
    let max = rate as usize / 2; // como mucho medio segundo guardado
    let stream = match sup.sample_format() {
        SampleFormat::F32 => build_in::<f32>(&dev, &cfg, ring.clone(), max, |x| x),
        SampleFormat::I16 => build_in::<i16>(&dev, &cfg, ring.clone(), max, |x| x as f32 / 32768.0),
        SampleFormat::U16 => build_in::<u16>(&dev, &cfg, ring.clone(), max, |x| (x as f32 - 32768.0) / 32768.0),
        SampleFormat::I32 => build_in::<i32>(&dev, &cfg, ring.clone(), max, |x| x as f32 / 2147483648.0),
        other => return Err(format!("Formato de micrófono no soportado: {other:?}")),
    }
    .map_err(|e| format!("No se pudo abrir el micrófono: {e}"))?;
    stream.play().map_err(|e| format!("No se pudo iniciar el micrófono: {e}"))?;
    Ok(Input { _stream: stream, ring, rate })
}

pub fn open_output(name: Option<&str>) -> Result<Output, String> {
    let dev = pick(name, false).ok_or("No se encontraron altavoces ni audífonos")?;
    let sup = dev.default_output_config().map_err(|e| format!("Altavoces: {e}"))?;
    let rate = sup.sample_rate().0;
    let cfg: cpal::StreamConfig = sup.config();
    let ring: Ring = Arc::new(Mutex::new(VecDeque::with_capacity(rate as usize / 4)));
    let health = Arc::new(Health::default());
    let f = health.clone();
    let stream = match sup.sample_format() {
        SampleFormat::F32 => build_out::<f32>(&dev, &cfg, ring.clone(), f, |x| x),
        SampleFormat::I16 => build_out::<i16>(&dev, &cfg, ring.clone(), f, |x| (x * 32767.0) as i16),
        SampleFormat::U16 => build_out::<u16>(&dev, &cfg, ring.clone(), f, |x| (x * 32767.0 + 32768.0) as u16),
        SampleFormat::I32 => build_out::<i32>(&dev, &cfg, ring.clone(), f, |x| (x as f64 * 2147483647.0) as i32),
        other => return Err(format!("Formato de altavoz no soportado: {other:?}")),
    }
    .map_err(|e| format!("No se pudieron abrir los altavoces: {e}"))?;
    stream.play().map_err(|e| format!("No se pudo iniciar el audio: {e}"))?;
    let device = dev.name().unwrap_or_default();
    Ok(Output { _stream: stream, ring, rate, device, health, seen: AtomicU32::new(0) })
}

/// Muestras a cada lado que mira el filtro al cambiar de frecuencia.
const HALF: usize = 16;
/// Posiciones intermedias precalculadas del filtro.
const PHASES: usize = 256;

/// Cambia la frecuencia de muestreo (p. ej. 44,1 kHz ↔ 48 kHz) con un filtro
/// sinc con ventana: suena limpio. La interpolación lineal de antes apagaba los
/// agudos y metía un zumbido metálico. A 48 kHz no hace nada.
pub struct Resampler {
    step: f64,
    pos: f64,
    buf: Vec<f32>,
    /// table[fase][tap]: peso de cada muestra vecina.
    table: Vec<[f32; 2 * HALF]>,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let step = from as f64 / to as f64;
        // Al bajar de frecuencia se corta antes (que no se cuelen agudos falsos)
        let cutoff = (1.0 / step).min(1.0) * 0.85;
        let table = (0..PHASES)
            .map(|p| {
                let frac = p as f64 / PHASES as f64;
                let mut taps = [0f32; 2 * HALF];
                for (j, t) in taps.iter_mut().enumerate() {
                    // distancia de la muestra j (de -HALF+1 a HALF) al punto buscado
                    let x = j as f64 - (HALF as f64 - 1.0) - frac;
                    let w = x / HALF as f64;
                    let window = if w.abs() >= 1.0 {
                        0.0
                    } else {
                        0.42 + 0.5 * (std::f64::consts::PI * w).cos() + 0.08 * (2.0 * std::f64::consts::PI * w).cos()
                    };
                    let arg = std::f64::consts::PI * cutoff * x;
                    let sinc = if arg.abs() < 1e-9 { 1.0 } else { arg.sin() / arg };
                    *t = (cutoff * sinc * window) as f32;
                }
                // Que un sonido parejo salga igual (ganancia 1)
                let sum: f32 = taps.iter().sum();
                for t in taps.iter_mut() {
                    *t /= sum;
                }
                taps
            })
            .collect();
        Self { step, pos: (HALF - 1) as f64, buf: vec![0.0; HALF - 1], table }
    }

    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if input.is_empty() {
            return;
        }
        if self.step == 1.0 {
            out.extend_from_slice(input);
            return;
        }
        self.buf.extend_from_slice(input);
        // Cada salida necesita HALF muestras hacia adelante
        while (self.pos as usize) + HALF < self.buf.len() {
            let i = self.pos as usize;
            let phase = (((self.pos - i as f64) * PHASES as f64) as usize).min(PHASES - 1);
            let taps = &self.table[phase];
            let start = i + 1 - HALF;
            let s: f32 = self.buf[start..start + 2 * HALF].iter().zip(taps.iter()).map(|(x, t)| x * t).sum();
            out.push(s);
            self.pos += self.step;
        }
        // Se guarda solo lo que todavía hace falta
        let keep_from = (self.pos as usize).saturating_sub(HALF - 1);
        self.buf.drain(..keep_from);
        self.pos -= keep_from as f64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resample_lengths() {
        let mut r = Resampler::new(44_100, 48_000);
        let mut out = Vec::new();
        for _ in 0..100 {
            r.process(&[0.5; 441], &mut out);
        }
        // 44100 muestras → ~48000 (menos lo que el filtro espera por delante)
        assert!((out.len() as i64 - 48_000).abs() <= 20, "{}", out.len());
        assert!(out[40..].iter().all(|&x| (x - 0.5).abs() < 1e-4));

        let mut r = Resampler::new(48_000, 48_000);
        let mut out = Vec::new();
        r.process(&[1.0, 2.0], &mut out);
        assert_eq!(out, vec![1.0, 2.0]);
    }

    /// Un tono de voz pasa entero (sin perder volumen) y un tono demasiado agudo
    /// para la frecuencia de destino se elimina (no vuelve como zumbido falso).
    #[test]
    fn resample_keeps_voice_and_removes_aliases() {
        let level = |from: u32, to: u32, hz: f32| {
            let mut r = Resampler::new(from, to);
            let mut out = Vec::new();
            let input: Vec<f32> = (0..from).map(|i| (i as f32 * hz * 6.2831855 / from as f32).sin() * 0.5).collect();
            for chunk in input.chunks(441) {
                r.process(chunk, &mut out);
            }
            let tail = &out[out.len() / 2..];
            (tail.iter().map(|s| s * s).sum::<f32>() / tail.len() as f32).sqrt()
        };
        // 1 kHz de 44,1 a 48 kHz: el mismo nivel (seno de 0,5 → RMS 0,354)
        assert!((level(44_100, 48_000, 1000.0) - 0.354).abs() < 0.02);
        // 23 kHz de 48 a 44,1 kHz: no cabe (máx. 22 kHz) y tiene que desaparecer
        assert!(level(48_000, 44_100, 23_000.0) < 0.05, "{}", level(48_000, 44_100, 23_000.0));
    }

    #[test]
    fn warns_about_bluetooth_hands_free() {
        let hf = "Auriculares con micrófono (X-GO Hands-Free AG Audio)";
        let stereo = "Auriculares (X-GO Stereo)";
        assert!(is_hands_free(hf) && is_hands_free("Headset (Buds Hands-Free)"));
        assert!(!is_hands_free(stereo) && !is_hands_free("Altavoces (Realtek(R) Audio)"));
        assert_eq!(device_hint(Some("Micrófono (USB)"), Some(stereo)), "");
        assert!(device_hint(Some("Micrófono (USB)"), Some(hf)).contains("Stereo"));
        // Con el micrófono del bluetooth el aviso es sobre el micrófono
        assert!(device_hint(Some("Micrófono (X-GO Hands-Free AG Audio)"), Some(hf)).contains("micrófono"));
    }
}
