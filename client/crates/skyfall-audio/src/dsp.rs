//! Pure audio DSP: converting whatever WASAPI hands us into the protocol's
//! PCM s16le / 16 kHz / mono, plus a WAV writer for local STT engines.
//!
//! Everything here is platform-independent and unit-tested; the WASAPI
//! plumbing in `wasapi.rs` (Windows only) delegates to these functions.

/// Wire format constants.
pub const SAMPLE_RATE: u32 = 16_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureFormat {
    /// Bits per sample as delivered by WASAPI: 16 or 32 (32 = float).
    pub bits: u16,
    pub channels: u16,
    pub rate: u32,
    pub is_float: bool,
}

/// Decode interleaved samples to f32 in [-1, 1].
pub fn decode_to_f32(data: &[u8], fmt: CaptureFormat) -> Vec<f32> {
    match (fmt.bits, fmt.is_float) {
        (16, false) => data
            .chunks_exact(2)
            .map(|c| f32::from(i16::from_le_bytes([c[0], c[1]])) / 32768.0)
            .collect(),
        (32, true) => data
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect(),
        (32, false) => data
            .chunks_exact(4)
            .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f32 / 2_147_483_648.0)
            .collect(),
        _ => Vec::new(),
    }
}

/// Average interleaved channels down to mono.
pub fn mix_to_mono(samples: &[f32], channels: u16) -> Vec<f32> {
    let ch = channels.max(1) as usize;
    if ch == 1 {
        return samples.to_vec();
    }
    samples
        .chunks_exact(ch)
        .map(|frame| frame.iter().sum::<f32>() / ch as f32)
        .collect()
}

/// Linear-interpolation resampler. Good enough for speech; the target rate
/// (16 kHz) is well below typical capture rates.
pub fn resample_linear(input: &[f32], from_hz: u32, to_hz: u32) -> Vec<f32> {
    if input.is_empty() || from_hz == 0 || to_hz == 0 || from_hz == to_hz {
        return input.to_vec();
    }
    let ratio = from_hz as f64 / to_hz as f64;
    let out_len = ((input.len() as f64) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos.floor() as usize;
        let frac = (pos - idx as f64) as f32;
        let a = input[idx];
        let b = input.get(idx + 1).copied().unwrap_or(a);
        out.push(a + (b - a) * frac);
    }
    out
}

/// Clamp and encode as PCM s16le.
pub fn to_pcm16le(samples: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// The whole pipeline: WASAPI bytes in any common format -> protocol PCM.
pub fn convert_to_protocol_pcm(data: &[u8], fmt: CaptureFormat) -> Vec<u8> {
    let f32s = decode_to_f32(data, fmt);
    let mono = mix_to_mono(&f32s, fmt.channels);
    let resampled = resample_linear(&mono, fmt.rate, SAMPLE_RATE);
    to_pcm16le(&resampled)
}

/// Wrap PCM s16le/16 kHz/mono in a minimal RIFF/WAVE container.
pub fn pcm16k_to_wav(pcm: &[u8]) -> Vec<u8> {
    let mut wav = Vec::with_capacity(44 + pcm.len());
    let data_len = pcm.len() as u32;
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // fmt chunk size
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // byte rate
    wav.extend_from_slice(&2u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.extend_from_slice(pcm);
    wav
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f32, rate: u32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (2.0 * std::f32::consts::PI * hz * i as f32 / rate as f32).sin() * 0.5)
            .collect()
    }

    #[test]
    fn decode_i16() {
        let data = [0x00u8, 0x40]; // 16384
        let s = decode_to_f32(&data, CaptureFormat { bits: 16, channels: 1, rate: 16000, is_float: false });
        assert!((s[0] - 0.5).abs() < 0.001);
    }

    #[test]
    fn decode_f32() {
        let v: f32 = 0.25;
        let s = decode_to_f32(&v.to_le_bytes(), CaptureFormat { bits: 32, channels: 1, rate: 48000, is_float: true });
        assert_eq!(s, vec![0.25]);
    }

    #[test]
    fn decode_truncates_partial_samples() {
        assert_eq!(decode_to_f32(&[1], CaptureFormat { bits: 16, channels: 1, rate: 16000, is_float: false }).len(), 0);
        assert_eq!(decode_to_f32(&[1, 2, 3], CaptureFormat { bits: 32, channels: 1, rate: 16000, is_float: true }).len(), 0);
    }

    #[test]
    fn mono_mix_averages_channels() {
        let stereo = [1.0f32, 0.0, 0.0, 1.0, 0.5, 0.5];
        assert_eq!(mix_to_mono(&stereo, 2), vec![0.5, 0.5, 0.5]);
    }

    #[test]
    fn mono_passthrough() {
        let s = [0.1f32, 0.2];
        assert_eq!(mix_to_mono(&s, 1), s.to_vec());
    }

    #[test]
    fn resample_48k_to_16k_is_one_third() {
        let input = sine(440.0, 48000, 4800);
        let out = resample_linear(&input, 48000, 16000);
        assert_eq!(out.len(), 1600);
    }

    #[test]
    fn resample_same_rate_is_identity() {
        let input = sine(440.0, 16000, 320);
        assert_eq!(resample_linear(&input, 16000, 16000), input);
    }

    #[test]
    fn resample_preserves_sine_shape() {
        let input = sine(100.0, 48000, 48000);
        let out = resample_linear(&input, 48000, 16000);
        // compare a few samples against the analytic sine at 16 kHz
        let expected = sine(100.0, 16000, out.len());
        for i in [10usize, 100, 500, 1000] {
            assert!((out[i] - expected[i]).abs() < 0.05, "sample {i}: {} vs {}", out[i], expected[i]);
        }
    }

    #[test]
    fn encode_clips() {
        let bytes = to_pcm16le(&[2.0, -2.0, 0.0]);
        let vals: Vec<i16> = bytes.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
        assert_eq!(vals, vec![32767, -32767, 0]);
    }

    #[test]
    fn full_pipeline_48k_stereo_f32() {
        let rate = 48000u32;
        let mono = sine(300.0, rate, 4800);
        let mut interleaved = Vec::new();
        for s in &mono {
            interleaved.push(*s); // L
            interleaved.push(*s); // R
        }
        let mut data = Vec::new();
        for s in &interleaved {
            data.extend_from_slice(&s.to_le_bytes());
        }
        let out = convert_to_protocol_pcm(&data, CaptureFormat { bits: 32, channels: 2, rate, is_float: true });
        assert_eq!(out.len(), 1600 * 2); // 4800 input frames -> 1600 at 16 kHz, 2 bytes each
    }

    #[test]
    fn wav_header_is_correct() {
        let pcm = vec![0u8; 320];
        let wav = pcm16k_to_wav(&pcm);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(u32::from_le_bytes(wav[16..20].try_into().unwrap()), 16);
        assert_eq!(u16::from_le_bytes(wav[20..22].try_into().unwrap()), 1); // PCM
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1); // mono
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16000);
        assert_eq!(u32::from_le_bytes(wav[28..32].try_into().unwrap()), 32000); // byte rate
        assert_eq!(u16::from_le_bytes(wav[34..36].try_into().unwrap()), 16); // bits
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 320);
        assert_eq!(wav.len(), 44 + 320);
        assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()), 36 + 320);
    }
}
