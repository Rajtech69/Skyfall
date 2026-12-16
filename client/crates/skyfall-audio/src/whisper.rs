//! whisper.cpp CLI adapter: local, offline speech-to-text.
//!
//! Runs the whisper.cpp command line tool on a temporary WAV file and reads
//! back the plain-text transcript. No network, no cloud, no model download
//! at runtime -- the user supplies the executable and a model file (see
//! docs/ARCHITECTURE.md). faster-whisper can plug in behind the same
//! `Transcriber` trait later.

use std::path::PathBuf;
use std::process::Command;

use crate::dsp::pcm16k_to_wav;
use crate::AudioError;
use crate::Transcriber;

#[derive(Debug, Clone)]
pub struct WhisperCliTranscriber {
    /// Path to the whisper.cpp executable (e.g. whisper-cli.exe).
    pub exe: PathBuf,
    /// Path to a ggml model file (e.g. ggml-small.en.bin).
    pub model: PathBuf,
    /// Optional language code; None = auto-detect.
    pub language: Option<String>,
}

impl WhisperCliTranscriber {
    pub fn new(exe: impl Into<PathBuf>, model: impl Into<PathBuf>) -> Self {
        Self { exe: exe.into(), model: model.into(), language: None }
    }
}

impl Transcriber for WhisperCliTranscriber {
    fn transcribe(&mut self, pcm_s16le: &[u8]) -> Result<String, AudioError> {
        if pcm_s16le.is_empty() {
            return Ok(String::new());
        }
        let dir = std::env::temp_dir().join(format!("skyfall-stt-{}", std::process::id()));
        std::fs::create_dir_all(&dir)
            .map_err(|e| AudioError::TranscriptionFailed(format!("temp dir: {e}")))?;
        let wav_path = dir.join("utterance.wav");
        std::fs::write(&wav_path, pcm16k_to_wav(pcm_s16le))
            .map_err(|e| AudioError::TranscriptionFailed(format!("write wav: {e}")))?;

        let mut cmd = Command::new(&self.exe);
        cmd.arg("-m").arg(&self.model).arg("-f").arg(&wav_path).arg("-nt").arg("-otxt");
        if let Some(lang) = &self.language {
            cmd.arg("-l").arg(lang);
        }
        let output = cmd
            .output()
            .map_err(|e| AudioError::TranscriptionFailed(format!("run {}: {e}", self.exe.display())))?;

        // whisper.cpp writes <basename>.txt next to the wav.
        let txt_path = dir.join("utterance.txt");
        let text = std::fs::read_to_string(&txt_path)
            .map_err(|e| AudioError::TranscriptionFailed(format!("read transcript: {e}")))?;
        let _ = std::fs::remove_file(&wav_path);
        let _ = std::fs::remove_file(&txt_path);

        if !output.status.success() && text.trim().is_empty() {
            return Err(AudioError::TranscriptionFailed(format!(
                "whisper-cli exited with {}",
                output.status
            )));
        }
        Ok(text.trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_audio_is_empty_text() {
        let mut t = WhisperCliTranscriber::new("whisper-cli", "model.bin");
        assert_eq!(t.transcribe(&[]).unwrap(), "");
    }

    #[test]
    fn missing_exe_is_a_clear_error() {
        let mut t = WhisperCliTranscriber::new("definitely-not-a-real-exe-12345", "model.bin");
        let err = t.transcribe(&[0u8; 320]).unwrap_err();
        assert!(matches!(err, AudioError::TranscriptionFailed(_)));
    }
}
