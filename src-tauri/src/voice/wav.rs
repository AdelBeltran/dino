//! Audio en memoria: PCM 16 bits mono. Lee WAV (y AIFF de macOS), escribe WAV, recorta silencios
//! y calcula el volumen para mover la boca de la mascota.

use anyhow::{bail, Result};

/// Paso (segundos) de los niveles de la boca, igual que MOUTH_STEP en Python.
pub const MOUTH_STEP: f64 = 0.04;

#[derive(Clone, Debug, Default)]
pub struct Clip {
    pub rate: u32,
    pub pcm: Vec<i16>,
}

impl Clip {
    pub fn seconds(&self) -> f64 {
        self.pcm.len() as f64 / self.rate.max(1) as f64
    }
    pub fn from_f32(samples: &[f32], rate: u32) -> Clip {
        Clip { rate, pcm: samples.iter().map(|s| (s.clamp(-1.0, 1.0) * 32767.0) as i16).collect() }
    }
    pub fn to_f32(&self) -> Vec<f32> {
        self.pcm.iter().map(|&s| s as f32 / 32768.0).collect()
    }
    pub fn is_empty(&self) -> bool {
        self.pcm.is_empty()
    }
}

fn u16le(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn u32le(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// Mezcla canales intercalados a mono.
fn to_mono(samples: Vec<f32>, channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return samples;
    }
    samples.chunks(channels).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect()
}

/// Lee un WAV tolerante (tamaños 0xFFFFFFFF de audio en streaming, WAVE_FORMAT_EXTENSIBLE,
/// PCM 8/16/24/32 bits y float 32/64).
pub fn parse_wav(data: &[u8]) -> Result<Clip> {
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        if data.len() >= 12 && &data[0..4] == b"FORM" {
            return parse_aiff(data);
        }
        bail!("no es un WAV");
    }
    let mut pos = 12;
    let (mut format, mut channels, mut rate, mut bits) = (1u16, 1u16, 16000u32, 16u16);
    let mut body: Option<&[u8]> = None;
    while pos + 8 <= data.len() {
        let id = &data[pos..pos + 4];
        let size = u32le(data, pos + 4) as usize;
        let start = pos + 8;
        let end = start.saturating_add(size).min(data.len());
        if id == b"fmt " && end >= start + 16 {
            format = u16le(data, start);
            channels = u16le(data, start + 2).max(1);
            rate = u32le(data, start + 4).max(1);
            bits = u16le(data, start + 14);
            if format == 0xFFFE && end >= start + 26 {
                format = u16le(data, start + 24);
            }
        } else if id == b"data" {
            body = Some(&data[start..end]);
            break;
        }
        pos = start + size + (size & 1);
    }
    let Some(body) = body else { bail!("WAV sin datos") };
    let samples: Vec<f32> = match (format, bits) {
        (1, 16) => body.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect(),
        (1, 8) => body.iter().map(|&b| (b as f32 - 128.0) / 128.0).collect(),
        (1, 24) => body.chunks_exact(3).map(|c| ((i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8) as f32) / 8_388_608.0).collect(),
        (1, 32) => body.chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f32 / 2_147_483_648.0).collect(),
        (3, 32) => body.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect(),
        (3, 64) => body.chunks_exact(8).map(|c| f64::from_le_bytes(c.try_into().unwrap()) as f32).collect(),
        _ => bail!("formato WAV no soportado ({format}, {bits} bits)"),
    };
    Ok(Clip::from_f32(&to_mono(samples, channels as usize), rate))
}

/// Lee AIFF/AIFF-C (lo que produce `say` en macOS si no acepta WAVE).
pub fn parse_aiff(data: &[u8]) -> Result<Clip> {
    if data.len() < 12 || &data[0..4] != b"FORM" || !(&data[8..12] == b"AIFF" || &data[8..12] == b"AIFC") {
        bail!("no es un AIFF");
    }
    let be16 = |i: usize| u16::from_be_bytes([data[i], data[i + 1]]);
    let be32 = |i: usize| u32::from_be_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
    let mut pos = 12;
    let (mut channels, mut bits, mut rate, mut little) = (1usize, 16u16, 22050u32, false);
    let mut body: Option<&[u8]> = None;
    while pos + 8 <= data.len() {
        let id = &data[pos..pos + 4];
        let size = be32(pos + 4) as usize;
        let start = pos + 8;
        let end = start.saturating_add(size).min(data.len());
        if id == b"COMM" && end >= start + 18 {
            channels = be16(start).max(1) as usize;
            bits = be16(start + 6);
            // Frecuencia en flotante extendido de 80 bits.
            let exp = (be16(start + 8) & 0x7FFF) as i32 - 16383;
            let mant = u64::from_be_bytes(data[start + 10..start + 18].try_into().unwrap());
            rate = (mant as f64 * 2f64.powi(exp - 63)).round().max(1.0) as u32;
            if end >= start + 22 && &data[start + 18..start + 22] == b"sowt" {
                little = true;
            }
        } else if id == b"SSND" && end >= start + 8 {
            let offset = be32(start) as usize;
            body = Some(&data[(start + 8 + offset).min(end)..end]);
        }
        pos = start + size + (size & 1);
    }
    let Some(body) = body else { bail!("AIFF sin datos") };
    if bits != 16 {
        bail!("AIFF de {bits} bits no soportado");
    }
    let samples: Vec<f32> = body
        .chunks_exact(2)
        .map(|c| (if little { i16::from_le_bytes([c[0], c[1]]) } else { i16::from_be_bytes([c[0], c[1]]) }) as f32 / 32768.0)
        .collect();
    Ok(Clip::from_f32(&to_mono(samples, channels), rate))
}

/// WAV PCM 16 bits mono.
pub fn encode_wav(clip: &Clip) -> Vec<u8> {
    let data_len = (clip.pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&clip.rate.to_le_bytes());
    out.extend_from_slice(&(clip.rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in &clip.pcm {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Quita el silencio del principio y del final, para que el siguiente trozo siga pegado.
pub fn trim_pcm(pcm: &[i16], rate: u32) -> Vec<i16> {
    if pcm.is_empty() {
        return Vec::new();
    }
    let mut start = 0;
    let mut end = pcm.len();
    while start < end && pcm[start].unsigned_abs() <= 350 {
        start += 1;
    }
    while end > start && pcm[end - 1].unsigned_abs() <= 350 {
        end -= 1;
    }
    if start >= end {
        return Vec::new();
    }
    let start = start.saturating_sub((rate as f64 * 0.008) as usize);
    let end = (end + (rate as f64 * 0.012) as usize).min(pcm.len());
    if start >= end {
        return Vec::new();
    }
    pcm[start..end].to_vec()
}

/// Duración y volumen (0..1) cada MOUTH_STEP segundos.
pub fn levels(clip: &Clip) -> (f64, Vec<f64>) {
    let rate = clip.rate.max(1) as usize;
    let seconds = clip.seconds();
    let window = ((rate as f64 * MOUTH_STEP) as usize).max(1);
    let raw: Vec<f64> = clip
        .pcm
        .chunks(window)
        .map(|chunk| {
            let picked: Vec<f64> = chunk.iter().step_by(4).map(|&v| v as f64).collect();
            (picked.iter().map(|v| v * v).sum::<f64>() / picked.len().max(1) as f64).sqrt()
        })
        .collect();
    if raw.is_empty() {
        return (seconds, Vec::new());
    }
    let mut sorted = raw.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut peak = sorted[((sorted.len() as f64 * 0.95) as usize).min(sorted.len() - 1)];
    if peak <= 0.0 {
        peak = 1.0;
    }
    (seconds, raw.iter().map(|v| ((v / peak).min(1.0) * 100.0).round() / 100.0).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_round_trip() {
        let clip = Clip { rate: 22050, pcm: vec![0, 1000, -1000, 32767, -32768] };
        let back = parse_wav(&encode_wav(&clip)).unwrap();
        assert_eq!(back.rate, 22050);
        assert_eq!(back.pcm.len(), 5);
        assert!((back.pcm[1] - 1000).abs() <= 1);
    }

    #[test]
    fn stereo_streaming_wav() {
        // Tamaño de datos 0xFFFFFFFF (streaming) y dos canales.
        let mut w = encode_wav(&Clip { rate: 8000, pcm: vec![100, 300, 500, 700] });
        w[22] = 2; // canales
        w[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        let c = parse_wav(&w).unwrap();
        assert_eq!(c.pcm.len(), 2);
        assert!((c.pcm[0] - 200).abs() <= 1);
    }

    #[test]
    fn trims_silence() {
        let mut pcm = vec![0i16; 1000];
        pcm.extend(vec![5000i16; 100]);
        pcm.extend(vec![0i16; 1000]);
        let t = trim_pcm(&pcm, 16000);
        // 100 muestras de voz + 8 ms antes + 12 ms después.
        assert_eq!(t.len(), 100 + 128 + 192);
        assert!(trim_pcm(&[0, 1, 2], 16000).is_empty());
    }

    #[test]
    fn mouth_levels() {
        let pcm: Vec<i16> = (0..16000).map(|i| if i < 8000 { 0 } else { 10000 }).collect();
        let (secs, lv) = levels(&Clip { rate: 16000, pcm });
        assert!((secs - 1.0).abs() < 1e-9);
        assert_eq!(lv.len(), 25);
        assert_eq!(lv[0], 0.0);
        assert_eq!(lv[24], 1.0);
    }

    #[test]
    fn aiff_sowt() {
        // AIFC mínimo con 'sowt', 1 canal, 16 bits, 22050 Hz, 2 muestras.
        let mut d = b"FORM\0\0\0\0AIFC".to_vec();
        d.extend_from_slice(b"COMM");
        d.extend_from_slice(&22u32.to_be_bytes());
        d.extend_from_slice(&1u16.to_be_bytes());
        d.extend_from_slice(&2u32.to_be_bytes());
        d.extend_from_slice(&16u16.to_be_bytes());
        d.extend_from_slice(&[0x40, 0x0D, 0xAC, 0x44, 0, 0, 0, 0, 0, 0]); // 22050
        d.extend_from_slice(b"sowt");
        d.extend_from_slice(b"SSND");
        d.extend_from_slice(&12u32.to_be_bytes());
        d.extend_from_slice(&0u32.to_be_bytes());
        d.extend_from_slice(&0u32.to_be_bytes());
        d.extend_from_slice(&1000i16.to_le_bytes());
        d.extend_from_slice(&(-1000i16).to_le_bytes());
        let c = parse_wav(&d).unwrap();
        assert_eq!(c.rate, 22050);
        assert_eq!(c.pcm.len(), 2);
        assert!((c.pcm[0] - 1000).abs() <= 1);
    }
}
