//! Capture cleanup for the voice pipeline: pure-Rust RNNoise noise
//! suppression (`nnnoiseless`) and a low-latency RNN voice-activity gate
//! (`earshot`) that keeps keyboard clicks and ambient noise from starting a
//! recording.
//!
//! Everything here operates on PCM s16le / 16 kHz / mono and is pure and
//! unit-tested; `wasapi.rs` runs captured packets through [`Denoiser`], and the
//! app's push-to-talk loop buffers through [`SpeechGate`].

use std::collections::VecDeque;

use nnnoiseless::DenoiseState;

/// earshot works on 16 ms frames at 16 kHz.
pub const GATE_FRAME_SAMPLES: usize = earshot::FRAME_SIZE;
/// Keep ~320 ms of audio before speech started so the first syllable is not clipped.
pub const PRE_ROLL_FRAMES: usize = 20;
/// Require four consecutive voiced frames (~64 ms) before treating it as
/// speech. Keyboard/mouse clicks are shorter than that, and steady background
/// noise after denoising rarely produces a run this long.
pub const SPEECH_START_FRAMES: u32 = 4;
/// End the utterance after ~640 ms without voice while push-to-talk is held.
pub const SPEECH_END_SILENCE_FRAMES: u32 = 40;

/// Streaming noise suppressor: 16 kHz s16le mono in, 16 kHz s16le mono out.
///
/// RNNoise (`nnnoiseless`) operates on 48 kHz frames of 480 samples in
/// `i16`-range floats. This wrapper keeps a continuous 3x linear upsampler,
/// feeds whole frames to the denoiser and averages 3:1 back down to 16 kHz.
pub struct Denoiser {
    state: Box<DenoiseState<'static>>,
    last_input: f32,
    pending_48k: Vec<f32>,
    decimate_acc: f32,
    decimate_count: u8,
    byte_carry: Option<u8>,
    output: Vec<u8>,
    dropped_first: bool,
}

impl Denoiser {
    pub fn new() -> Self {
        Self {
            state: DenoiseState::new(),
            last_input: 0.0,
            pending_48k: Vec::with_capacity(DenoiseState::FRAME_SIZE * 2),
            decimate_acc: 0.0,
            decimate_count: 0,
            byte_carry: None,
            output: Vec::new(),
            dropped_first: false,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    fn push_sample(&mut self, sample: i16) {
        let current = f32::from(sample);
        // 16 kHz -> 48 kHz: three interpolated samples per input sample.
        for step in 1..=3u8 {
            let frac = f32::from(step) / 3.0;
            self.pending_48k.push(self.last_input + (current - self.last_input) * frac);
        }
        self.last_input = current;
        self.run_frames(false);
    }

    fn run_frame(&mut self, frame: &[f32]) {
        let mut out = [0.0f32; DenoiseState::FRAME_SIZE];
        self.state.process_frame(&mut out, frame);
        // The first RNNoise frame contains fade-in artifacts (per crate docs).
        if !self.dropped_first {
            self.dropped_first = true;
            return;
        }
        for &s in &out {
            self.decimate_acc += s;
            self.decimate_count += 1;
            if self.decimate_count == 3 {
                let value = (self.decimate_acc / 3.0).clamp(-32768.0, 32767.0).round() as i16;
                self.output.extend_from_slice(&value.to_le_bytes());
                self.decimate_acc = 0.0;
                self.decimate_count = 0;
            }
        }
    }

    fn run_frames(&mut self, pad_last: bool) {
        while self.pending_48k.len() >= DenoiseState::FRAME_SIZE {
            let frame: Vec<f32> = self.pending_48k.drain(..DenoiseState::FRAME_SIZE).collect();
            self.run_frame(&frame);
        }
        if pad_last && !self.pending_48k.is_empty() {
            let mut frame = [0.0f32; DenoiseState::FRAME_SIZE];
            let n = self.pending_48k.len().min(DenoiseState::FRAME_SIZE);
            frame[..n].copy_from_slice(&self.pending_48k[..n]);
            self.pending_48k.clear();
            self.run_frame(&frame);
        }
    }

    /// Process one captured chunk and return the denoised PCM produced so far.
    pub fn process(&mut self, pcm_s16le: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(pcm_s16le.len() + usize::from(self.byte_carry.is_some()));
        if let Some(carry) = self.byte_carry.take() {
            bytes.push(carry);
        }
        bytes.extend_from_slice(pcm_s16le);
        let complete = bytes.len() - (bytes.len() % 2);
        for pair in bytes[..complete].chunks_exact(2) {
            self.push_sample(i16::from_le_bytes([pair[0], pair[1]]));
        }
        if complete < bytes.len() {
            self.byte_carry = Some(bytes[complete]);
        }
        std::mem::take(&mut self.output)
    }

    /// Flush the final partial frame at the end of an utterance.
    pub fn flush(&mut self) -> Vec<u8> {
        self.run_frames(true);
        if self.decimate_count > 0 {
            let value = (self.decimate_acc / f32::from(self.decimate_count))
                .clamp(-32768.0, 32767.0)
                .round() as i16;
            self.output.extend_from_slice(&value.to_le_bytes());
            self.decimate_acc = 0.0;
            self.decimate_count = 0;
        }
        self.byte_carry = None;
        std::mem::take(&mut self.output)
    }
}

impl Default for Denoiser {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateEvent {
    Silence,
    SpeechStarted,
    Speaking,
    SpeechEnded,
}

/// Generic speech gate (testable with a scripted frame scorer).
pub struct GateCore<S: FnMut(&[i16]) -> bool> {
    scorer: S,
    frame_buf: Vec<i16>,
    byte_carry: Option<u8>,
    pre_roll: VecDeque<i16>,
    captured: Vec<i16>,
    active: bool,
    ended: bool,
    saw_speech: bool,
    voiced_run: u32,
    silence_run: u32,
    speech_frames: u32,
}

impl<S: FnMut(&[i16]) -> bool> GateCore<S> {
    pub fn new(scorer: S) -> Self {
        Self {
            scorer,
            frame_buf: Vec::new(),
            byte_carry: None,
            pre_roll: VecDeque::with_capacity(PRE_ROLL_FRAMES * GATE_FRAME_SAMPLES),
            captured: Vec::new(),
            active: false,
            ended: false,
            saw_speech: false,
            voiced_run: 0,
            silence_run: 0,
            speech_frames: 0,
        }
    }

    fn process_frame(&mut self, frame: &[i16]) -> GateEvent {
        if self.ended {
            return GateEvent::Silence;
        }
        let voiced = (self.scorer)(frame);
        if !self.active {
            self.pre_roll.extend(frame.iter().copied());
            let max = PRE_ROLL_FRAMES * GATE_FRAME_SAMPLES;
            while self.pre_roll.len() > max {
                self.pre_roll.pop_front();
            }
            if voiced {
                self.voiced_run += 1;
            } else {
                self.voiced_run = 0;
            }
            if self.voiced_run >= SPEECH_START_FRAMES {
                self.active = true;
                self.saw_speech = true;
                self.silence_run = 0;
                self.speech_frames = self.voiced_run;
                self.captured.extend(self.pre_roll.drain(..));
                return GateEvent::SpeechStarted;
            }
            GateEvent::Silence
        } else {
            self.captured.extend_from_slice(frame);
            if voiced {
                self.silence_run = 0;
                self.speech_frames += 1;
            } else {
                self.silence_run += 1;
            }
            if self.silence_run >= SPEECH_END_SILENCE_FRAMES {
                self.ended = true;
                GateEvent::SpeechEnded
            } else {
                GateEvent::Speaking
            }
        }
    }

    /// Feed PCM s16le / 16 kHz / mono.
    pub fn push_pcm(&mut self, pcm: &[u8]) -> GateEvent {
        let mut bytes = Vec::with_capacity(pcm.len() + usize::from(self.byte_carry.is_some()));
        if let Some(carry) = self.byte_carry.take() {
            bytes.push(carry);
        }
        bytes.extend_from_slice(pcm);
        let complete = bytes.len() - (bytes.len() % 2);
        let mut event = GateEvent::Silence;
        for pair in bytes[..complete].chunks_exact(2) {
            self.frame_buf.push(i16::from_le_bytes([pair[0], pair[1]]));
            if self.frame_buf.len() >= GATE_FRAME_SAMPLES {
                let frame: Vec<i16> = self.frame_buf.drain(..GATE_FRAME_SAMPLES).collect();
                let next = self.process_frame(&frame);
                if next != GateEvent::Silence {
                    event = next;
                }
            }
        }
        if complete < bytes.len() {
            self.byte_carry = Some(bytes[complete]);
        }
        event
    }

    /// Feed extras (for tests / synthetic buffers).
    pub fn push_samples(&mut self, samples: &[i16]) -> GateEvent {
        let bytes: Vec<u8> =
            samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        self.push_pcm(&bytes)
    }

    pub fn saw_speech(&self) -> bool {
        self.saw_speech && self.speech_frames >= SPEECH_START_FRAMES
    }

    pub fn ended(&self) -> bool {
        self.ended
    }

    /// Return the gated PCM s16le. Empty when no real speech was detected.
    pub fn finish(&mut self) -> Vec<u8> {
        if self.active && !self.ended && !self.frame_buf.is_empty() {
            let tail = std::mem::take(&mut self.frame_buf);
            self.captured.extend(tail);
        }
        if !self.saw_speech() {
            self.captured.clear();
            return Vec::new();
        }
        let pcm: Vec<u8> = self
            .captured
            .drain(..)
            .flat_map(|s| s.to_le_bytes())
            .collect();
        pcm
    }
}

type FrameScorer = Box<dyn FnMut(&[i16]) -> bool>;

/// Streaming speech gate backed by earshot's RNN voice detector.
pub struct SpeechGate {
    core: GateCore<FrameScorer>,
}

impl SpeechGate {
    pub fn new() -> Self {
        let mut detector = earshot::Detector::default_boxed();
        let scorer: FrameScorer = Box::new(move |frame: &[i16]| detector.predict(frame).is_voice());
        Self { core: GateCore::new(scorer) }
    }

    pub fn push_pcm(&mut self, pcm: &[u8]) -> GateEvent {
        self.core.push_pcm(pcm)
    }

    pub fn saw_speech(&self) -> bool {
        self.core.saw_speech()
    }

    pub fn ended(&self) -> bool {
        self.core.ended()
    }

    pub fn finish(&mut self) -> Vec<u8> {
        self.core.finish()
    }
}

impl Default for SpeechGate {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_pcm(hz: f32, ms: u32, amplitude: f32) -> Vec<u8> {
        let n = (16_000 * ms / 1000) as usize;
        (0..n)
            .flat_map(|i| {
                let s = (2.0 * std::f32::consts::PI * hz * i as f32 / 16_000.0).sin() * amplitude;
                ((s * 32767.0) as i16).to_le_bytes()
            })
            .collect()
    }

    fn noise_pcm(ms: u32, amplitude: f32) -> Vec<u8> {
        let n = (16_000 * ms / 1000) as usize;
        let mut seed = 0x1234_5678u32;
        (0..n)
            .flat_map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let unit = ((seed >> 8) as f32 / 8_388_608.0) - 1.0;
                ((unit * amplitude * 32767.0) as i16).to_le_bytes()
            })
            .collect()
    }

    fn rms(pcm: &[u8]) -> f64 {
        let samples: Vec<f64> = pcm
            .chunks_exact(2)
            .map(|c| f64::from(i16::from_le_bytes([c[0], c[1]])))
            .collect();
        if samples.is_empty() {
            return 0.0;
        }
        (samples.iter().map(|s| s * s).sum::<f64>() / samples.len() as f64).sqrt()
    }

    #[test]
    fn denoiser_is_chunk_size_independent() {
        let pcm = sine_pcm(440.0, 400, 0.25);
        let mut whole = Denoiser::new();
        let mut expected = whole.process(&pcm);
        expected.extend_from_slice(&whole.flush());

        let mut chunked = Denoiser::new();
        let mut actual = Vec::new();
        for chunk in pcm.chunks(37) {
            actual.extend_from_slice(&chunked.process(chunk));
        }
        actual.extend_from_slice(&chunked.flush());
        assert_eq!(actual, expected);
        assert!(actual.len() >= pcm.len() * 8 / 10, "too much audio lost: {} vs {}", actual.len(), pcm.len());
        assert!(actual.len() <= pcm.len());
    }

    #[test]
    fn denoiser_keeps_speech_level_audio() {
        let pcm = sine_pcm(300.0, 600, 0.4);
        let mut d = Denoiser::new();
        let mut out = d.process(&pcm);
        out.extend_from_slice(&d.flush());
        assert!(rms(&out) > 200.0, "denoised tone vanished (rms {})", rms(&out));
    }

    #[test]
    fn denoiser_suppresses_stationary_noise() {
        let pcm = noise_pcm(1200, 0.2);
        let input_rms = rms(&pcm);
        let mut d = Denoiser::new();
        let mut out = d.process(&pcm);
        out.extend_from_slice(&d.flush());
        let output_rms = rms(&out);
        assert!(output_rms < input_rms, "noise not reduced: {} -> {}", input_rms, output_rms);
    }

    #[test]
    fn denoiser_silence_stays_quiet() {
        let pcm = vec![0u8; 16_000 * 2 / 2];
        let mut d = Denoiser::new();
        let mut out = d.process(&pcm);
        out.extend_from_slice(&d.flush());
        assert!(rms(&out) < 5.0, "silence picked up noise: {}", rms(&out));
    }

    fn frame(seed: i16) -> Vec<i16> {
        vec![seed; GATE_FRAME_SAMPLES]
    }

    #[test]
    fn gate_ignores_single_frame_clicks() {
        // One voiced frame (keyboard click) then silence -> never starts.
        let mut index = 0u32;
        let mut gate = GateCore::new(move |_| {
            let voiced = index == 5;
            index += 1;
            voiced
        });
        for i in 0..60i16 {
            let _ = gate.push_samples(&frame(i));
        }
        assert!(!gate.saw_speech());
        assert!(!gate.ended());
        assert!(gate.finish().is_empty());
    }

    #[test]
    fn gate_captures_speech_with_pre_roll_and_auto_ends() {
        let mut index = 0u32;
        let mut gate = GateCore::new(move |_| {
            let voiced = (6..20).contains(&index);
            index += 1;
            voiced
        });
        let mut events = Vec::new();
        for i in 0..80i16 {
            events.push(gate.push_samples(&frame(i)));
        }
        assert!(events.contains(&GateEvent::SpeechStarted));
        assert!(events.contains(&GateEvent::SpeechEnded));
        assert!(gate.saw_speech());
        assert!(gate.ended());
        let pcm = gate.finish();
        // pre-roll (4 frames) + speech (14 frames) + hangover (40 frames)
        let frames = pcm.len() / (GATE_FRAME_SAMPLES * 2);
        assert!(frames >= 50, "gated audio too short: {frames} frames");
        assert!(frames <= PRE_ROLL_FRAMES + 14 + SPEECH_END_SILENCE_FRAMES as usize);
    }

    #[test]
    fn gate_finish_without_padding_keeps_partial_tail() {
        let mut gate = GateCore::new(|_| true);
        let frames = SPEECH_START_FRAMES as usize + 1;
        let _ = gate.push_samples(&vec![100i16; GATE_FRAME_SAMPLES * frames + 40]);
        let pcm = gate.finish();
        // `frames` full frames + 40 sample tail.
        assert_eq!(pcm.len(), (GATE_FRAME_SAMPLES * frames + 40) * 2);
    }

    fn read_wav_pcm(path: &str) -> Vec<u8> {
        let bytes = std::fs::read(path).expect("wav fixture");
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        let mut pos = 12usize;
        while pos + 8 <= bytes.len() {
            let id = &bytes[pos..pos + 4];
            let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
            let body = &bytes[pos + 8..(pos + 8 + size).min(bytes.len())];
            if id == b"data" {
                return body.to_vec();
            }
            pos += 8 + size + (size % 2);
        }
        panic!("no data chunk in {path}");
    }

    #[test]
    fn earshot_gate_rejects_silence_and_denoised_noise() {
        let mut gate = SpeechGate::new();
        let silence = vec![0u8; 16_000];
        let _ = gate.push_pcm(&silence);
        assert!(!gate.saw_speech());
        assert!(gate.finish().is_empty());

        // The live pipeline denoises with RNNoise before the VAD gate; the
        // combination must reject stationary background noise (about -26 dBFS,
        // a noisy room) without ever latching onto it.
        let noise = noise_pcm(2000, 0.05);
        let mut denoiser = Denoiser::new();
        let mut denoised = denoiser.process(&noise);
        denoised.extend_from_slice(&denoiser.flush());
        assert!(rms(&denoised) < rms(&noise) / 5.0, "RNNoise did not suppress the noise floor");
        let mut gate = SpeechGate::new();
        let _ = gate.push_pcm(&denoised);
        let _ = gate.finish();
        assert!(!gate.saw_speech(), "denoised noise triggered the speech gate");
    }

    #[test]
    fn earshot_gate_detects_real_speech() {
        let pcm = read_wav_pcm("tests/data/jfk.wav");
        let mut gate = SpeechGate::new();
        let _ = gate.push_pcm(&pcm);
        assert!(gate.saw_speech(), "earshot did not detect speech in jfk.wav");
        let gated = gate.finish();
        assert!(gated.len() > 16_000, "gated speech unexpectedly short: {}", gated.len());
    }
}
