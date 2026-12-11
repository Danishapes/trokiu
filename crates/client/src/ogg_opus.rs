//! Notas de voz en Ogg Opus (el mismo formato que usan WhatsApp y los
//! navegadores): mono a 48 kHz. Aquí solo se empaquetan y desempaquetan los
//! paquetes de Opus en páginas Ogg; codificar y decodificar lo hace `opus`.

/// Muestras que Opus agrega al principio (se saltan al reproducir).
const PRE_SKIP: u16 = 312;
/// Paquetes por página (unos 20 ms cada uno: 1 segundo por página).
const PER_PAGE: usize = 50;
const SERIAL: u32 = 0x5452_4b55; // "TRKU"

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in data {
        crc ^= (b as u32) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 { (crc << 1) ^ 0x04c1_1db7 } else { crc << 1 };
        }
    }
    crc
}

/// Arma una nota a partir de paquetes Opus. `samples`: muestras reales (48 kHz)
/// para que no se escuche el relleno del final.
pub struct Writer {
    out: Vec<u8>,
    seq: u32,
    pending: Vec<Vec<u8>>,
    granule: u64,
}

impl Writer {
    pub fn new() -> Self {
        let mut w = Self { out: Vec::new(), seq: 0, pending: Vec::new(), granule: 0 };
        let mut head = b"OpusHead".to_vec();
        head.push(1); // versión
        head.push(1); // canales
        head.extend(PRE_SKIP.to_le_bytes());
        head.extend(48_000u32.to_le_bytes());
        head.extend(0i16.to_le_bytes()); // ganancia
        head.push(0); // mono/estéreo sin mapa
        w.page(&[head], 0, 0x02);
        let mut tags = b"OpusTags".to_vec();
        let vendor = b"Trokiu";
        tags.extend((vendor.len() as u32).to_le_bytes());
        tags.extend(vendor);
        tags.extend(0u32.to_le_bytes());
        w.page(&[tags], 0, 0);
        w
    }

    /// Un paquete Opus de `frame` muestras.
    pub fn push(&mut self, packet: Vec<u8>, frame: u64) {
        self.granule += frame;
        self.pending.push(packet);
        if self.pending.len() >= PER_PAGE {
            let pk = std::mem::take(&mut self.pending);
            self.page(&pk, PRE_SKIP as u64 + self.granule, 0);
        }
    }

    /// Cierra la nota. `samples`: cuántas muestras de verdad se grabaron.
    pub fn finish(mut self, samples: u64) -> Vec<u8> {
        let pk = std::mem::take(&mut self.pending);
        self.page(&pk, PRE_SKIP as u64 + samples.min(self.granule), 0x04);
        self.out
    }

    fn page(&mut self, packets: &[Vec<u8>], granule: u64, flags: u8) {
        let mut lacing = Vec::new();
        for p in packets {
            lacing.extend(std::iter::repeat_n(255u8, p.len() / 255));
            lacing.push((p.len() % 255) as u8);
        }
        let start = self.out.len();
        self.out.extend(b"OggS");
        self.out.push(0);
        self.out.push(flags);
        self.out.extend(granule.to_le_bytes());
        self.out.extend(SERIAL.to_le_bytes());
        self.out.extend(self.seq.to_le_bytes());
        self.out.extend(0u32.to_le_bytes()); // CRC: se llena abajo
        self.out.push(lacing.len() as u8);
        self.out.extend(&lacing);
        for p in packets {
            self.out.extend(p);
        }
        let crc = crc32(&self.out[start..]);
        self.out[start + 22..start + 26].copy_from_slice(&crc.to_le_bytes());
        self.seq += 1;
    }
}

/// Lo que trae un archivo Ogg Opus: paquetes de audio y cuánto suena.
pub struct Parsed {
    pub packets: Vec<Vec<u8>>,
    pub pre_skip: usize,
    pub channels: usize,
    /// Muestras a 48 kHz (sin el pre-skip), si el archivo lo dice.
    pub samples: Option<usize>,
}

/// Lee un Ogg Opus mono o estéreo. None si no es Opus.
pub fn parse(data: &[u8]) -> Option<Parsed> {
    let mut packets: Vec<Vec<u8>> = Vec::new();
    let mut cur: Vec<u8> = Vec::new();
    let mut last_granule = 0u64;
    let mut i = 0;
    while i + 27 <= data.len() {
        if &data[i..i + 4] != b"OggS" {
            return None;
        }
        let granule = u64::from_le_bytes(data[i + 6..i + 14].try_into().ok()?);
        let n = data[i + 26] as usize;
        let table = data.get(i + 27..i + 27 + n)?;
        let mut pos = i + 27 + n;
        for &len in table {
            cur.extend(data.get(pos..pos + len as usize)?);
            pos += len as usize;
            if len < 255 {
                packets.push(std::mem::take(&mut cur));
            }
        }
        if granule != u64::MAX {
            last_granule = granule;
        }
        i = pos;
    }
    let head = packets.first()?;
    if head.len() < 19 || &head[..8] != b"OpusHead" {
        return None;
    }
    let pre_skip = u16::from_le_bytes([head[10], head[11]]) as usize;
    let channels = head[9].clamp(1, 2) as usize;
    // Los dos primeros son la cabecera y las etiquetas
    let audio: Vec<Vec<u8>> = packets.into_iter().skip(2).collect();
    let samples = (last_granule as usize).checked_sub(pre_skip).filter(|s| *s > 0);
    Some(Parsed { packets: audio, pre_skip, channels, samples })
}

/// Decodifica un Ogg Opus a 48 kHz mono.
pub fn decode(data: &[u8]) -> Option<Vec<f32>> {
    let p = parse(data)?;
    let channels = p.channels;
    let mut dec = opus::Decoder::new(48_000, if channels == 2 { opus::Channels::Stereo } else { opus::Channels::Mono }).ok()?;
    let mut out: Vec<f32> = Vec::new();
    let mut buf = vec![0f32; 5760 * channels];
    for pk in &p.packets {
        let Ok(n) = dec.decode_float(pk, &mut buf, false) else { continue };
        out.extend(buf[..n * channels].chunks(channels).map(|c| c.iter().sum::<f32>() / channels as f32));
    }
    let mut out = out.split_off(p.pre_skip.min(out.len()));
    if let Some(s) = p.samples {
        out.truncate(s);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_ogg() {
        // CRC de Ogg (polinomio 0x04c11db7, sin reflejar) de "123456789"
        assert_eq!(crc32(b"123456789"), 0x89a1_897f);
    }

    #[test]
    fn roundtrip() {
        let mut enc = opus::Encoder::new(48_000, opus::Channels::Mono, opus::Application::Voip).unwrap();
        let mut w = Writer::new();
        let tone: Vec<f32> = (0..48_000 * 3).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
        for chunk in tone.chunks(960) {
            let mut f = chunk.to_vec();
            f.resize(960, 0.0);
            w.push(enc.encode_vec_float(&f, 4000).unwrap(), 960);
        }
        // Un pedazo de silencio al final: Opus va 312 muestras atrasado
        w.push(enc.encode_vec_float(&[0.0; 960], 4000).unwrap(), 960);
        let bytes = w.finish(tone.len() as u64);
        let p = parse(&bytes).unwrap();
        assert_eq!(p.packets.len(), 151);
        assert_eq!(p.samples, Some(tone.len()));
        let pcm = decode(&bytes).unwrap();
        assert_eq!(pcm.len(), tone.len());
        assert!(pcm.iter().map(|s| s.abs()).fold(0.0, f32::max) > 0.1);
    }
}
