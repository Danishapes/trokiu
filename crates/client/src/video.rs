//! Video: cámara y pantalla compartida.
//!
//!   cámara / pantalla → escalar → H.264 (OpenH264) → trozos → motor de voz (cifra y envía)
//!   trozos que llegan → armar la imagen → H.264 → RGBA → mosaico de la sala
//!
//! La captura solo existe mientras está encendida: apagada no gasta nada.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

#[cfg(windows)]
use image::{ImageBuffer, Rgb};
use image::{RgbImage, imageops::FilterType};
use openh264::{
    OpenH264API,
    decoder::Decoder,
    encoder::{Encoder, EncoderConfig},
    formats::{RgbSliceU8, YUVBuffer, YUVSource},
};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use tokio::sync::mpsc::UnboundedSender;
use trokiu_proto::voice::{self, FLAG_KEYFRAME, STREAM_CAMERA, STREAM_SCREEN};

use crate::voice::VoiceCmd;

pub enum VideoCmd {
    /// Entraste a una sala: tu id (para tu propia vista previa).
    Joined { me: u32 },
    /// Saliste de la sala: apagar todo.
    Left,
    Camera(bool),
    /// None = dejar de compartir.
    Screen(Option<ScreenPick>),
    /// Alguien pidió una imagen completa.
    Keyframe,
    /// Paquete de video que llegó (autor, cuerpo descifrado).
    Packet(u32, Vec<u8>),
}

pub enum VideoEvent {
    /// Hay imágenes nuevas: recogerlas con [`take_frames`].
    Frames,
    NeedKeyframe { user: u32 },
    Stopped { camera: bool, screen: bool },
    Error(String),
}

/// Solo la última imagen de cada video espera a la pantalla. Antes cada imagen
/// iba a la cola de la ventana: si la ventana dibujaba más lento de lo que
/// llegaban, la cola crecía y el video iba cada vez más atrasado.
static LATEST: Mutex<Option<HashMap<(u32, u8), SharedPixelBuffer<Rgba8Pixel>>>> = Mutex::new(None);
static PENDING: AtomicBool = AtomicBool::new(false);

fn push_frame(emit: &(dyn Fn(VideoEvent) + Send + Sync), user: u32, stream: u8, buf: SharedPixelBuffer<Rgba8Pixel>) {
    if let Ok(mut m) = LATEST.lock() {
        m.get_or_insert_with(HashMap::new).insert((user, stream), buf);
    }
    // Un solo aviso hasta que la ventana recoja lo que hay
    if !PENDING.swap(true, Ordering::AcqRel) {
        emit(VideoEvent::Frames);
    }
}

/// Las imágenes más recientes de cada video (y vacía la espera).
pub fn take_frames() -> Vec<((u32, u8), SharedPixelBuffer<Rgba8Pixel>)> {
    PENDING.store(false, Ordering::Release);
    LATEST.lock().ok().and_then(|mut m| m.take()).map(|m| m.into_iter().collect()).unwrap_or_default()
}

struct Capture {
    stop: Arc<AtomicBool>,
    keyframe: Arc<AtomicBool>,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Imagen a medio llegar.
struct Assembly {
    frame: u32,
    parts: Vec<Option<Vec<u8>>>,
    got: usize,
    keyframe: bool,
}

struct Incoming {
    asm: Option<Assembly>,
    dec: Option<Decoder>,
    /// Hasta que llegue una imagen completa no se puede decodificar.
    waiting_key: bool,
    last_ask: Option<Instant>,
    /// Número de la última imagen completa: si la siguiente no es la que sigue,
    /// se perdió una entera y hay que esperar una completa (si no, se ve corrupta).
    last_done: Option<u32>,
}

pub fn spawn(rx: Receiver<VideoCmd>, voice_tx: UnboundedSender<VoiceCmd>, emit: impl Fn(VideoEvent) + Send + Sync + 'static) {
    let emit = Arc::new(emit);
    let _ = thread::Builder::new().name("trokiu-video".into()).spawn(move || {
        let mut me = 0u32;
        let mut camera: Option<Capture> = None;
        let mut screen: Option<Capture> = None;
        let mut incoming: HashMap<(u32, u8), Incoming> = HashMap::new();
        loop {
            let cmd = match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(c) => c,
                Err(RecvTimeoutError::Timeout) => {
                    // ¿Se cerró sola alguna captura (cámara desconectada, error)?
                    let cam_dead = camera.as_ref().is_some_and(|c| c.stop.load(Ordering::Relaxed));
                    let scr_dead = screen.as_ref().is_some_and(|c| c.stop.load(Ordering::Relaxed));
                    if cam_dead {
                        camera = None;
                    }
                    if scr_dead {
                        screen = None;
                    }
                    if cam_dead || scr_dead {
                        emit(VideoEvent::Stopped { camera: cam_dead, screen: scr_dead });
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            };
            match cmd {
                VideoCmd::Joined { me: id } => me = id,
                VideoCmd::Left => {
                    camera = None;
                    screen = None;
                    incoming.clear();
                    take_frames();
                }
                VideoCmd::Camera(on) => {
                    camera = None;
                    if on {
                        camera = Some(start_capture(STREAM_CAMERA, None, me, voice_tx.clone(), emit.clone()));
                    }
                }
                VideoCmd::Screen(pick) => {
                    screen = None;
                    if let Some(p) = pick {
                        screen = Some(start_capture(STREAM_SCREEN, Some(p), me, voice_tx.clone(), emit.clone()));
                    }
                }
                VideoCmd::Keyframe => {
                    for c in [&camera, &screen].into_iter().flatten() {
                        c.keyframe.store(true, Ordering::Relaxed);
                    }
                }
                VideoCmd::Packet(sender, body) => {
                    let Some((sender2, part)) = voice::parse_video_s2c(&body) else { continue };
                    if sender2 != sender {
                        continue;
                    }
                    let key = (sender, part.stream);
                    let inc = incoming.entry(key).or_insert_with(|| Incoming {
                        asm: None,
                        dec: None,
                        waiting_key: true,
                        last_ask: None,
                        last_done: None,
                    });
                    if let Some(done) = assemble(inc, &part) {
                        let ok = decode(inc, &done.0, done.1, |buf| push_frame(&*emit, sender, part.stream, buf));
                        if !ok && inc.last_ask.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
                            inc.last_ask = Some(Instant::now());
                            emit(VideoEvent::NeedKeyframe { user: sender });
                        }
                    }
                }
            }
        }
    });
}

/// Junta los trozos. Devuelve la imagen completa (datos, ¿completa?) cuando está lista.
fn assemble(inc: &mut Incoming, p: &voice::VideoPart) -> Option<(Vec<u8>, bool)> {
    let fresh = match &inc.asm {
        Some(a) if a.frame == p.frame => false,
        Some(a) if p.frame.wrapping_sub(a.frame) > u32::MAX / 2 => return None, // trozo viejo
        Some(_) => {
            // Empezó otra imagen sin terminar la anterior: se perdió algo
            inc.waiting_key = true;
            true
        }
        None => true,
    };
    if fresh {
        // ¿Faltó una imagen entera entre la anterior y esta?
        if inc.last_done.is_some_and(|d| p.frame != d.wrapping_add(1)) && p.flags & FLAG_KEYFRAME == 0 {
            inc.waiting_key = true;
        }
        inc.asm = Some(Assembly {
            frame: p.frame,
            parts: vec![None; p.parts as usize],
            got: 0,
            keyframe: p.flags & FLAG_KEYFRAME != 0,
        });
    }
    let a = inc.asm.as_mut()?;
    if a.parts.len() != p.parts as usize {
        return None;
    }
    let slot = &mut a.parts[p.part as usize];
    if slot.is_none() {
        *slot = Some(p.data.to_vec());
        a.got += 1;
    }
    if a.got < a.parts.len() {
        return None;
    }
    let a = inc.asm.take()?;
    inc.last_done = Some(a.frame);
    let data: Vec<u8> = a.parts.into_iter().flatten().flatten().collect();
    Some((data, a.keyframe))
}

/// Decodifica una imagen H.264. Devuelve false si hace falta pedir una completa.
fn decode(inc: &mut Incoming, data: &[u8], keyframe: bool, mut out: impl FnMut(SharedPixelBuffer<Rgba8Pixel>)) -> bool {
    if inc.waiting_key && !keyframe {
        return false;
    }
    if keyframe {
        inc.waiting_key = false;
    }
    if inc.dec.is_none() {
        inc.dec = Decoder::new().ok();
    }
    let Some(dec) = inc.dec.as_mut() else { return false };
    match dec.decode(data) {
        Ok(Some(yuv)) => {
            let (w, h) = yuv.dimensions();
            let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
            yuv.write_rgba8(buf.make_mut_bytes());
            out(buf);
            true
        }
        Ok(None) => true,
        Err(_) => {
            inc.waiting_key = true;
            inc.dec = None;
            false
        }
    }
}

/// Pasa una imagen RGB a un tamaño máximo, con ancho y alto pares (lo exige H.264).
fn fit(img: RgbImage, max_w: u32, max_h: u32) -> RgbImage {
    let (w, h) = img.dimensions();
    let k = (max_w as f32 / w as f32).min(max_h as f32 / h as f32).min(1.0);
    let nw = (((w as f32 * k) as u32) / 2 * 2).max(2);
    let nh = (((h as f32 * k) as u32) / 2 * 2).max(2);
    if nw == w && nh == h { img } else { image::imageops::resize(&img, nw, nh, FilterType::Triangle) }
}

/// Tu propia vista previa, a la misma resolución que ven los demás (sin achicar:
/// achicarla y estirarla después era lo que la hacía ver pixelada).
fn preview(img: &RgbImage) -> SharedPixelBuffer<Rgba8Pixel> {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(img.width(), img.height());
    for (d, s) in buf.make_mut_slice().iter_mut().zip(img.pixels()) {
        *d = Rgba8Pixel { r: s[0], g: s[1], b: s[2], a: 255 };
    }
    buf
}

/// La red se saltó una imagen (subida lenta): la próxima tiene que ir completa.
pub static FORCE_KEY: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];

/// Cámara en 720p a 30 (Ajustes → Voz y video); si no, 360p a 15.
pub static CAMERA_HD: AtomicBool = AtomicBool::new(false);

/// Qué pantalla o ventana compartir, y con qué calidad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenPick {
    pub window: bool,
    pub id: u32,
    /// 0 720p 30 · 1 1080p 30 · 2 1080p 60 · 3 1440p 60 · 4 original 60 (hasta 4K)
    pub quality: u8,
}

/// Una pantalla o ventana que se puede compartir (con miniatura).
pub struct ScreenSource {
    pub pick: ScreenPick,
    pub title: String,
    pub detail: String,
    pub thumb: SharedPixelBuffer<Rgba8Pixel>,
}

fn start_capture(
    stream: u8,
    pick: Option<ScreenPick>,
    me: u32,
    voice_tx: UnboundedSender<VoiceCmd>,
    emit: Arc<dyn Fn(VideoEvent) + Send + Sync>,
) -> Capture {
    let stop = Arc::new(AtomicBool::new(false));
    let keyframe = Arc::new(AtomicBool::new(true));
    let (stop2, key2) = (stop.clone(), keyframe.clone());
    let name = if stream == STREAM_CAMERA { "trokiu-camara" } else { "trokiu-pantalla" };
    let _ = thread::Builder::new().name(name.into()).spawn(move || {
        if let Err(e) = capture_loop(stream, pick, me, &voice_tx, &*emit, &stop2, &key2) {
            emit(VideoEvent::Error(e));
        }
        stop2.store(true, Ordering::Relaxed);
    });
    Capture { stop, keyframe }
}

fn capture_loop(
    stream: u8,
    pick: Option<ScreenPick>,
    me: u32,
    voice_tx: &UnboundedSender<VoiceCmd>,
    emit: &(dyn Fn(VideoEvent) + Send + Sync),
    stop: &AtomicBool,
    keyframe: &AtomicBool,
) -> Result<(), String> {
    let (fps, max_w, max_h, bitrate) = match pick {
        None if CAMERA_HD.load(Ordering::Relaxed) => (30u32, 1280, 720, 2_000_000),
        None => (15u32, 640, 360, 600_000),
        Some(p) => match p.quality {
            0 => (30, 1280, 720, 3_000_000),
            2 => (60, 1920, 1080, 8_000_000),
            3 => (60, 2560, 1440, 12_000_000),
            4 => (60, 3840, 2160, 16_000_000),
            _ => (30, 1920, 1080, 5_000_000),
        },
    };
    let is_screen = pick.is_some();
    let mut source = source::open(stream, pick)?;
    let mut encoder: Option<(Encoder, u32, u32)> = None;
    let mut frame_no = 0u32;
    let mut last_key = Instant::now();
    let period = Duration::from_millis(1000 / fps as u64);
    while !stop.load(Ordering::Relaxed) {
        let t0 = Instant::now();
        let img = fit(source.grab()?, max_w, max_h);
        let (w, h) = img.dimensions();
        // Encoder nuevo si cambió el tamaño (p. ej. otra resolución de pantalla)
        if encoder.as_ref().is_none_or(|e| e.1 != w || e.2 != h) {
            use openh264::encoder::{BitRate, FrameRate, QpRange, RateControlMode, UsageType};
            let mut cfg = EncoderConfig::new().bitrate(BitRate::from_bps(bitrate)).max_frame_rate(FrameRate::from_hz(fps as f32));
            if is_screen {
                // Modo para pantallas: letras nítidas. El tope de QP evita los
                // "cuadritos" cuando cambia mucho la imagen (gasta un poco más de red).
                cfg = cfg
                    .usage_type(UsageType::ScreenContentRealTime)
                    .rate_control_mode(RateControlMode::Bitrate)
                    .qp(QpRange::new(10, 36));
            } else {
                cfg = cfg.qp(QpRange::new(10, 42));
            }
            let enc = Encoder::with_api_config(OpenH264API::from_source(), cfg).map_err(|e| format!("H.264: {e}"))?;
            encoder = Some((enc, w, h));
            keyframe.store(true, Ordering::Relaxed);
        }
        let (enc, _, _) = encoder.as_mut().expect("recién creado");
        // Imagen completa al empezar, cuando la piden, y cada tanto por si se perdió algo
        // (en pantallas cada 8 s: una imagen completa de 1080p pesa mucho y baja la nitidez)
        let every = if is_screen { Duration::from_secs(8) } else { Duration::from_secs(3) };
        let key = keyframe.swap(false, Ordering::Relaxed) || FORCE_KEY[(stream as usize).min(1)].swap(false, Ordering::Relaxed) || last_key.elapsed() > every;
        if key {
            enc.force_intra_frame();
            last_key = Instant::now();
        }
        let yuv = YUVBuffer::from_rgb_source(RgbSliceU8::new(img.as_raw(), (w as usize, h as usize)));
        let bits = enc.encode(&yuv).map_err(|e| format!("H.264: {e}"))?.to_vec();
        if !bits.is_empty() {
            let parts = voice::split_frame(stream, frame_no, if key { FLAG_KEYFRAME } else { 0 }, &bits);
            frame_no = frame_no.wrapping_add(1);
            if voice_tx.send(VoiceCmd::SendVideo(parts)).is_err() {
                return Ok(());
            }
        }
        // Tu propia vista previa
        push_frame(emit, me, stream, preview(&img));
        let spent = t0.elapsed();
        if spent < period {
            thread::sleep(period - spent);
        }
    }
    Ok(())
}

/// Lista de pantallas y ventanas para el selector.
pub fn list_sources() -> Vec<ScreenSource> {
    source::list()
}

// ---------- de dónde salen las imágenes ----------

#[cfg(windows)]
mod source {
    use super::*;

    pub enum Source {
        Camera(Box<nokhwa::Camera>),
        Screen(xcap::Monitor),
        Window(xcap::Window),
    }

    fn thumb(img: xcap::image::RgbaImage) -> SharedPixelBuffer<Rgba8Pixel> {
        let (w, h) = (img.width().max(1), img.height().max(1));
        let (tw, th) = if w * 9 > h * 16 { (240, (240 * h / w).max(1)) } else { ((135 * w / h).max(1), 135) };
        let small = xcap::image::imageops::resize(&img, tw, th, xcap::image::imageops::FilterType::Triangle);
        SharedPixelBuffer::clone_from_slice(small.as_raw(), small.width(), small.height())
    }

    /// Pantallas y ventanas que se pueden compartir, con miniatura.
    pub fn list() -> Vec<ScreenSource> {
        let mut out = Vec::new();
        if let Ok(ms) = xcap::Monitor::all() {
            for (i, m) in ms.into_iter().enumerate() {
                let (w, h) = (m.width().unwrap_or(0), m.height().unwrap_or(0));
                let Ok(img) = m.capture_image() else { continue };
                let primary = m.is_primary().unwrap_or(false);
                out.push(ScreenSource {
                    pick: ScreenPick { window: false, id: m.id().unwrap_or(i as u32), quality: 1 },
                    title: format!("Pantalla {}{}", i + 1, if primary { " (principal)" } else { "" }),
                    detail: format!("{w}×{h}"),
                    thumb: thumb(img),
                });
            }
        }
        if let Ok(ws) = xcap::Window::all() {
            for w in ws {
                if w.is_minimized().unwrap_or(true) || w.width().unwrap_or(0) < 200 || w.height().unwrap_or(0) < 120 {
                    continue;
                }
                let title = w.title().unwrap_or_default();
                if title.trim().is_empty() || title == "Trokiu" {
                    continue;
                }
                let Ok(img) = w.capture_image() else { continue };
                out.push(ScreenSource {
                    pick: ScreenPick { window: true, id: w.id().unwrap_or(0), quality: 1 },
                    detail: w.app_name().unwrap_or_default(),
                    title,
                    thumb: thumb(img),
                });
                if out.len() >= 24 {
                    break;
                }
            }
        }
        out
    }

    pub fn open(stream: u8, pick: Option<ScreenPick>) -> Result<Source, String> {
        if stream == STREAM_CAMERA {
            use nokhwa::{
                pixel_format::RgbFormat,
                utils::{CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType, Resolution},
            };
            // 720p: lo más parecido a 1280×720 a 30 que tenga la cámara
            let want = if super::CAMERA_HD.load(Ordering::Relaxed) {
                RequestedFormatType::Closest(CameraFormat::new(Resolution::new(1280, 720), FrameFormat::MJPEG, 30))
            } else {
                RequestedFormatType::AbsoluteHighestFrameRate
            };
            let fmt = RequestedFormat::new::<RgbFormat>(want);
            // Si la cámara no da ese formato, la de siempre
            let mut cam = nokhwa::Camera::new(CameraIndex::Index(0), fmt)
                .or_else(|_| {
                    let plain = RequestedFormat::new::<RgbFormat>(RequestedFormatType::AbsoluteHighestFrameRate);
                    nokhwa::Camera::new(CameraIndex::Index(0), plain)
                })
                .map_err(|e| format!("No se encontró cámara: {e}"))?;
            cam.open_stream().map_err(|e| format!("No se pudo abrir la cámara: {e}"))?;
            Ok(Source::Camera(Box::new(cam)))
        } else {
            let p = pick.ok_or("Elige qué compartir")?;
            if p.window {
                let ws = xcap::Window::all().map_err(|e| format!("No se pudo ver la ventana: {e}"))?;
                ws.into_iter().find(|w| w.id().ok() == Some(p.id)).map(Source::Window).ok_or_else(|| "Esa ventana ya no existe".into())
            } else {
                let ms = xcap::Monitor::all().map_err(|e| format!("No se pudo ver la pantalla: {e}"))?;
                let i = ms.iter().position(|m| m.id().ok() == Some(p.id)).unwrap_or(0);
                ms.into_iter().nth(i).map(Source::Screen).ok_or_else(|| "No hay pantallas".into())
            }
        }
    }

    impl Source {
        pub fn grab(&mut self) -> Result<RgbImage, String> {
            match self {
                Source::Camera(cam) => {
                    let frame = cam.frame().map_err(|e| format!("Cámara: {e}"))?;
                    let res = frame.resolution();
                    let rgb = frame
                        .decode_image::<nokhwa::pixel_format::RgbFormat>()
                        .map_err(|e| format!("Cámara: {e}"))?;
                    ImageBuffer::<Rgb<u8>, Vec<u8>>::from_raw(res.width(), res.height(), rgb.into_raw())
                        .ok_or_else(|| "Imagen de cámara rara".into())
                }
                Source::Screen(_) | Source::Window(_) => {
                    let img = match self {
                        Source::Screen(m) => m.capture_image().map_err(|e| format!("Pantalla: {e}"))?,
                        Source::Window(w) => w.capture_image().map_err(|_| "La ventana se cerró o se minimizó".to_string())?,
                        Source::Camera(_) => unreachable!(),
                    };
                    let (w, h) = (img.width(), img.height());
                    let rgba = img.into_raw();
                    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
                    for px in rgba.chunks_exact(4) {
                        rgb.extend_from_slice(&px[..3]);
                    }
                    ImageBuffer::from_raw(w, h, rgb).ok_or_else(|| "Imagen de pantalla rara".into())
                }
            }
        }
    }
}

#[cfg(not(windows))]
mod source {
    use super::*;

    pub struct Source;

    pub fn list() -> Vec<ScreenSource> {
        Vec::new()
    }

    pub fn open(_stream: u8, _pick: Option<ScreenPick>) -> Result<Source, String> {
        Err("La cámara y la pantalla solo están disponibles en Windows por ahora".into())
    }

    impl Source {
        pub fn grab(&mut self) -> Result<RgbImage, String> {
            Err(String::new())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Codifica imágenes sintéticas, las parte, las mezcla y las vuelve a armar y decodificar.
    #[test]
    fn encode_split_assemble_decode() {
        let (w, h) = (320u32, 180u32);
        let cfg = EncoderConfig::new();
        let mut enc = Encoder::with_api_config(OpenH264API::from_source(), cfg).unwrap();
        let mut inc = Incoming { asm: None, dec: None, waiting_key: true, last_ask: None, last_done: None };
        let mut decoded = 0;
        for n in 0..5u32 {
            let img = RgbImage::from_fn(w, h, |x, y| image::Rgb([(x + n * 10) as u8, y as u8, 128]));
            if n == 0 {
                enc.force_intra_frame();
            }
            let yuv = YUVBuffer::from_rgb_source(RgbSliceU8::new(img.as_raw(), (w as usize, h as usize)));
            let bits = enc.encode(&yuv).unwrap().to_vec();
            let mut pkts = voice::split_frame(STREAM_CAMERA, n, if n == 0 { FLAG_KEYFRAME } else { 0 }, &bits);
            pkts.reverse(); // llegan desordenados
            for p in pkts {
                let body = voice::audio_s2c_from_c2s(7, &p);
                let (_, part) = voice::parse_video_s2c(&body).unwrap();
                if let Some((data, key)) = assemble(&mut inc, &part) {
                    assert!(decode(&mut inc, &data, key, |buf| {
                        assert_eq!((buf.width(), buf.height()), (w, h));
                        decoded += 1;
                    }));
                }
            }
        }
        assert!(decoded >= 4, "solo se decodificaron {decoded}");
    }

    /// Si se pierde una imagen entera, no se decodifica lo que sigue (se vería
    /// corrupto) hasta que llegue una completa.
    #[test]
    fn whole_lost_frame_waits_for_keyframe() {
        let (w, h) = (160u32, 96u32);
        let mut enc = Encoder::with_api_config(OpenH264API::from_source(), EncoderConfig::new()).unwrap();
        let mut inc = Incoming { asm: None, dec: None, waiting_key: true, last_ask: None, last_done: None };
        let mut results = Vec::new();
        for n in 0..6u32 {
            let img = RgbImage::from_fn(w, h, |x, y| image::Rgb([(x + n * 9) as u8, y as u8, 60]));
            let key = n == 0 || n == 5;
            if key {
                enc.force_intra_frame();
            }
            let yuv = YUVBuffer::from_rgb_source(RgbSliceU8::new(img.as_raw(), (w as usize, h as usize)));
            let bits = enc.encode(&yuv).unwrap().to_vec();
            if n == 2 {
                continue; // esta se pierde entera
            }
            for p in voice::split_frame(STREAM_CAMERA, n, if key { FLAG_KEYFRAME } else { 0 }, &bits) {
                let body = voice::audio_s2c_from_c2s(7, &p);
                let (_, part) = voice::parse_video_s2c(&body).unwrap();
                if let Some((data, k)) = assemble(&mut inc, &part) {
                    results.push((n, decode(&mut inc, &data, k, |_| {})));
                }
            }
        }
        assert_eq!(results, vec![(0, true), (1, true), (3, false), (4, false), (5, true)]);
    }

    #[test]
    fn sizes_are_even() {
        let img = fit(RgbImage::new(1921, 1081), 1280, 720);
        assert_eq!(img.width() % 2, 0);
        assert_eq!(img.height() % 2, 0);
        assert!(img.width() <= 1280 && img.height() <= 720);
    }
}
