//! Paquetes de voz, por UDP o por el WebSocket (binario), cifrados con
//! ChaCha20-Poly1305. Cada sesión de voz tiene su propia llave de 32 bytes,
//! que el servidor entrega por el WebSocket (que ya va cifrado con TLS).
//!
//! App → servidor:  [tipo u8][sesión u32][contador u64] + cifrado(cuerpo)
//! Servidor → app:  [tipo u8][contador u64]             + cifrado(cuerpo)
//!
//! La cabecera va autenticada (no se puede alterar) y el contador nunca se
//! repite en una misma dirección, así cada nonce es único y no se pueden
//! reenviar paquetes viejos.
//!
//! Cuerpos (ya descifrados):
//!   AUDIO app→srv: [secuencia u32][flags u8][opus…]
//!   AUDIO srv→app: [autor u32][secuencia u32][flags u8][opus…]
//!   PING / PONG:   [id u32]

use chacha20poly1305::{
    ChaCha20Poly1305, Key, Nonce,
    aead::{Aead, KeyInit, Payload},
};

pub const DEFAULT_UDP_PORT: u16 = 8730;
pub const KIND_AUDIO: u8 = 1;
pub const KIND_PING: u8 = 2;

pub const SAMPLE_RATE: u32 = 48_000;
pub const FRAME_MS: u64 = 20;
/// 20 ms a 48 kHz, mono.
pub const FRAME_SAMPLES: usize = 960;
/// Ningún paquete de voz debe pasar de esto (cabe en cualquier red sin fragmentar).
pub const MAX_PACKET: usize = 1200;

pub const C2S_HEADER: usize = 13;
pub const S2C_HEADER: usize = 9;
const TAG: usize = 16;
const DIR_C2S: u8 = 1;
const DIR_S2C: u8 = 2;

pub struct Crypt(ChaCha20Poly1305);

fn nonce(dir: u8, ctr: u64) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[0] = dir;
    n[4..].copy_from_slice(&ctr.to_be_bytes());
    n
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct C2sHeader {
    pub kind: u8,
    pub session: u32,
    pub ctr: u64,
}

/// Lee la cabecera sin descifrar (para saber de qué sesión es).
pub fn parse_c2s(pkt: &[u8]) -> Option<C2sHeader> {
    if pkt.len() < C2S_HEADER + TAG || pkt.len() > MAX_PACKET {
        return None;
    }
    Some(C2sHeader {
        kind: pkt[0],
        session: u32::from_be_bytes(pkt[1..5].try_into().ok()?),
        ctr: u64::from_be_bytes(pkt[5..13].try_into().ok()?),
    })
}

impl Crypt {
    pub fn new(key: &[u8; 32]) -> Self {
        Self(ChaCha20Poly1305::new(Key::from_slice(key)))
    }

    pub fn seal_c2s(&self, kind: u8, session: u32, ctr: u64, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(C2S_HEADER + body.len() + TAG);
        out.push(kind);
        out.extend_from_slice(&session.to_be_bytes());
        out.extend_from_slice(&ctr.to_be_bytes());
        let ct = self
            .0
            .encrypt(Nonce::from_slice(&nonce(DIR_C2S, ctr)), Payload { msg: body, aad: &out })
            .expect("ChaCha20 no falla al cifrar");
        out.extend_from_slice(&ct);
        out
    }

    /// Devuelve (cabecera, cuerpo) si el paquete es auténtico.
    pub fn open_c2s(&self, pkt: &[u8]) -> Option<(C2sHeader, Vec<u8>)> {
        let h = parse_c2s(pkt)?;
        let body = self
            .0
            .decrypt(
                Nonce::from_slice(&nonce(DIR_C2S, h.ctr)),
                Payload { msg: &pkt[C2S_HEADER..], aad: &pkt[..C2S_HEADER] },
            )
            .ok()?;
        Some((h, body))
    }

    pub fn seal_s2c(&self, kind: u8, ctr: u64, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(S2C_HEADER + body.len() + TAG);
        out.push(kind);
        out.extend_from_slice(&ctr.to_be_bytes());
        let ct = self
            .0
            .encrypt(Nonce::from_slice(&nonce(DIR_S2C, ctr)), Payload { msg: body, aad: &out })
            .expect("ChaCha20 no falla al cifrar");
        out.extend_from_slice(&ct);
        out
    }

    /// Devuelve (tipo, contador, cuerpo) si el paquete es auténtico.
    pub fn open_s2c(&self, pkt: &[u8]) -> Option<(u8, u64, Vec<u8>)> {
        if pkt.len() < S2C_HEADER + TAG || pkt.len() > MAX_PACKET + 4 {
            return None;
        }
        let kind = pkt[0];
        let ctr = u64::from_be_bytes(pkt[1..9].try_into().ok()?);
        let body = self
            .0
            .decrypt(
                Nonce::from_slice(&nonce(DIR_S2C, ctr)),
                Payload { msg: &pkt[S2C_HEADER..], aad: &pkt[..S2C_HEADER] },
            )
            .ok()?;
        Some((kind, ctr, body))
    }
}

/// Bit 0 de flags: la persona está hablando (para el indicador verde).
pub const FLAG_SPEAKING: u8 = 1;

// ---------- video (cámara y pantalla) ----------
//
// Cada imagen codificada (H.264) se parte en trozos que caben en un paquete.
//   VIDEO app→srv: [flujo u8][imagen u32][trozo u16][total u16][flags u8][datos…]
//   VIDEO srv→app: [autor u32] + lo mismo

pub const KIND_VIDEO: u8 = 3;
/// Audio de la pantalla compartida (mismo formato que KIND_AUDIO, otro codificador).
pub const KIND_SCREEN_AUDIO: u8 = 4;
pub const VIDEO_HEADER: usize = 10;
/// Datos por paquete de video (cabe en 1200 con cabeceras y cifrado).
pub const VIDEO_CHUNK: usize = 1100;
pub const STREAM_CAMERA: u8 = 0;
pub const STREAM_SCREEN: u8 = 1;
/// La imagen es completa (se puede empezar a ver desde aquí).
pub const FLAG_KEYFRAME: u8 = 1;

#[derive(Debug, Clone, PartialEq)]
pub struct VideoPart<'a> {
    pub stream: u8,
    pub frame: u32,
    pub part: u16,
    pub parts: u16,
    pub flags: u8,
    pub data: &'a [u8],
}

pub fn video_c2s(p: &VideoPart) -> Vec<u8> {
    let mut b = Vec::with_capacity(VIDEO_HEADER + p.data.len());
    b.push(p.stream);
    b.extend_from_slice(&p.frame.to_be_bytes());
    b.extend_from_slice(&p.part.to_be_bytes());
    b.extend_from_slice(&p.parts.to_be_bytes());
    b.push(p.flags);
    b.extend_from_slice(p.data);
    b
}

/// (autor, parte)
pub fn parse_video_s2c(body: &[u8]) -> Option<(u32, VideoPart<'_>)> {
    if body.len() < 4 + VIDEO_HEADER {
        return None;
    }
    let sender = u32::from_be_bytes(body[0..4].try_into().ok()?);
    let b = &body[4..];
    let part = VideoPart {
        stream: b[0],
        frame: u32::from_be_bytes(b[1..5].try_into().ok()?),
        part: u16::from_be_bytes(b[5..7].try_into().ok()?),
        parts: u16::from_be_bytes(b[7..9].try_into().ok()?),
        flags: b[9],
        data: &b[VIDEO_HEADER..],
    };
    (part.parts > 0 && part.part < part.parts).then_some((sender, part))
}

/// Parte una imagen codificada en paquetes.
pub fn split_frame(stream: u8, frame: u32, flags: u8, data: &[u8]) -> Vec<Vec<u8>> {
    let chunks: Vec<&[u8]> = if data.is_empty() { vec![&[][..]] } else { data.chunks(VIDEO_CHUNK).collect() };
    let parts = chunks.len() as u16;
    chunks
        .into_iter()
        .enumerate()
        .map(|(i, c)| video_c2s(&VideoPart { stream, frame, part: i as u16, parts, flags, data: c }))
        .collect()
}

pub fn audio_c2s(seq: u32, flags: u8, opus: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(5 + opus.len());
    b.extend_from_slice(&seq.to_be_bytes());
    b.push(flags);
    b.extend_from_slice(opus);
    b
}

/// (secuencia, flags, opus)
pub fn parse_audio_c2s(body: &[u8]) -> Option<(u32, u8, &[u8])> {
    if body.len() < 5 {
        return None;
    }
    Some((u32::from_be_bytes(body[0..4].try_into().ok()?), body[4], &body[5..]))
}

/// El servidor reenvía el cuerpo tal cual, con el autor delante.
pub fn audio_s2c_from_c2s(sender: u32, c2s_body: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(4 + c2s_body.len());
    b.extend_from_slice(&sender.to_be_bytes());
    b.extend_from_slice(c2s_body);
    b
}

/// (autor, secuencia, flags, opus)
pub fn parse_audio_s2c(body: &[u8]) -> Option<(u32, u32, u8, &[u8])> {
    if body.len() < 9 {
        return None;
    }
    let sender = u32::from_be_bytes(body[0..4].try_into().ok()?);
    let (seq, flags, opus) = parse_audio_c2s(&body[4..])?;
    Some((sender, seq, flags, opus))
}

pub fn key_hex(key: &[u8; 32]) -> String {
    key.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn parse_key_hex(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut k = [0u8; 32];
    for (i, chunk) in s.as_bytes().chunks(2).enumerate() {
        k[i] = u8::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
    }
    Some(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_tamper() {
        let key = [7u8; 32];
        let c = Crypt::new(&key);
        let body = audio_c2s(42, FLAG_SPEAKING, b"opus!");
        let pkt = c.seal_c2s(KIND_AUDIO, 1234, 9, &body);
        let (h, out) = c.open_c2s(&pkt).unwrap();
        assert_eq!(h, C2sHeader { kind: KIND_AUDIO, session: 1234, ctr: 9 });
        assert_eq!(parse_audio_c2s(&out).unwrap(), (42, FLAG_SPEAKING, &b"opus!"[..]));

        // Cambiar un byte (cabecera o contenido) invalida el paquete
        let mut bad = pkt.clone();
        bad[3] ^= 1;
        assert!(c.open_c2s(&bad).is_none());
        let mut bad = pkt.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(c.open_c2s(&bad).is_none());
        // Otra llave no lo abre
        assert!(Crypt::new(&[8u8; 32]).open_c2s(&pkt).is_none());

        let s2c = c.seal_s2c(KIND_AUDIO, 5, &audio_s2c_from_c2s(77, &out));
        let (kind, ctr, b) = c.open_s2c(&s2c).unwrap();
        assert_eq!((kind, ctr), (KIND_AUDIO, 5));
        assert_eq!(parse_audio_s2c(&b).unwrap(), (77, 42, FLAG_SPEAKING, &b"opus!"[..]));
        // Un paquete del servidor no se acepta como si fuera de la app (otra dirección de nonce)
        assert!(c.open_c2s(&s2c).is_none());
    }

    #[test]
    fn video_split_and_parse() {
        let data: Vec<u8> = (0..2500u32).map(|i| i as u8).collect();
        let pkts = split_frame(STREAM_SCREEN, 9, FLAG_KEYFRAME, &data);
        assert_eq!(pkts.len(), 3);
        let mut joined = Vec::new();
        for (i, p) in pkts.iter().enumerate() {
            let body = audio_s2c_from_c2s(5, p);
            let (sender, part) = parse_video_s2c(&body).unwrap();
            assert_eq!((sender, part.stream, part.frame, part.part, part.parts, part.flags), (5, 1, 9, i as u16, 3, 1));
            joined.extend_from_slice(part.data);
        }
        assert_eq!(joined, data);
        // Paquete con la cuenta mal hecha se descarta
        let mut bad = audio_s2c_from_c2s(5, &pkts[0]);
        bad[4 + 7..4 + 9].copy_from_slice(&0u16.to_be_bytes());
        assert!(parse_video_s2c(&bad).is_none());
    }

    #[test]
    fn hex_keys() {
        let k: [u8; 32] = core::array::from_fn(|i| i as u8 * 7);
        assert_eq!(parse_key_hex(&key_hex(&k)).unwrap(), k);
        assert!(parse_key_hex("zz").is_none());
    }
}
