//! PCM de 16 bits: remuestreo lineal, WAV en memoria y nivel (RMS).

pub const CALL_IN_RATE: u32 = 16_000;
pub const CALL_OUT_RATE: u32 = 24_000;

pub fn samples(raw: &[u8]) -> Vec<i16> {
    raw.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect()
}

pub fn to_bytes(samples: &[i16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Remuestreo lineal (como `np.interp` en la versión Python).
pub fn resample(raw: &[u8], src: u32, dst: u32) -> Vec<u8> {
    if raw.is_empty() || src == dst {
        return raw.to_vec();
    }
    let input = samples(raw);
    if input.is_empty() {
        return Vec::new();
    }
    let count = ((input.len() as u64 * dst as u64) / src as u64).max(1) as usize;
    let last = (input.len() - 1) as f64;
    let step = if count > 1 { last / (count - 1) as f64 } else { 0.0 };
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let pos = i as f64 * step;
        let at = pos.floor() as usize;
        let next = (at + 1).min(input.len() - 1);
        let frac = pos - at as f64;
        let v = input[at] as f64 + (input[next] as f64 - input[at] as f64) * frac;
        out.push(v.round().clamp(-32768.0, 32767.0) as i16);
    }
    to_bytes(&out)
}

pub fn rms(samples: &[i16]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
    (sum / samples.len() as f64).sqrt() as f32
}

/// WAV mono de 16 bits en memoria.
pub fn wav_bytes(raw: &[u8], rate: u32) -> Vec<u8> {
    let spec = hound::WavSpec { channels: 1, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut cursor = std::io::Cursor::new(Vec::with_capacity(raw.len() + 44));
    if let Ok(mut writer) = hound::WavWriter::new(&mut cursor, spec) {
        for s in samples(raw) {
            let _ = writer.write_sample(s);
        }
        let _ = writer.finalize();
    }
    cursor.into_inner()
}
