//! Push-to-talk voice pipeline and spoken replies.
//!
//! WASAPI capture streams `audio_chunk` messages to the brain while the
//! hotkey is held; a final chunk closes the utterance. TTS runs on its own
//! thread because SAPI is COM apartment-bound. Both threads are owned by the
//! app and talk to the rest of it through channels.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Mutex;
use std::time::Duration;

use base64::Engine as _;
use skyfall_audio::wasapi::WasapiSource;
use skyfall_audio::{AudioSource, Tts};
use skyfall_protocol::envelope::{Envelope, MsgType};
use skyfall_protocol::payload::{AudioChunk, Payload};
use tauri::{AppHandle, Emitter, Manager};

use crate::brain_client::BrainChannel;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceCmd {
    Start,
    Stop,
}

/// Sender into the capture thread (managed by Tauri).
#[derive(Default)]
pub struct VoiceHandle(pub Mutex<Option<Sender<VoiceCmd>>>);

/// Sender into the TTS thread (managed by Tauri).
#[derive(Default)]
pub struct TtsHandle(pub Mutex<Option<Sender<String>>>);

/// Spoken replies are muted by default.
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
    let thread_app = app.clone();
    std::thread::spawn(move || capture_loop(thread_app, rx));
    *app.state::<VoiceHandle>().0.lock().expect("poisoned") = Some(tx);
}

pub fn set_capture(app: &AppHandle, cmd: VoiceCmd) {
    if let Some(tx) = app.state::<VoiceHandle>().0.lock().expect("poisoned").as_ref() {
        let _ = tx.send(cmd);
    }
}

fn send_chunk(app: &AppHandle, seq: u64, is_final: bool, pcm: &[u8]) {
    let payload = AudioChunk {
        seq,
        is_final,
        data_b64: base64::engine::general_purpose::STANDARD.encode(pcm),
        format: None,
    };
    let env = Envelope::new(MsgType::AudioChunk, Payload::AudioChunk(payload));
    let _ = app.state::<BrainChannel>().send(env);
}

fn stop_capture(app: &AppHandle, source: &mut Option<WasapiSource>, seq: &mut u64) {
    if let Some(mut s) = source.take() {
        let rest = s.stop().unwrap_or_default();
        // The schema requires non-empty audio, so the final marker always
        // carries at least a sliver of silence.
        let final_pcm: &[u8] = if rest.is_empty() { &[0u8; 32] } else { &rest };
        send_chunk(app, *seq, true, final_pcm);
        *seq += 1;
        let _ = app.emit("status", "listening stopped");
    }
}

fn capture_loop(app: AppHandle, rx: Receiver<VoiceCmd>) {
    let mut source: Option<WasapiSource> = None;
    let mut seq: u64 = 0;
    loop {
        match rx.recv() {
            Ok(VoiceCmd::Start) => {
                let mut s = WasapiSource::new();
                match s.start() {
                    Ok(()) => {
                        source = Some(s);
                        seq = 0;
                        let _ = app.emit("status", "listening…");
                    }
                    Err(e) => {
                        let _ = app.emit("status", format!("microphone unavailable: {e}"));
                    }
                }
            }
            Ok(VoiceCmd::Stop) => stop_capture(&app, &mut source, &mut seq),
            Err(_) => return, // app shutting down
        }
        // While capturing, stream packets until Stop arrives.
        while source.is_some() {
            match rx.try_recv() {
                Ok(VoiceCmd::Stop) => stop_capture(&app, &mut source, &mut seq),
                Ok(VoiceCmd::Start) => {}
                Err(TryRecvError::Empty) => {
                    if let Some(s) = source.as_mut() {
                        if let Ok(Some(pcm)) = s.poll() {
                            if !pcm.is_empty() {
                                send_chunk(&app, seq, false, &pcm);
                                seq += 1;
                            }
                        }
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
