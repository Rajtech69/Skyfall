//! Audio for Skyfall: microphone capture via WASAPI, noise suppression, voice
//! activity detection, and the STT/TTS seams.
//!
//! Everything ships in-process and offline with zero setup: WASAPI capture
//! feeds a pure-Rust RNNoise denoiser (`nnnoiseless`), an RNN voice-activity
//! gate (`earshot`) decides whether speech is present, and the default
//! transcriber is Whisper `tiny.en` embedded in the executable and run by the
//! pure-Rust `candle` runtime. `whisper-cli.exe` remains available as an
//! optional user-supplied fallback.

#![allow(clippy::chunks_exact_to_as_chunks)]

pub mod dsp;
pub mod embedded;
pub mod pipeline;
pub mod whisper;

#[cfg(windows)]
pub mod sapi;
#[cfg(windows)]
pub mod wasapi;

pub use dsp::SAMPLE_RATE;
pub use embedded::EmbeddedWhisperTranscriber;
pub use pipeline::{Denoiser, GateEvent, SpeechGate};
pub use whisper::WhisperCliTranscriber;

#[cfg(windows)]
pub use sapi::SapiTts;
#[cfg(windows)]
pub use wasapi::WasapiSource;

pub const CHANNELS: u8 = 1;
pub const BYTES_PER_SAMPLE: usize = 2;

/// The seam: text-to-speech. Off by default; the user opts in.
pub trait Tts {
    /// Speak `text`, blocking until it finishes (call on a worker thread).
    fn say(&mut self, text: &str) -> Result<(), AudioError>;
    /// Stop whatever is being spoken.
    fn stop(&mut self) -> Result<(), AudioError>;
}

/// Records speech for tests.
#[derive(Debug, Default)]
pub struct FakeTts {
    pub spoken: Vec<String>,
    pub stops: u32,
}

impl Tts for FakeTts {
    fn say(&mut self, text: &str) -> Result<(), AudioError> {
        self.spoken.push(text.to_string());
        Ok(())
    }

    fn stop(&mut self) -> Result<(), AudioError> {
        self.stops += 1;
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("capture failed: {0}")]
    CaptureFailed(String),
    #[error("transcription failed: {0}")]
    TranscriptionFailed(String),
    #[error("speech synthesis failed: {0}")]
    SpeechFailed(String),
    #[error("not implemented yet: {0}")]
    NotImplemented(&'static str),
}

/// The seam: microphone capture produces PCM chunks until stopped.
pub trait AudioSource {
    fn start(&mut self) -> Result<(), AudioError>;
    /// Next chunk of PCM s16le, or None when the device is done.
    fn poll(&mut self) -> Result<Option<Vec<u8>>, AudioError>;
    /// Stop and return whatever is buffered.
    fn stop(&mut self) -> Result<Vec<u8>, AudioError>;
}

/// The seam: speech-to-text.
pub trait Transcriber {
    fn transcribe(&mut self, pcm_s16le: &[u8]) -> Result<String, AudioError>;
}

/// Scripted transcribe double for tests: returns `text` or fails with `fail`.
#[derive(Debug, Clone, Default)]
pub struct FakeTranscriber {
    pub text: String,
    pub fail: Option<String>,
    pub calls: usize,
}

impl Transcriber for FakeTranscriber {
    fn transcribe(&mut self, _pcm_s16le: &[u8]) -> Result<String, AudioError> {
        self.calls += 1;
        match &self.fail {
            Some(reason) => Err(AudioError::TranscriptionFailed(reason.clone())),
            None => Ok(self.text.clone()),
        }
    }
}

/// Simple energy-based voice activity detector.
///
/// Feed it PCM s16le frames; it reports speech while the RMS is above
/// `threshold` and closes the utterance after `silence_frames` quiet frames.
#[derive(Debug, Clone)]
pub struct Vad {
    threshold: f64,
    silence_frames: u32,
    quiet_run: u32,
    speech_seen: bool,
}

impl Vad {
    pub fn new(threshold: f64, silence_frames: u32) -> Self {
        Self { threshold, silence_frames, quiet_run: 0, speech_seen: false }
    }

    /// RMS of a PCM s16le buffer.
    pub fn rms(pcm: &[u8]) -> f64 {
        if pcm.len() < 2 {
            return 0.0;
        }
        let samples = pcm.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f64);
        let n = pcm.len() / 2;
        (samples.map(|s| s * s).sum::<f64>() / n as f64).sqrt()
    }

    /// `true` while the user is speaking; `false` once the utterance ended.
    pub fn push(&mut self, pcm: &[u8]) -> VadState {
        let loud = Self::rms(pcm) > self.threshold;
        if loud {
            self.speech_seen = true;
            self.quiet_run = 0;
            VadState::Speech
        } else if self.speech_seen {
            self.quiet_run += 1;
            if self.quiet_run >= self.silence_frames {
                self.speech_seen = false;
                self.quiet_run = 0;
                VadState::UtteranceEnded
            } else {
                VadState::SpeechTail
            }
        } else {
            VadState::Silence
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VadState {
    Silence,
    Speech,
    SpeechTail,
    UtteranceEnded,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amplitude: i16, samples: usize) -> Vec<u8> {
        (0..samples).flat_map(|i| {
            let v = if i % 2 == 0 { amplitude } else { -amplitude };
            v.to_le_bytes()
        }).collect()
    }

    #[test]
    fn rms_of_tone() {
        let pcm = tone(1000, 100);
        assert!((Vad::rms(&pcm) - 1000.0).abs() < 1.0);
        assert_eq!(Vad::rms(&[]), 0.0);
        assert_eq!(Vad::rms(&[0]), 0.0);
    }

    #[test]
    fn vad_detects_speech_then_end() {
        let mut vad = Vad::new(300.0, 2);
        assert_eq!(vad.push(&tone(0, 100)), VadState::Silence);
        assert_eq!(vad.push(&tone(1000, 100)), VadState::Speech);
        assert_eq!(vad.push(&tone(0, 100)), VadState::SpeechTail);
        assert_eq!(vad.push(&tone(0, 100)), VadState::UtteranceEnded);
        assert_eq!(vad.push(&tone(0, 100)), VadState::Silence);
    }

    #[test]
    fn vad_quiet_noise_stays_silence() {
        let mut vad = Vad::new(300.0, 2);
        for _ in 0..10 {
            assert_eq!(vad.push(&tone(100, 100)), VadState::Silence);
        }
    }
}
