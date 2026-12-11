//! Motor de voz: hilo propio, ciclo de 20 ms.
//!
//!   micrófono → 48 kHz → supresión de ruido (RNNoise) → ¿hablando? → Opus → cifrar → UDP/WS
//!   UDP/WS → descifrar → búfer anti-cortes por persona → Opus → mezclar → altavoces
//!
//! Si nadie habla no se envía nada (ahorra datos y CPU).

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};

use nnnoiseless::DenoiseState;
use tokio::{
    net::UdpSocket,
    sync::mpsc::{UnboundedReceiver, UnboundedSender},
    time::MissedTickBehavior,
};
use trokiu_proto::{
    ClientMsg,
    voice::{self, Crypt, FLAG_SPEAKING, FRAME_SAMPLES, KIND_AUDIO, KIND_PING, SAMPLE_RATE},
};

use crate::{
    audio::{self, Input, Output, Resampler},
    voice_dsp::{self, Agc, rms, soft_clip},
    net::Cmd,
};

pub enum VoiceCmd {
    Start { host: String, port: u16, session: u32, key: [u8; 32], me: u32 },
    Stop,
    /// Te escuchas a ti mismo (sin red) para comprobar micrófono y audífonos.
    MicTest(bool),
    SetMuted(bool),
    SetDeafened(bool),
    SetNoise(bool),
    /// Volumen automático del micrófono (v0.9.6).
    SetAgc(bool),
    /// Cancelación de eco (v0.9.10).
    SetAec(bool),
    /// Micrófono y altavoces elegidos (None = el predeterminado del sistema).
    SetDevices { input: Option<String>, output: Option<String> },
    /// Volumen de una persona para ti (1.0 = normal, hasta 2.0; 0 = silenciada).
    SetVolume { user: u32, gain: f32 },
    /// Paquete de voz o video que llegó por el WebSocket.
    Packet(Vec<u8>),
    /// Trozos de una imagen de video ya codificada, para cifrar y enviar.
    SendVideo(Vec<Vec<u8>>),
    /// Pulsar para hablar (tecla virtual de Windows) y sensibilidad del micrófono
    /// (nivel mínimo, None = automática).
    SetInputMode { ptt: Option<u32>, gate: Option<f32> },
    /// Mandar (o no) el sonido del PC junto con la pantalla compartida.
    ScreenAudio(bool),
    /// Sonido de la mesa de sonidos ya decodificado (48 kHz, mono).
    PlayClip(Vec<f32>),
}

/// Recibe (autor, cuerpo) de cada paquete de video que llega.
pub type VideoSink = Box<dyn Fn(u32, Vec<u8>) + Send>;

pub enum VoiceEvent {
    Speaking { user: u32, on: bool },
    Status(String),
    Error(String),
    Stopped,
    /// Nivel del micrófono (0..1), unas 10 veces por segundo.
    Level(f32),
}

/// Datos de la sesión con el servidor (no existe en la prueba de micrófono).
struct NetSide {
    crypt: Crypt,
    session: u32,
    ctr: u64,
    udp: Option<Arc<UdpSocket>>,
    udp_ok: bool,
    last_udp_pong: Option<Instant>,
    pings: HashMap<u32, Instant>,
    next_ping: u32,
    rtt_ms: Option<f32>,
    net_tx: UnboundedSender<Cmd>,
}

struct Peer {
    jitter: Jitter,
    dec: opus::Decoder,
    speaking: bool,
    last_voice: Instant,
    last_packet: Instant,
}

struct Prefs {
    muted: bool,
    deafened: bool,
    noise: bool,
    agc: bool,
    aec: bool,
    input: Option<String>,
    output: Option<String>,
    volumes: HashMap<u32, f32>,
    ptt: Option<u32>,
    gate: Option<f32>,
}

pub fn spawn(
    rx: UnboundedReceiver<VoiceCmd>,
    net_tx: UnboundedSender<Cmd>,
    emit: impl Fn(VoiceEvent) + Send + 'static,
    on_video: VideoSink,
) {
    std::thread::Builder::new()
        .name("trokiu-voz".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("no se pudo iniciar tokio (voz)");
            rt.block_on(run(rx, net_tx, emit, on_video));
        })
        .expect("no se pudo crear el hilo de voz");
}

async fn run(mut rx: UnboundedReceiver<VoiceCmd>, net_tx: UnboundedSender<Cmd>, emit: impl Fn(VoiceEvent), on_video: VideoSink) {
    let mut prefs =
        Prefs { muted: false, deafened: false, noise: true, agc: true, aec: true, input: None, output: None, volumes: HashMap::new(), ptt: None, gate: None };
    let mut pending: Option<VoiceCmd> = None;
    loop {
        let cmd = match pending.take() {
            Some(c) => c,
            None => match rx.recv().await {
                Some(c) => c,
                None => return,
            },
        };
        match cmd {
            VoiceCmd::Start { host, port, session, key, me } => {
                let udp = connect_udp(&host, port).await;
                let net = NetSide {
                    crypt: Crypt::new(&key),
                    session,
                    ctr: 0,
                    udp,
                    udp_ok: false,
                    last_udp_pong: None,
                    pings: HashMap::new(),
                    next_ping: 1,
                    rtt_ms: None,
                    net_tx: net_tx.clone(),
                };
                pending = run_session(Some(net), me, &mut rx, &emit, &mut prefs, &on_video).await;
            }
            VoiceCmd::MicTest(true) => {
                pending = run_session(None, 0, &mut rx, &emit, &mut prefs, &on_video).await;
            }
            VoiceCmd::SetMuted(m) => prefs.muted = m,
            VoiceCmd::SetDeafened(d) => prefs.deafened = d,
            VoiceCmd::SetNoise(n) => prefs.noise = n,
            VoiceCmd::SetAgc(a) => prefs.agc = a,
            VoiceCmd::SetAec(a) => prefs.aec = a,
            VoiceCmd::SetVolume { user, gain } => {
                prefs.volumes.insert(user, gain.clamp(0.0, 2.0));
            }
            VoiceCmd::SetDevices { input, output } => {
                prefs.input = input;
                prefs.output = output;
            }
            VoiceCmd::SetInputMode { ptt, gate } => {
                prefs.ptt = ptt;
                prefs.gate = gate;
            }
            VoiceCmd::Stop
            | VoiceCmd::MicTest(false)
            | VoiceCmd::Packet(_)
            | VoiceCmd::SendVideo(_)
            | VoiceCmd::ScreenAudio(_)
            | VoiceCmd::PlayClip(_) => {}
        }
    }
}

async fn connect_udp(host: &str, port: u16) -> Option<Arc<UdpSocket>> {
    let addr: SocketAddr = tokio::net::lookup_host((host, port)).await.ok()?.find(|a| a.is_ipv4())?;
    let sock = UdpSocket::bind("0.0.0.0:0").await.ok()?;
    // Windows trae 64 KB: una imagen completa de video (cientos de paquetes
    // seguidos) no cabía, se perdían trozos y el video se congelaba
    let sr = socket2::SockRef::from(&sock);
    let _ = sr.set_recv_buffer_size(4 << 20);
    let _ = sr.set_send_buffer_size(4 << 20);
    sock.connect(addr).await.ok()?;
    Some(Arc::new(sock))
}

async fn recv_udp(sock: Option<&UdpSocket>, buf: &mut [u8]) -> std::io::Result<usize> {
    match sock {
        Some(s) => s.recv(buf).await,
        None => std::future::pending().await,
    }
}

/// Una sesión de voz (o prueba de micrófono). Devuelve un comando pendiente
/// si la sesión terminó porque llegó otro Start/MicTest.
async fn run_session(
    mut net: Option<NetSide>,
    me: u32,
    rx: &mut UnboundedReceiver<VoiceCmd>,
    emit: &impl Fn(VoiceEvent),
    prefs: &mut Prefs,
    on_video: &VideoSink,
) -> Option<VoiceCmd> {
    let mic_test = net.is_none();
    let output = match audio::open_output(prefs.output.as_deref()) {
        Ok(o) => o,
        Err(e) => {
            emit(VoiceEvent::Error(e));
            emit(VoiceEvent::Stopped);
            return None;
        }
    };
    let input = match audio::open_input(prefs.input.as_deref()) {
        Ok(i) => Some(i),
        Err(e) => {
            emit(VoiceEvent::Error(format!("{e}. Podrás escuchar, pero no hablar.")));
            None
        }
    };
    let mut eng = Engine::new(input, output, me, mic_test);
    emit(VoiceEvent::Status(if mic_test { "Prueba de micrófono: habla y te escucharás".into() } else { "Conectando audio…".into() }));

    let mut tick = tokio::time::interval(Duration::from_millis(voice::FRAME_MS));
    tick.set_missed_tick_behavior(MissedTickBehavior::Burst);
    let mut ping = tokio::time::interval(Duration::from_secs(2));
    let mut buf = vec![0u8; 1500];
    // Si el bluetooth se desconecta o Windows cambia de salida, se sigue al
    // dispositivo que toca en vez de quedarse pegado al de antes
    let mut dev_check = tokio::time::interval_at(tokio::time::Instant::now() + Duration::from_secs(2), Duration::from_secs(2));
    dev_check.set_missed_tick_behavior(MissedTickBehavior::Delay);

    let next = loop {
        let udp = net.as_ref().and_then(|n| n.udp.clone());
        tokio::select! {
            _ = tick.tick() => eng.tick(net.as_mut(), prefs, emit),
            _ = dev_check.tick() => {
                if eng.output.stale(prefs.output.as_deref()) {
                    let _ = eng.reopen_output(prefs);
                }
            }
            _ = ping.tick() => {
                if let Some(n) = net.as_mut() {
                    send_pings(n, emit);
                }
            }
            r = recv_udp(udp.as_deref(), &mut buf) => {
                if let (Ok(len), Some(n)) = (r, net.as_mut()) {
                    eng.on_packet(&buf[..len], true, n, emit, on_video);
                }
            }
            cmd = rx.recv() => match cmd {
                None | Some(VoiceCmd::Stop) => break None,
                Some(VoiceCmd::MicTest(false)) if mic_test => break None,
                Some(VoiceCmd::MicTest(true)) if mic_test => {}
                Some(c @ (VoiceCmd::Start { .. } | VoiceCmd::MicTest(true))) => break Some(c),
                Some(VoiceCmd::MicTest(false)) => {}
                Some(VoiceCmd::Packet(p)) => {
                    if let Some(n) = net.as_mut() {
                        eng.on_packet(&p, false, n, emit, on_video);
                    }
                }
                Some(VoiceCmd::SendVideo(parts)) => {
                    if let Some(n) = net.as_mut() {
                        send_video(n, parts).await;
                    }
                }
                Some(VoiceCmd::SetMuted(m)) => prefs.muted = m,
                Some(VoiceCmd::SetDeafened(d)) => prefs.deafened = d,
                Some(VoiceCmd::SetNoise(n)) => prefs.noise = n,
                Some(VoiceCmd::SetAgc(a)) => prefs.agc = a,
                Some(VoiceCmd::SetAec(a)) => prefs.aec = a,
                Some(VoiceCmd::SetInputMode { ptt, gate }) => {
                    prefs.ptt = ptt;
                    prefs.gate = gate;
                }
                Some(VoiceCmd::ScreenAudio(on)) => {
                    eng.screen = None;
                    if on && !mic_test {
                        match crate::loopback::start() {
                            Ok(l) => eng.screen = Some(ScreenTx::new(l)),
                            Err(e) => emit(VoiceEvent::Error(e)),
                        }
                    }
                }
                Some(VoiceCmd::PlayClip(pcm)) => eng.clips.push((pcm, 0)),
                Some(VoiceCmd::SetVolume { user, gain }) => {
                    prefs.volumes.insert(user, gain.clamp(0.0, 2.0));
                }
                Some(VoiceCmd::SetDevices { input, output }) => {
                    // Cambio en plena llamada: se reabren al momento
                    if input != prefs.input {
                        prefs.input = input;
                        match audio::open_input(prefs.input.as_deref()) {
                            Ok(i) => {
                                eng.up = Some(Resampler::new(i.rate, SAMPLE_RATE));
                                eng.input = Some(i);
                            }
                            Err(e) => emit(VoiceEvent::Error(e)),
                        }
                    }
                    if output != prefs.output {
                        prefs.output = output;
                        if let Err(e) = eng.reopen_output(prefs) {
                            emit(VoiceEvent::Error(e));
                        }
                    }
                }
            },
        }
    };
    // Apagar indicadores de quien estaba hablando
    for (id, p) in &eng.peers {
        if p.speaking {
            emit(VoiceEvent::Speaking { user: *id, on: false });
        }
    }
    if eng.self_speaking && !mic_test {
        emit(VoiceEvent::Speaking { user: me, on: false });
    }
    emit(VoiceEvent::Stopped);
    next
}

/// Cifra y envía los trozos de una imagen de video (UDP si funciona, si no WebSocket).
/// Video: si el buffer de envío se llena se espera un momento en vez de tirar
/// trozos (un trozo perdido arruina la imagen entera hasta la próxima completa).
async fn send_video(n: &mut NetSide, parts: Vec<Vec<u8>>) {
    // Por WebSocket: si la subida no da abasto se salta la imagen (y la próxima
    // sale completa) en vez de amontonarlas, que es lo que daba el atraso
    let ws = !(n.udp.is_some() && n.udp_ok);
    if ws && crate::net::BIN_QUEUE.load(std::sync::atomic::Ordering::Relaxed) > 600 {
        // El primer byte de cada trozo dice de qué video es (cámara o pantalla)
        let stream = parts.first().and_then(|p| p.first()).copied().unwrap_or(0) as usize;
        crate::video::FORCE_KEY[stream.min(1)].store(true, std::sync::atomic::Ordering::Relaxed);
        return;
    }
    for body in parts {
        let pkt = n.crypt.seal_c2s(voice::KIND_VIDEO, n.session, n.ctr, &body);
        n.ctr += 1;
        match (&n.udp, n.udp_ok) {
            (Some(sock), true) => {
                let _ = sock.send(&pkt).await;
            }
            _ => {
                let _ = n.net_tx.send(crate::net::bin(pkt));
            }
        }
    }
}

fn send_pings(n: &mut NetSide, emit: &impl Fn(VoiceEvent)) {
    // ¿Se cayó el UDP?
    if n.udp_ok && n.last_udp_pong.is_some_and(|t| t.elapsed() > Duration::from_secs(6)) {
        n.udp_ok = false;
        let _ = n.net_tx.send(Cmd::Send(ClientMsg::VoiceTransport { udp: false }));
    }
    n.pings.retain(|_, t| t.elapsed() < Duration::from_secs(10));
    let id = n.next_ping;
    n.next_ping = n.next_ping.wrapping_add(1);
    n.pings.insert(id, Instant::now());
    let pkt = n.crypt.seal_c2s(KIND_PING, n.session, n.ctr, &id.to_be_bytes());
    n.ctr += 1;
    match &n.udp {
        // Se prueba UDP siempre; si no hay respuesta por UDP, el ping por WS mide la latencia.
        Some(sock) if n.udp_ok => {
            let _ = sock.try_send(&pkt);
        }
        Some(sock) => {
            let _ = sock.try_send(&pkt);
            let pkt2 = n.crypt.seal_c2s(KIND_PING, n.session, n.ctr, &id.to_be_bytes());
            n.ctr += 1;
            let _ = n.net_tx.send(crate::net::bin(pkt2));
        }
        None => {
            let _ = n.net_tx.send(crate::net::bin(pkt));
        }
    }
    emit(VoiceEvent::Status(status_text(n)));
}

fn status_text(n: &NetSide) -> String {
    let via = if n.udp_ok { "UDP" } else { "respaldo TCP" };
    match n.rtt_ms {
        Some(ms) => format!("{via} · {ms:.0} ms"),
        None => format!("{via} · midiendo…"),
    }
}

struct Engine {
    input: Option<Input>,
    output: Output,
    up: Option<Resampler>,
    down: Resampler,
    cap48: Vec<f32>,
    tmp: Vec<f32>,
    enc: opus::Encoder,
    denoise: Box<DenoiseState<'static>>,
    agc: Agc,
    /// Cancelación de eco (lo que suena por tus parlantes no vuelve por el micrófono).
    echo: crate::echo::EchoCanceller3,
    /// Lo que suena por la salida del PC (videos, juegos…), para que el cancelador también lo quite.
    echo_ref: Option<crate::echo_ref::EchoRef>,
    ref_frame: Vec<f32>,
    /// Últimos pedazos codificados mientras no hablabas (salen al empezar).
    preroll: VecDeque<Vec<u8>>,
    seq: u32,
    hang: u32,
    self_speaking: bool,
    peers: HashMap<u32, Peer>,
    me: u32,
    mic_test: bool,
    level_peak: f32,
    level_frames: u32,
    /// Sonido de la pantalla que estás compartiendo.
    screen: Option<ScreenTx>,
    /// Sonido de las pantallas de los demás.
    screen_peers: HashMap<u32, Peer>,
    /// Sonidos de la mesa de sonidos sonando (muestras, posición).
    clips: Vec<(Vec<f32>, usize)>,
}

/// Codificador del sonido de la pantalla (música y juegos: más calidad que la voz).
struct ScreenTx {
    cap: crate::loopback::Loopback,
    enc: opus::Encoder,
    buf: Vec<f32>,
    seq: u32,
}

impl ScreenTx {
    fn new(cap: crate::loopback::Loopback) -> Self {
        let mut enc = opus::Encoder::new(SAMPLE_RATE, opus::Channels::Mono, opus::Application::Audio)
            .expect("Opus siempre crea el codificador");
        let _ = enc.set_bitrate(opus::Bitrate::Bits(64_000));
        Self { cap, enc, buf: Vec::with_capacity(FRAME_SAMPLES * 4), seq: 0 }
    }
}

fn new_peer() -> Peer {
    let now = Instant::now();
    Peer {
        jitter: Jitter::default(),
        dec: opus::Decoder::new(SAMPLE_RATE, opus::Channels::Mono).expect("Opus siempre crea el decodificador"),
        speaking: false,
        last_voice: now,
        last_packet: now,
    }
}

/// Cifra y manda un paquete (UDP si funciona, si no WebSocket).
fn send_pkt(n: &mut NetSide, kind: u8, body: &[u8]) {
    let pkt = n.crypt.seal_c2s(kind, n.session, n.ctr, body);
    n.ctr += 1;
    match (&n.udp, n.udp_ok) {
        (Some(sock), true) => {
            let _ = sock.try_send(&pkt);
        }
        _ => {
            let _ = n.net_tx.send(crate::net::bin(pkt));
        }
    }
}

/// Cuánto sigue "hablando" después de la última sílaba (evita cortar finales).
const HANGOVER_FRAMES: u32 = 15; // 300 ms
const GATE_RMS: f32 = 0.008; // ~ -42 dBFS sin supresión de ruido
/// Voz guardada de antes de empezar a hablar (2 × 20 ms).
const PREROLL_FRAMES: usize = 2;

impl Engine {
    /// Vuelve a abrir los altavoces (cambio en Ajustes, o el dispositivo cambió).
    fn reopen_output(&mut self, prefs: &Prefs) -> Result<(), String> {
        let o = audio::open_output(prefs.output.as_deref())?;
        self.down = Resampler::new(SAMPLE_RATE, o.rate);
        self.output = o;
        if !self.mic_test {
            self.echo_ref = crate::echo_ref::EchoRef::open(Some(self.output.device()));
        }
        Ok(())
    }

    fn new(input: Option<Input>, output: Output, me: u32, mic_test: bool) -> Self {
        let enc = voice_dsp::voice_encoder();
        let up = input.as_ref().map(|i| Resampler::new(i.rate, SAMPLE_RATE));
        let down = Resampler::new(SAMPLE_RATE, output.rate);
        let echo_ref = if mic_test { None } else { crate::echo_ref::EchoRef::open(Some(output.device())) };
        Self {
            input,
            output,
            up,
            down,
            cap48: Vec::with_capacity(FRAME_SAMPLES * 4),
            tmp: Vec::with_capacity(4096),
            enc,
            denoise: DenoiseState::new(),
            agc: Agc::new(),
            echo: crate::echo::EchoCanceller3::new(),
            echo_ref,
            ref_frame: Vec::new(),
            preroll: VecDeque::new(),
            seq: 0,
            hang: 0,
            self_speaking: false,
            peers: HashMap::new(),
            me,
            mic_test,
            level_peak: 0.0,
            level_frames: 0,
            screen: None,
            screen_peers: HashMap::new(),
            clips: Vec::new(),
        }
    }

    fn tick(&mut self, mut net: Option<&mut NetSide>, prefs: &Prefs, emit: &impl Fn(VoiceEvent)) {
        // 1) Micrófono → paquetes
        if let (Some(input), Some(up)) = (&self.input, &mut self.up) {
            self.tmp.clear();
            if let Ok(mut q) = input.ring.lock() {
                self.tmp.extend(q.drain(..));
            }
            up.process(&self.tmp, &mut self.cap48);
        }
        while self.cap48.len() >= FRAME_SAMPLES {
            let mut frame: Vec<f32> = self.cap48.drain(..FRAME_SAMPLES).collect();
            // Primero se quita el eco de los parlantes (en la prueba de micrófono no:
            // ahí sí quieres escucharte)
            if prefs.aec && !self.mic_test {
                self.echo.capture(&mut frame);
            }
            // Medidor del micrófono (en decibeles: -50 dB → 0, 0 dB → 1), cada 100 ms
            self.level_peak = self.level_peak.max(rms(&frame));
            self.level_frames += 1;
            if self.level_frames >= 5 {
                let db = 20.0 * self.level_peak.max(1e-6).log10();
                emit(VoiceEvent::Level(((db + 50.0) / 50.0).clamp(0.0, 1.0)));
                self.level_peak = 0.0;
                self.level_frames = 0;
            }
            let gate = prefs.gate.unwrap_or(GATE_RMS);
            let active = if let Some(vk) = prefs.ptt {
                // Pulsar para hablar: solo con la tecla apretada (el colchón evita cortar la última palabra)
                crate::winsys::key_down(vk)
            } else if prefs.noise {
                let mut vad: f32 = 0.0;
                let mut out = [0f32; nnnoiseless::FRAME_SIZE];
                for half in frame.chunks_mut(nnnoiseless::FRAME_SIZE) {
                    let scaled: Vec<f32> = half.iter().map(|x| x * 32767.0).collect();
                    vad = vad.max(self.denoise.process_frame(&mut out, &scaled));
                    for (d, s) in half.iter_mut().zip(out.iter()) {
                        *d = s / 32767.0;
                    }
                }
                vad >= 0.5 && rms(&frame) > gate / 2.0
            } else {
                rms(&frame) > gate
            };
            if active {
                self.hang = if prefs.ptt.is_some() { 10 } else { HANGOVER_FRAMES };
            } else {
                self.hang = self.hang.saturating_sub(1);
            }
            // Volumen automático (después de quitar el ruido, antes de codificar)
            if prefs.agc {
                self.agc.process(&mut frame, active);
            }
            let talking = self.hang > 0 && !prefs.muted && !prefs.deafened;
            if talking != self.self_speaking {
                self.self_speaking = talking;
                // En la prueba de micrófono el indicador lo da lo que suena (tu eco).
                if !self.mic_test {
                    emit(VoiceEvent::Speaking { user: self.me, on: talking });
                }
            }
            // Se codifica siempre, hables o no: el codificador no da saltos y quedan
            // guardados los últimos 40 ms, que salen al empezar a hablar. Antes la
            // primera sílaba se cortaba ("ola" en vez de "hola").
            let mut opus_buf = [0u8; 1000];
            let Ok(len) = self.enc.encode_float(&frame, &mut opus_buf) else { continue };
            let packet = opus_buf[..len].to_vec();
            if !talking {
                // Con el micro silenciado o con pulsar para hablar no se guarda
                // nada: no puede salir lo que dijiste antes de activarlo
                if prefs.muted || prefs.deafened || prefs.ptt.is_some() {
                    self.preroll.clear();
                } else {
                    self.preroll.push_back(packet);
                    if self.preroll.len() > PREROLL_FRAMES {
                        self.preroll.pop_front();
                    }
                }
                continue;
            }
            let mut out: Vec<Vec<u8>> = self.preroll.drain(..).collect();
            out.push(packet);
            for data in out {
                let seq = self.seq;
                self.seq = self.seq.wrapping_add(1);
                if self.mic_test {
                    self.push_audio(self.me, seq, data);
                } else if let Some(n) = net.as_deref_mut() {
                    send_pkt(n, KIND_AUDIO, &voice::audio_c2s(seq, FLAG_SPEAKING, &data));
                }
            }
        }

        // 1b) Sonido de la pantalla compartida → paquetes aparte
        if let Some(sc) = self.screen.as_mut() {
            if let Ok(mut q) = sc.cap.ring.lock() {
                sc.buf.extend(q.drain(..));
            }
            while sc.buf.len() >= FRAME_SAMPLES {
                let frame: Vec<f32> = sc.buf.drain(..FRAME_SAMPLES).collect();
                // Silencio total: no se manda nada (ahorra red)
                if rms(&frame) < 1e-4 {
                    continue;
                }
                let mut out = [0u8; 1200];
                let Ok(len) = sc.enc.encode_float(&frame, &mut out) else { continue };
                let seq = sc.seq;
                sc.seq = sc.seq.wrapping_add(1);
                if let Some(n) = net.as_deref_mut() {
                    send_pkt(n, voice::KIND_SCREEN_AUDIO, &voice::audio_c2s(seq, 0, &out[..len]));
                }
            }
        }

        // 2) Mezclar a todos → altavoces
        let mut mix = [0f32; FRAME_SAMPLES];
        let mut pcm = [0f32; FRAME_SAMPLES];
        let now = Instant::now();
        for (id, p) in self.peers.iter_mut() {
            let got = p.jitter.pull(&mut p.dec, &mut pcm);
            let gain = prefs.volumes.get(id).copied().unwrap_or(1.0);
            if got && !prefs.deafened {
                for (m, s) in mix.iter_mut().zip(pcm.iter()) {
                    *m += s * gain;
                }
            }
            if got {
                p.last_voice = now;
                if !p.speaking {
                    p.speaking = true;
                    emit(VoiceEvent::Speaking { user: *id, on: true });
                }
            } else if p.speaking && now.duration_since(p.last_voice) > Duration::from_millis(250) {
                p.speaking = false;
                emit(VoiceEvent::Speaking { user: *id, on: false });
            }
        }
        // Sonido de las pantallas que estás viendo
        for (id, p) in self.screen_peers.iter_mut() {
            if p.jitter.pull(&mut p.dec, &mut pcm) && !prefs.deafened {
                let gain = prefs.volumes.get(id).copied().unwrap_or(1.0);
                for (m, s) in mix.iter_mut().zip(pcm.iter()) {
                    *m += s * gain;
                }
            }
        }
        self.screen_peers.retain(|_, p| now.duration_since(p.last_packet) < Duration::from_secs(10));
        // Mesa de sonidos
        if !prefs.deafened {
            for (clip, pos) in self.clips.iter_mut() {
                let end = (*pos + FRAME_SAMPLES).min(clip.len());
                for (m, s) in mix.iter_mut().zip(clip[*pos..end].iter()) {
                    *m += s * 0.6;
                }
                *pos = end;
            }
        }
        self.clips.retain(|(c, p)| *p < c.len() && !prefs.deafened);
        // Que la suma no se pase de rango (curva suave, sin distorsión seca)
        for m in mix.iter_mut() {
            *m = soft_clip(*m);
        }
        // Lo que va a sonar: el cancelador de eco lo necesita para quitárselo al micrófono
        if prefs.aec && !self.mic_test {
            match self.echo_ref.as_mut() {
                Some(r) => {
                    self.ref_frame.resize(mix.len(), 0.0);
                    r.frame(&mut self.ref_frame);
                    self.echo.render(&self.ref_frame);
                }
                None => self.echo.render(&mix),
            }
        }
        // Libera decodificadores de quien lleva rato callado
        self.peers.retain(|_, p| p.speaking || now.duration_since(p.last_packet) < Duration::from_secs(30));

        self.tmp.clear();
        self.down.process(&mix, &mut self.tmp);
        if let Ok(mut q) = self.output.ring.lock() {
            let rate = self.output.rate as usize;
            // Colchón mínimo de 40 ms para que el sistema nunca se quede sin audio
            if q.len() < rate / 25 {
                q.extend(std::iter::repeat_n(0.0, rate / 50));
            }
            q.extend(self.tmp.iter().copied());
            // Y como mucho 150 ms de retraso acumulado
            let extra = q.len().saturating_sub(rate * 3 / 20);
            q.drain(..extra);
        }
    }

    fn push_audio(&mut self, sender: u32, seq: u32, opus: Vec<u8>) {
        let now = Instant::now();
        let p = self.peers.entry(sender).or_insert_with(|| Peer {
            jitter: Jitter::default(),
            dec: opus::Decoder::new(SAMPLE_RATE, opus::Channels::Mono).expect("Opus siempre crea el decodificador"),
            speaking: false,
            last_voice: now,
            last_packet: now,
        });
        p.last_packet = now;
        p.jitter.push(seq, opus);
    }

    fn on_packet(&mut self, pkt: &[u8], via_udp: bool, n: &mut NetSide, emit: &impl Fn(VoiceEvent), on_video: &VideoSink) {
        let Some((kind, _ctr, body)) = n.crypt.open_s2c(pkt) else { return };
        match kind {
            voice::KIND_VIDEO => {
                if body.len() >= 4 {
                    let sender = u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
                    on_video(sender, body);
                }
            }
            KIND_AUDIO => {
                if let Some((sender, seq, _flags, opus)) = voice::parse_audio_s2c(&body) {
                    if sender != self.me {
                        self.push_audio(sender, seq, opus.to_vec());
                    }
                }
            }
            voice::KIND_SCREEN_AUDIO => {
                if let Some((sender, seq, _flags, opus)) = voice::parse_audio_s2c(&body) {
                    if sender != self.me {
                        let p = self.screen_peers.entry(sender).or_insert_with(new_peer);
                        p.last_packet = Instant::now();
                        p.jitter.push(seq, opus.to_vec());
                    }
                }
            }
            KIND_PING => {
                let Ok(id) = <[u8; 4]>::try_from(body.as_slice()).map(u32::from_be_bytes) else { return };
                if let Some(sent) = n.pings.remove(&id) {
                    let ms = sent.elapsed().as_secs_f32() * 1000.0;
                    // Si ya hay UDP, solo cuenta la latencia del UDP
                    if via_udp || !n.udp_ok {
                        n.rtt_ms = Some(ms);
                    }
                }
                if via_udp {
                    n.last_udp_pong = Some(Instant::now());
                    if !n.udp_ok {
                        n.udp_ok = true;
                        let _ = n.net_tx.send(Cmd::Send(ClientMsg::VoiceTransport { udp: true }));
                        emit(VoiceEvent::Status(status_text(n)));
                    }
                }
            }
            _ => {}
        }
    }
}

/// Búfer anti-cortes de una persona: ordena paquetes, espera 40 ms al empezar
/// a hablar, disimula los perdidos (PLC de Opus) y nunca deja crecer el retraso.
#[derive(Default)]
pub struct Jitter {
    buf: BTreeMap<u32, Vec<u8>>,
    next: Option<u32>,
    wait: u8,
    misses: u8,
}

impl Jitter {
    const MAX_BACKLOG: usize = 8; // 160 ms

    pub fn push(&mut self, seq: u32, data: Vec<u8>) {
        if let Some(n) = self.next {
            if seq.wrapping_add(500) < n {
                // La otra persona volvió a entrar (su contador empezó de cero)
                self.buf.clear();
                self.next = None;
            } else if seq < n {
                return; // llegó tarde, ya se tocó (o se disimuló)
            }
        }
        if self.buf.len() < 50 {
            self.buf.insert(seq, data);
        }
    }

    /// Llena `out` (960 muestras). Devuelve false si esa persona no está sonando.
    pub fn pull(&mut self, dec: &mut opus::Decoder, out: &mut [f32]) -> bool {
        let next = match self.next {
            Some(n) => n,
            None => {
                let Some(&first) = self.buf.keys().next() else { return false };
                if self.buf.len() < 2 && self.wait < 2 {
                    self.wait += 1;
                    return false;
                }
                self.wait = 0;
                self.next = Some(first);
                first
            }
        };
        if self.buf.len() > Self::MAX_BACKLOG {
            // Demasiado atraso acumulado: saltar al presente
            let last = *self.buf.keys().next_back().expect("no está vacío");
            let new_next = last.saturating_sub(3);
            self.buf.retain(|&k, _| k >= new_next);
            self.next = Some(new_next);
            return self.pull(dec, out);
        }
        if let Some(data) = self.buf.remove(&next) {
            self.next = Some(next.wrapping_add(1));
            self.misses = 0;
            if !matches!(dec.decode_float(&data, out, false), Ok(n) if n == out.len()) {
                out.fill(0.0);
            }
            true
        } else if !self.buf.is_empty() {
            self.next = Some(next.wrapping_add(1));
            // Paquete perdido: si ya llegó el siguiente, trae una copia del perdido
            // (FEC) y se recupera de verdad; si no, Opus inventa algo parecido
            let recovered = match self.buf.get(&next.wrapping_add(1)) {
                Some(after) => matches!(dec.decode_float(after, out, true), Ok(n) if n == out.len()),
                None => false,
            };
            if !recovered && !matches!(dec.decode_float(&[], out, false), Ok(n) if n == out.len()) {
                out.fill(0.0);
            }
            true
        } else {
            // No hay nada: dejó de hablar (o viene tarde)
            self.misses += 1;
            if self.misses >= 3 {
                self.next = None;
                self.misses = 0;
            }
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_frames(n: usize) -> Vec<Vec<u8>> {
        let mut enc = opus::Encoder::new(SAMPLE_RATE, opus::Channels::Mono, opus::Application::Voip).unwrap();
        (0..n)
            .map(|k| {
                let pcm: Vec<f32> =
                    (0..FRAME_SAMPLES).map(|i| ((k * FRAME_SAMPLES + i) as f32 * 0.03).sin() * 0.4).collect();
                let mut out = [0u8; 1000];
                let len = enc.encode_float(&pcm, &mut out).unwrap();
                out[..len].to_vec()
            })
            .collect()
    }

    #[test]
    fn lost_packet_is_recovered_from_the_next_one() {
        // Con FEC, el paquete siguiente trae una copia del anterior: perder uno no
        // deja hueco (antes Opus solo "inventaba" el sonido)
        let mut enc = voice_dsp::voice_encoder();
        let frames: Vec<Vec<u8>> = (0..12)
            .map(|k| {
                let pcm: Vec<f32> = (0..FRAME_SAMPLES)
                    .map(|i| {
                        let t = (k * FRAME_SAMPLES + i) as f32 / SAMPLE_RATE as f32;
                        ((t * 220.0 * 6.283).sin() * 0.3) * (1.0 + (t * 3.0 * 6.283).sin()) * 0.5
                    })
                    .collect();
                let mut out = [0u8; 1000];
                let len = enc.encode_float(&pcm, &mut out).unwrap();
                out[..len].to_vec()
            })
            .collect();
        let mut dec = opus::Decoder::new(SAMPLE_RATE, opus::Channels::Mono).unwrap();
        let mut j = Jitter::default();
        let mut out = [0f32; FRAME_SAMPLES];
        // Llegan de a uno (como en la red); el 6 se pierde
        let mut pulled = 0;
        for (k, f) in frames.iter().enumerate() {
            if k != 6 {
                j.push(k as u32, f.clone());
            }
            if k >= 1 {
                assert!(j.pull(&mut dec, &mut out), "pedazo {pulled}");
                if pulled == 6 {
                    assert!(voice_dsp::rms(&out) > 0.02, "el perdido se recuperó con sonido: {}", voice_dsp::rms(&out));
                }
                pulled += 1;
            }
        }
        assert_eq!(pulled, 11);
    }

    #[test]
    fn jitter_orders_waits_and_conceals() {
        let frames = encode_frames(10);
        let mut dec = opus::Decoder::new(SAMPLE_RATE, opus::Channels::Mono).unwrap();
        let mut j = Jitter::default();
        let mut out = [0f32; FRAME_SAMPLES];

        // Llega solo el primero: espera un poco antes de empezar
        j.push(0, frames[0].clone());
        assert!(!j.pull(&mut dec, &mut out));
        // Llegan desordenados, falta el 3
        j.push(2, frames[2].clone());
        j.push(1, frames[1].clone());
        j.push(4, frames[4].clone());
        assert!(j.pull(&mut dec, &mut out)); // 0
        assert!(j.pull(&mut dec, &mut out)); // 1
        assert!(j.pull(&mut dec, &mut out)); // 2
        assert!(j.pull(&mut dec, &mut out)); // 3 perdido → disimulado
        assert!(j.pull(&mut dec, &mut out)); // 4
        assert!(out.iter().any(|&s| s.abs() > 0.01), "debería sonar");
        // Uno que llega tarde se ignora
        j.push(3, frames[3].clone());
        // Silencio: deja de sonar y se reinicia
        assert!(!j.pull(&mut dec, &mut out));
        assert!(!j.pull(&mut dec, &mut out));
        assert!(!j.pull(&mut dec, &mut out));
        assert!(j.next.is_none());
    }

    #[test]
    fn jitter_caps_latency() {
        let frames = encode_frames(30);
        let mut dec = opus::Decoder::new(SAMPLE_RATE, opus::Channels::Mono).unwrap();
        let mut j = Jitter::default();
        let mut out = [0f32; FRAME_SAMPLES];
        for (i, f) in frames.iter().enumerate() {
            j.push(i as u32, f.clone());
        }
        assert!(j.pull(&mut dec, &mut out));
        assert!(j.buf.len() <= Jitter::MAX_BACKLOG, "no debe acumular más de 160 ms");
    }

    #[test]
    fn noise_suppressor_quiets_noise() {
        let mut d = DenoiseState::new();
        let mut out = [0f32; nnnoiseless::FRAME_SIZE];
        let mut seed = 1u32;
        let mut energy_in = 0.0;
        let mut energy_out = 0.0;
        for round in 0..200 {
            let noise: Vec<f32> = (0..nnnoiseless::FRAME_SIZE)
                .map(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    ((seed >> 8) as f32 / 16_777_216.0 - 0.5) * 3000.0
                })
                .collect();
            d.process_frame(&mut out, &noise);
            if round > 50 {
                energy_in += noise.iter().map(|x| x * x).sum::<f32>();
                energy_out += out.iter().map(|x| x * x).sum::<f32>();
            }
        }
        assert!(energy_out < energy_in * 0.5, "el ruido debería bajar ({energy_out} vs {energy_in})");
    }
}
