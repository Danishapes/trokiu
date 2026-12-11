//! Notas de voz: grabar del micrófono (con el mismo filtro de ruido y volumen
//! automático de las llamadas) a Ogg Opus, y reproducir audios del chat.
//!
//! El nombre del archivo lleva la duración ("nota-de-voz-12s.ogg") para poder
//! mostrarla sin bajar el audio.

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use nnnoiseless::DenoiseState;

use crate::{audio, audio::Resampler, ogg_opus, voice_dsp};

/// Tope de una nota (5 minutos).
pub const MAX_SECONDS: u32 = 300;
const RATE: u32 = 48_000;
const FRAME: usize = 960;

/// Cómo va la grabación (lo lee la interfaz).
#[derive(Default, Clone, Copy)]
pub struct Progress {
    pub seconds: f32,
    /// Volumen de los últimos 100 ms (0 a 1).
    pub level: f32,
}

/// Nota terminada.
pub struct Note {
    pub ogg: Vec<u8>,
    pub seconds: u32,
}

/// Grabación en marcha. Se detiene con [`Recorder::finish`] o al soltarla.
pub struct Recorder {
    stop: Arc<AtomicBool>,
    pub progress: Arc<Mutex<Progress>>,
    done: Option<thread::JoinHandle<Result<Note, String>>>,
}

impl Recorder {
    /// `input`: el micrófono elegido en Ajustes (None = el predeterminado).
    pub fn start(input: Option<String>) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new(Progress::default()));
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let (s2, p2) = (stop.clone(), progress.clone());
        let done = thread::Builder::new()
            .name("trokiu-nota-de-voz".into())
            .spawn(move || record(input, &s2, &p2, &ready_tx))
            .map_err(|e| e.to_string())?;
        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Self { stop, progress, done: Some(done) }),
            Ok(Err(e)) => Err(e),
            Err(_) => {
                stop.store(true, Ordering::Relaxed);
                Err("El micrófono no respondió".into())
            }
        }
    }

    pub fn progress(&self) -> Progress {
        self.progress.lock().map(|p| *p).unwrap_or_default()
    }

    /// Termina y devuelve la nota (espera al hilo, que tarda unos milisegundos).
    pub fn finish(mut self) -> Result<Note, String> {
        self.stop.store(true, Ordering::Relaxed);
        match self.done.take().map(|h| h.join()) {
            Some(Ok(r)) => r,
            _ => Err("La grabación falló".into()),
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn record(
    input: Option<String>,
    stop: &AtomicBool,
    progress: &Mutex<Progress>,
    ready: &std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<Note, String> {
    let mic = match audio::open_input(input.as_deref()) {
        Ok(m) => m,
        Err(e) => {
            let _ = ready.send(Err(e.clone()));
            return Err(e);
        }
    };
    let _ = ready.send(Ok(()));
    let mut up = Resampler::new(mic.rate, RATE);
    let mut enc = opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip).map_err(|e| e.to_string())?;
    let _ = enc.set_bitrate(opus::Bitrate::Bits(40_000));
    let _ = enc.set_signal(opus::Signal::Voice);
    let mut writer = ogg_opus::Writer::new();
    let mut denoise = DenoiseState::new();
    let mut agc = voice_dsp::Agc::new();
    let (mut raw, mut pcm): (Vec<f32>, Vec<f32>) = (Vec::new(), Vec::new());
    let mut total: u64 = 0;
    let mut peak: f32 = 0.0;
    let mut frames = 0u32;
    let max = (MAX_SECONDS * RATE) as u64;
    loop {
        let stopping = stop.load(Ordering::Relaxed) || total >= max;
        raw.clear();
        if let Ok(mut q) = mic.ring.lock() {
            raw.extend(q.drain(..));
        }
        up.process(&raw, &mut pcm);
        // Al parar, lo que quede se completa con silencio (y un pedazo más: Opus va atrasado)
        if stopping {
            let real = pcm.len();
            total += real as u64;
            pcm.resize(real.div_ceil(FRAME) * FRAME + FRAME, 0.0);
        }
        while pcm.len() >= FRAME {
            let mut frame: Vec<f32> = pcm.drain(..FRAME).collect();
            let mut voiced: f32 = 0.0;
            let mut out = [0f32; nnnoiseless::FRAME_SIZE];
            for half in frame.chunks_mut(nnnoiseless::FRAME_SIZE) {
                let scaled: Vec<f32> = half.iter().map(|x| x * 32767.0).collect();
                voiced = voiced.max(denoise.process_frame(&mut out, &scaled));
                for (d, s) in half.iter_mut().zip(out.iter()) {
                    *d = s / 32767.0;
                }
            }
            agc.process(&mut frame, voiced >= 0.5);
            peak = peak.max(frame.iter().fold(0.0f32, |m, s| m.max(s.abs())));
            let packet = enc.encode_vec_float(&frame, 4000).map_err(|e| e.to_string())?;
            writer.push(packet, FRAME as u64);
            if !stopping {
                total += FRAME as u64;
            }
            frames += 1;
            if frames % 5 == 0 {
                if let Ok(mut p) = progress.lock() {
                    p.seconds = total as f32 / RATE as f32;
                    p.level = (peak * 1.4).min(1.0);
                }
                peak = 0.0;
            }
        }
        if stopping {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let seconds = (total as f32 / RATE as f32).round() as u32;
    Ok(Note { ogg: writer.finish(total), seconds })
}

/// Nombre con el que se sube una nota.
pub fn file_name(seconds: u32) -> String {
    format!("nota-de-voz-{seconds}s.ogg")
}

/// ¿Es una nota de voz? Devuelve su duración en segundos.
pub fn note_seconds(name: &str) -> Option<u32> {
    name.strip_prefix("nota-de-voz-")?.strip_suffix("s.ogg")?.parse().ok()
}

/// ¿Se puede reproducir en el chat?
pub fn playable(name: &str) -> bool {
    let n = name.to_lowercase();
    [".ogg", ".opus", ".mp3", ".wav"].iter().any(|e| n.ends_with(e))
}

/// "1:05"
pub fn clock(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Audio sonando. Se detiene al soltarlo.
pub struct Player {
    stop: Arc<AtomicBool>,
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Reproduce un archivo de audio por la salida elegida. `progress` recibe de 0 a 1
/// cada décima de segundo; `ended` se llama al terminar (o con el error).
pub fn play(
    path: PathBuf,
    progress: impl Fn(f32) + Send + 'static,
    ended: impl FnOnce(Option<String>) + Send + 'static,
) -> Player {
    let stop = Arc::new(AtomicBool::new(false));
    let s2 = stop.clone();
    let _ = thread::Builder::new().name("trokiu-audio-chat".into()).spawn(move || {
        let res = run_player(&path, &s2, &progress);
        ended(res.err());
    });
    Player { stop }
}

fn run_player(path: &std::path::Path, stop: &AtomicBool, progress: &impl Fn(f32)) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|_| "No se pudo abrir el audio".to_string())?;
    let pcm = match ogg_opus::decode(&bytes) {
        Some(p) => p,
        None => crate::clip::decode_limit(bytes, 60 * 60)?,
    };
    if pcm.is_empty() {
        return Err("El audio está vacío".into());
    }
    let out = audio::open_preferred_output()?;
    let mut samples = Vec::with_capacity(pcm.len() * out.rate as usize / RATE as usize + 16);
    Resampler::new(RATE, out.rate).process(&pcm, &mut samples);
    let total = samples.len().max(1);
    let ahead = out.rate as usize / 5; // 200 ms en la cola
    let mut fed = 0;
    loop {
        if stop.load(Ordering::Relaxed) {
            if let Ok(mut q) = out.ring.lock() {
                q.clear();
            }
            return Ok(());
        }
        let queued = out.ring.lock().map(|mut q| {
            let room = ahead.saturating_sub(q.len());
            let end = (fed + room).min(total);
            q.extend(samples[fed..end].iter().copied());
            fed = end;
            q.len()
        });
        let queued = queued.unwrap_or(0);
        progress((fed - queued.min(fed)) as f32 / total as f32);
        if fed >= total && queued == 0 {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(note_seconds(&file_name(12)), Some(12));
        assert_eq!(note_seconds("foto.png"), None);
        assert!(playable("cancion.MP3") && !playable("foto.png"));
        assert_eq!(clock(65), "1:05");
    }
}
