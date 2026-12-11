//! Sonidos de la mesa de sonidos: se decodifican (mp3, ogg, wav) a 48 kHz mono,
//! como mucho 6 segundos.

use symphonia::core::{
    audio::SampleBuffer, codecs::DecoderOptions, formats::FormatOptions, io::MediaSourceStream, meta::MetadataOptions,
    probe::Hint,
};

use crate::audio::Resampler;

const MAX_SECONDS: usize = 6;

pub fn decode(bytes: Vec<u8>) -> Result<Vec<f32>, String> {
    decode_limit(bytes, MAX_SECONDS)
}

/// Igual, pero con otro tope (las notas de voz y audios del chat duran más).
pub fn decode_limit(bytes: Vec<u8>, max_seconds: usize) -> Result<Vec<f32>, String> {
    let bad = |_| "Ese sonido no se pudo leer (usa mp3, ogg o wav)".to_string();
    let mss = MediaSourceStream::new(Box::new(std::io::Cursor::new(bytes)), Default::default());
    let probed = symphonia::default::get_probe()
        .format(&Hint::new(), mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(bad)?;
    let mut format = probed.format;
    let track = format.default_track().ok_or("El sonido no tiene audio")?;
    let track_id = track.id;
    let rate = track.codec_params.sample_rate.unwrap_or(48_000);
    let mut dec = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()).map_err(bad)?;
    let mut mono: Vec<f32> = Vec::new();
    let limit = rate as usize * max_seconds;
    while mono.len() < limit {
        let Ok(packet) = format.next_packet() else { break };
        if packet.track_id() != track_id {
            continue;
        }
        let Ok(audio) = dec.decode(&packet) else { continue };
        let spec = *audio.spec();
        let ch = spec.channels.count().max(1);
        let mut sb = SampleBuffer::<f32>::new(audio.capacity() as u64, spec);
        sb.copy_interleaved_ref(audio);
        mono.extend(sb.samples().chunks(ch).map(|c| c.iter().sum::<f32>() / ch as f32));
    }
    mono.truncate(limit);
    if mono.is_empty() {
        return Err("El sonido está vacío".into());
    }
    if rate == 48_000 {
        return Ok(mono);
    }
    let mut out = Vec::with_capacity(mono.len() * 48_000 / rate as usize + 16);
    Resampler::new(rate, 48_000).process(&mono, &mut out);
    Ok(out)
}
