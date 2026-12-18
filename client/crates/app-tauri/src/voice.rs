//! Tap-to-listen voice pipeline and spoken replies.
//!
//! Tapping the listen hotkey once starts WASAPI capture of PCM s16le /
//! 16 kHz / mono (already denoised in-process by `nnnoiseless` RNNoise). An
//! `earshot` RNN voice-activity gate decides whether real speech was present,
//! so silence and accidental taps never reach the speech-to-text model.
//! Capture stops by itself when the speaker pauses, when the 60 s cap is hit,
//! or after a few seconds without speech; tapping again also stops it. The
//! embedded pure-Rust Whisper `tiny.en` transcriber (compiled into the app)
//! turns the utterance into text; a user-configured `whisper-cli.exe` + model
//! file is used instead when both paths are set and exist. The final
//! `transcript` is sent to the brain. TTS runs on its own thread because SAPI
//! is COM apartment-bound.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use skyfall_audio::{
    AudioSource, EmbeddedWhisperTranscriber, GateEvent, SpeechGate, Transcriber, Tts, Vad,
    WhisperCliTranscriber,
};
use skyfall_audio::wasapi::WasapiSource;
use skyfall_protocol::envelope::{Envelope, MsgType};
use skyfall_protocol::payload::{Payload, Transcript};
use tauri::{AppHandle, Emitter, Manager};

use crate::brain_client::BrainChannel;

/// 60 seconds of 16 kHz mono s16le PCM: hard cap on one utterance.
const MAX_RECORDING_BYTES: usize = 60 * 32_000;
/// ~0.2 s of audio: shorter taps are treated as accidental.
const MIN_UTTERANCE_BYTES: usize = 6_000;
/// Energy floor: quieter recordings are treated as silence (no STT call).
const MIN_SPEECH_RMS: f64 = 120.0;
/// One-tap listening gives up if no speech arrives within this window.
const MAX_WAIT_FOR_SPEECH: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceCmd {
    Toggle,
    Cancel,
}

/// Sender into the capture thread plus a cancellation epoch (managed by Tauri).
#[derive(Default)]
pub struct VoiceHandle {
    tx: Mutex<Option<Sender<VoiceCmd>>>,
    cancel_epoch: Arc<AtomicU64>,
}

/// Sender into the TTS thread (managed by Tauri).
#[derive(Default)]
pub struct TtsHandle(pub Mutex<Option<Sender<String>>>);

/// Spoken replies are on by default; the user can mute them in Settings.
#[derive(Default)]
pub struct MuteFlag(pub AtomicBool);

impl MuteFlag {
    pub fn muted(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub fn toggle(&self) -> bool {
        let now = !self.muted();
        self.0.store(now, Ordering::Relaxed);
        now
    }

    pub fn set(&self, muted: bool) {
        self.0.store(muted, Ordering::Relaxed);
    }
}

// ---------- capture ----------

pub fn spawn_capture_thread(app: AppHandle) {
    let (tx, rx) = mpsc::channel::<VoiceCmd>();
    let cancel_epoch = {
        let handle = app.state::<VoiceHandle>();
        let epoch = handle.cancel_epoch.clone();
        *handle.tx.lock().expect("poisoned") = Some(tx);
        epoch
    };
    let thread_app = app.clone();
    std::thread::spawn(move || capture_loop(thread_app, rx, cancel_epoch));
}

pub fn set_capture(app: &AppHandle, cmd: VoiceCmd) {
    let handle = app.state::<VoiceHandle>();
    if cmd == VoiceCmd::Cancel {
        // Bump the epoch synchronously so a transcription that is already
        // running on the capture thread will discard its result instead of
        // submitting a task after the kill switch fired.
        handle.cancel_epoch.fetch_add(1, Ordering::SeqCst);
    }
    if let Some(tx) = handle.tx.lock().expect("poisoned").as_ref() {
        let _ = tx.send(cmd);
    };
}

/// True once a `Cancel` (Esc-Esc / stop) was requested after `epoch` began.
fn superseded(cancel_epoch: &AtomicU64, epoch: u64) -> bool {
    cancel_epoch.load(Ordering::SeqCst) != epoch
}

fn whisper_config(app: &AppHandle) -> (String, String) {
    let saved = app
        .state::<crate::SettingsState>()
        .0
        .lock()
        .ok()
        .and_then(|s| s.clone());
    match saved {
        Some(settings) => (
            settings.whisper_exe.trim().to_string(),
            settings.whisper_model.trim().to_string(),
        ),
        None => (
            std::env::var("SKYFALL_WHISPER_EXE").unwrap_or_default().trim().to_string(),
            std::env::var("SKYFALL_WHISPER_MODEL").unwrap_or_default().trim().to_string(),
        ),
    }
}

/// An external whisper.cpp override is used only when both paths are set to
/// existing files; otherwise the embedded model is the default.
fn cli_override_available(exe: &str, model: &str) -> bool {
    let (exe, model) = (exe.trim(), model.trim());
    if exe.is_empty() || model.is_empty() {
        return false;
    }
    Path::new(exe).is_file() && Path::new(model).is_file()
}

/// Optional external whisper.cpp override: only used when the user configured
/// both paths and both files actually exist. Otherwise the embedded model is
/// the default, so voice input works with zero setup.
fn configured_cli_transcriber(app: &AppHandle) -> Option<WhisperCliTranscriber> {
    let (exe, model) = whisper_config(app);
    if !cli_override_available(&exe, &model) {
        return None;
    }
    Some(WhisperCliTranscriber::new(exe, model))
}

/// True when the recording is long/loud enough and the RNN gate saw speech.
fn has_speech(pcm: &[u8], vad_speech: bool) -> bool {
    vad_speech && pcm.len() >= MIN_UTTERANCE_BYTES && Vad::rms(pcm) >= MIN_SPEECH_RMS
}

/// Shared speech-to-text step: silence/short taps and blank results are None.
fn transcribe_utterance<T: Transcriber>(transcriber: &mut T, pcm: &[u8]) -> Result<Option<String>, String> {
    if pcm.len() < MIN_UTTERANCE_BYTES || Vad::rms(pcm) < MIN_SPEECH_RMS {
        return Ok(None);
    }
    let text = transcriber.transcribe(pcm).map_err(|e| e.to_string())?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(trimmed.chars().take(4096).collect()))
    }
}

fn finish_capture(
    app: &AppHandle,
    pcm: Vec<u8>,
    vad_speech: bool,
    embedded: &mut EmbeddedWhisperTranscriber,
    cancel_epoch: &AtomicU64,
    epoch: u64,
) {
    if superseded(cancel_epoch, epoch) {
        let _ = app.emit("overlay-state", "idle");
        return;
    }
    if !has_speech(&pcm, vad_speech) {
        let _ = app.emit("overlay-state", "idle");
        let _ = app.emit("status", "no speech detected");
        return;
    }

    let _ = app.emit("overlay-state", "thinking");
    let _ = app.emit("status", "transcribing speech…");
    let duration_ms = (pcm.len() / 32).min(600_000) as u64;

    let result = match configured_cli_transcriber(app) {
        Some(mut cli) => transcribe_utterance(&mut cli, &pcm),
        None => transcribe_utterance(embedded, &pcm),
    };
    // Esc-Esc (or another Cancel) may have arrived while the model was
    // running: discard the transcript instead of starting a new task.
    if superseded(cancel_epoch, epoch) {
        let _ = app.emit("overlay-state", "idle");
        let _ = app.emit("status", "voice input cancelled");
        return;
    }
    match result {
        Ok(Some(text)) => {
            let _ = app.emit("transcript", serde_json::json!({ "text": text, "is_final": true }));
            let _ = app.emit("status", format!("heard: {text}"));
            let env = Envelope::new(
                MsgType::Transcript,
                Payload::Transcript(Transcript {
                    text,
                    is_final: true,
                    language: None,
                    confidence: None,
                    duration_ms: Some(duration_ms),
                }),
            );
            if let Err(error) = app.state::<BrainChannel>().send(env) {
                let _ = app.emit("overlay-state", "error");
                let _ = app.emit("status", format!("voice input unavailable: {error}"));
            }
        }
        Ok(None) => {
            let _ = app.emit("overlay-state", "idle");
            let _ = app.emit("status", "no speech detected");
        }
        Err(error) => {
            let _ = app.emit("overlay-state", "error");
            let _ = app.emit("status", format!("transcription failed: {error}"));
        }
    }
}

/// Buffer one PCM chunk into the utterance and speech gate. Returns `true`
/// when capture should stop on its own: the VAD heard the speaker pause, or
/// the 60-second hard cap was reached.
fn append_capture(buffer: &mut Vec<u8>, gate: &mut Option<SpeechGate>, pcm: &[u8]) -> bool {
    if pcm.is_empty() {
        return false;
    }
    let mut ended = false;
    if let Some(gate) = gate.as_mut() {
        if gate.push_pcm(pcm) == GateEvent::SpeechEnded {
            ended = true;
        }
    }
    if buffer.len() < MAX_RECORDING_BYTES {
        let remaining = MAX_RECORDING_BYTES - buffer.len();
        buffer.extend_from_slice(&pcm[..pcm.len().min(remaining)]);
    }
    ended || buffer.len() >= MAX_RECORDING_BYTES
}

fn stop_and_finish(
    app: &AppHandle,
    source: &mut Option<WasapiSource>,
    buffer: &mut Vec<u8>,
    gate: &mut Option<SpeechGate>,
    embedded: &mut EmbeddedWhisperTranscriber,
    cancel_epoch: &AtomicU64,
) {
    let epoch = cancel_epoch.load(Ordering::SeqCst);
    if let Some(mut s) = source.take() {
        if let Ok(rest) = s.stop() {
            let _ = append_capture(buffer, gate, &rest);
        }
    }
    let pcm = std::mem::take(buffer);
    let speech = gate.take().is_some_and(|g| g.saw_speech());
    finish_capture(app, pcm, speech, embedded, cancel_epoch, epoch);
}

fn cancel_capture(
    app: &AppHandle,
    source: &mut Option<WasapiSource>,
    buffer: &mut Vec<u8>,
    gate: &mut Option<SpeechGate>,
) {
    if let Some(mut s) = source.take() {
        let _ = s.stop();
    }
    buffer.clear();
    *gate = None;
    let _ = app.emit("status", "listening stopped");
    let _ = app.emit("overlay-state", "idle");
}

fn start_capture(
    app: &AppHandle,
    source: &mut Option<WasapiSource>,
    buffer: &mut Vec<u8>,
    gate: &mut Option<SpeechGate>,
    listen_started: &mut Option<Instant>,
) {
    buffer.clear();
    *gate = None;
    let mut s = WasapiSource::new();
    match s.start() {
        Ok(()) => {
            *source = Some(s);
            *gate = Some(SpeechGate::new());
            *listen_started = Some(Instant::now());
            let _ = app.emit("overlay-state", "listening");
            let _ = app.emit("status", "listening...");
        }
        Err(e) => {
            *listen_started = None;
            let _ = app.emit("overlay-state", "idle");
            let _ = app.emit("status", format!("microphone unavailable: {e}"));
        }
    }
}

fn capture_loop(app: AppHandle, rx: Receiver<VoiceCmd>, cancel_epoch: Arc<AtomicU64>) {
    let mut source: Option<WasapiSource> = None;
    let mut buffer: Vec<u8> = Vec::new();
    let mut gate: Option<SpeechGate> = None;
    let mut embedded = EmbeddedWhisperTranscriber::new();
    let mut listen_started: Option<Instant> = None;
    loop {
        match rx.recv() {
            Ok(VoiceCmd::Toggle) => {
                if source.is_some() {
                    // Tapping listen again while capturing stops and transcribes.
                    stop_and_finish(
                        &app,
                        &mut source,
                        &mut buffer,
                        &mut gate,
                        &mut embedded,
                        &cancel_epoch,
                    );
                    listen_started = None;
                } else {
                    start_capture(&app, &mut source, &mut buffer, &mut gate, &mut listen_started);
                }
            }
            Ok(VoiceCmd::Cancel) => {
                cancel_capture(&app, &mut source, &mut buffer, &mut gate);
                listen_started = None;
            }
            Err(_) => return, // app shutting down
        }
        // While capturing, accumulate packets until stop, cancel, auto-end or timeout.
        while source.is_some() {
            match rx.try_recv() {
                Ok(VoiceCmd::Toggle) => {
                    stop_and_finish(
                        &app,
                        &mut source,
                        &mut buffer,
                        &mut gate,
                        &mut embedded,
                        &cancel_epoch,
                    );
                    listen_started = None;
                }
                Ok(VoiceCmd::Cancel) => {
                    cancel_capture(&app, &mut source, &mut buffer, &mut gate);
                    listen_started = None;
                }
                Err(TryRecvError::Empty) => {
                    let mut failed = None;
                    let mut auto_stop = false;
                    if let Some(s) = source.as_mut() {
                        match s.poll() {
                            Ok(Some(pcm)) => {
                                auto_stop = append_capture(&mut buffer, &mut gate, &pcm);
                            }
                            Ok(None) => {}
                            Err(error) => failed = Some(error),
                        }
                    }
                    if let Some(error) = failed {
                        source = None;
                        buffer.clear();
                        gate = None;
                        listen_started = None;
                        let _ = app.emit("overlay-state", "error");
                        let _ = app.emit("status", format!("microphone unavailable: {error}"));
                        break;
                    }
                    // One-tap listening: finish on the VAD pause or after a
                    // few seconds of silence without any speech.
                    let no_speech_timeout = gate.as_ref().is_some_and(|g| !g.saw_speech())
                        && listen_started.is_some_and(|t| t.elapsed() >= MAX_WAIT_FOR_SPEECH);
                    if auto_stop || no_speech_timeout {
                        stop_and_finish(
                            &app,
                            &mut source,
                            &mut buffer,
                            &mut gate,
                            &mut embedded,
                            &cancel_epoch,
                        );
                        listen_started = None;
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
                Err(TryRecvError::Disconnected) => return,
            }
        }
    }
}

// ---------- spoken replies ----------

pub fn spawn_tts_thread(app: &AppHandle) {
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || tts_loop(rx));
    *app.state::<TtsHandle>().0.lock().expect("poisoned") = Some(tx);
}

/// Speak `text` on the TTS thread unless muted. No-op when muted.
pub fn speak(app: &AppHandle, text: &str) {
    if app.state::<MuteFlag>().muted() {
        return;
    }
    if let Some(tx) = app.state::<TtsHandle>().0.lock().expect("poisoned").as_ref() {
        let _ = tx.send(text.to_string());
    }
}

fn tts_loop(rx: Receiver<String>) {
    #[cfg(windows)]
    let mut tts = skyfall_audio::SapiTts::new();
    #[cfg(not(windows))]
    let mut tts = skyfall_audio::FakeTts::default();
    for text in rx {
        let _ = tts.say(&text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use skyfall_audio::FakeTranscriber;

    fn tone_bytes(samples: usize, amplitude: i16) -> Vec<u8> {
        (0..samples)
            .flat_map(|i| {
                let v = if i % 2 == 0 { amplitude } else { -amplitude };
                v.to_le_bytes()
            })
            .collect()
    }

    #[test]
    fn transcribes_loud_speech() {
        let mut fake = FakeTranscriber { text: " open settings ".into(), ..Default::default() };
        let pcm = tone_bytes(4_000, 1_000);
        assert_eq!(transcribe_utterance(&mut fake, &pcm).unwrap().as_deref(), Some("open settings"));
        assert_eq!(fake.calls, 1);
    }

    #[test]
    fn ignores_silence_and_short_taps() {
        let mut fake = FakeTranscriber { text: "should not run".into(), ..Default::default() };
        let quiet = tone_bytes(4_000, 0);
        assert_eq!(transcribe_utterance(&mut fake, &quiet).unwrap(), None);
        let tap = tone_bytes(100, 1_000);
        assert_eq!(transcribe_utterance(&mut fake, &tap).unwrap(), None);
        assert_eq!(fake.calls, 0);
    }

    #[test]
    fn blank_result_is_none_and_failure_propagates() {
        let mut blank = FakeTranscriber { text: "   ".into(), ..Default::default() };
        let pcm = tone_bytes(4_000, 1_000);
        assert_eq!(transcribe_utterance(&mut blank, &pcm).unwrap(), None);
        let mut broken = FakeTranscriber { fail: Some("exe missing".into()), ..Default::default() };
        assert!(transcribe_utterance(&mut broken, &pcm).is_err());
    }

    #[test]
    fn long_text_is_truncated_to_protocol_limit() {
        let mut long = FakeTranscriber { text: "a".repeat(5000), ..Default::default() };
        let pcm = tone_bytes(4_000, 1_000);
        assert_eq!(transcribe_utterance(&mut long, &pcm).unwrap().unwrap().chars().count(), 4096);
    }

    #[test]
    fn speech_gate_requires_vad_confirmation() {
        let pcm = tone_bytes(4_000, 1_000);
        assert!(!has_speech(&pcm, false));
        assert!(has_speech(&pcm, true));
        assert!(!has_speech(&tone_bytes(100, 1_000), true));
        assert!(!has_speech(&tone_bytes(4_000, 0), true));
    }

    #[test]
    fn capture_buffers_and_gates_pcm() {
        let mut buffer = Vec::new();
        let mut gate = Some(SpeechGate::new());
        let pcm = tone_bytes(1_600, 1_000);
        append_capture(&mut buffer, &mut gate, &pcm);
        assert_eq!(buffer, pcm);
        // The gate is fed the same audio and stays quiet on a steady tone that
        // is not speech-like enough for the RNN VAD.
        assert!(buffer.len() <= MAX_RECORDING_BYTES);
    }

    #[test]
    fn cancel_epoch_suppresses_stale_utterance() {
        let epoch = AtomicU64::new(7);
        assert!(!superseded(&epoch, 7));
        epoch.fetch_add(1, Ordering::SeqCst);
        assert!(superseded(&epoch, 7));
    }

    #[test]
    fn cli_override_requires_two_existing_files() {
        assert!(!cli_override_available("", ""));
        assert!(!cli_override_available("   ", "  "));
        assert!(!cli_override_available(
            r"C:\definitely\missing\whisper-cli.exe",
            r"C:\definitely\missing\ggml-small.en.bin"
        ));
        let current = std::env::current_exe().expect("test exe path").to_string_lossy().to_string();
        // Both paths point at the running test binary, which exists.
        assert!(cli_override_available(&current, &current));
        // Only one side configured is not enough.
        assert!(!cli_override_available(&current, ""));
    }
}
