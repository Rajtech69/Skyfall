//! Embedded speech-to-text: Whisper `tiny.en` (Q8_0 GGUF) running on CPU
//! through the pure-Rust `candle` runtime.
//!
//! The weights, mel filter bank, model config and BPE tokenizer are compiled
//! into the executable with `include_bytes!`, so voice input needs no Python,
//! no external `whisper-cli.exe`, no model files on disk and no network.
//!
//! The transcriber loads the model lazily on the first utterance (loading the
//! 42 MB GGUF takes a moment) and then reuses it, with Whisper's KV cache.

use candle_core::{Device, IndexOp, Tensor};
use candle_transformers::models::whisper::{self as m, audio, Config};
use tokenizers::{DecodeOptions, Tokenizer};

use crate::AudioError;
use crate::Transcriber;

const CONFIG_JSON: &[u8] = include_bytes!("../assets/whisper-tiny-en/config.json");
const TOKENIZER_JSON: &[u8] = include_bytes!("../assets/whisper-tiny-en/tokenizer.json");
const MODEL_GGUF: &[u8] = include_bytes!("../assets/whisper-tiny-en/model.gguf");
const MEL_FILTERS: &[u8] = include_bytes!("../assets/whisper-tiny-en/melfilters.bytes");

/// Whisper expects the special tokens by name in the tokenizer; these are the
/// fixed ids of the GPT-2 byte-level vocabulary used by `tiny.en`.
const SOT_TOKEN: &str = "<|startoftranscript|>";
const NO_TIMESTAMPS_TOKEN: &str = "<|notimestamps|>";
const EOT_TOKEN: &str = "<|endoftext|>";
const NO_SPEECH_TOKEN: &str = "<|nocaptions|>";
const TRANSCRIBE_TOKEN: &str = "<|transcribe|>";

/// Cap on generated tokens per 30 s window (the model has 448 positions total).
const MAX_NEW_TOKENS: usize = 256;
/// Ignore leading/trailing repeats that greedy decoding of silence can produce.
const NO_SPEECH_THRESHOLD: f64 = m::NO_SPEECH_THRESHOLD;
const LOGPROB_THRESHOLD: f64 = m::LOGPROB_THRESHOLD;

/// Embedded Whisper transcriber. Constructing it is cheap; the model is loaded
/// on the first call to [`Transcriber::transcribe`].
pub struct EmbeddedWhisperTranscriber {
    loaded: Option<Loaded>,
}

struct Loaded {
    model: m::quantized_model::Whisper,
    tokenizer: Tokenizer,
    config: Config,
    device: Device,
    mel_filters: Vec<f32>,
    suppress_tokens: Vec<f32>,
    begin_suppress: Vec<u32>,
    sot_token: u32,
    no_timestamps_token: u32,
    eot_token: u32,
    no_speech_token: u32,
}

impl EmbeddedWhisperTranscriber {
    pub fn new() -> Self {
        Self { loaded: None }
    }

    /// True once the weights are in memory (useful for status messages/tests).
    pub fn is_loaded(&self) -> bool {
        self.loaded.is_some()
    }

    fn ensure_loaded(&mut self) -> Result<&mut Loaded, AudioError> {
        if self.loaded.is_none() {
            self.loaded = Some(Loaded::load()?);
        }
        Ok(self.loaded.as_mut().expect("just loaded"))
    }

    /// Decode already-16 kHz mono PCM samples in `[-1, 1]` to text.
    fn transcribe_samples(loaded: &mut Loaded, samples: &[f32]) -> Result<String, AudioError> {
        if samples.is_empty() {
            return Ok(String::new());
        }
        // Whisper's mel helper (candle) requires at least one full 30 s window
        // and pads the spectrogram to multiples of 1500 frames (15 s). We feed
        // all samples at once and walk the 3000-frame windows, skipping
        // windows that start past the end of the real audio.
        let mel = audio::pcm_to_mel(&loaded.config, samples, &loaded.mel_filters);
        let n_mel = loaded.config.num_mel_bins;
        let frames = mel.len() / n_mel;
        let mel = Tensor::from_vec(mel, (1, n_mel, frames), &loaded.device)
            .map_err(|e| failed(format!("mel tensor: {e}")))?;

        let mut texts: Vec<String> = Vec::new();
        let mut seek = 0usize;
        while seek < frames {
            if seek * m::HOP_LENGTH >= samples.len() {
                break;
            }
            let segment_size = (frames - seek).min(m::N_FRAMES);
            let segment = mel
                .narrow(2, seek, segment_size)
                .map_err(|e| failed(format!("mel slice: {e}")))?;
            let result = loaded.decode_segment(&segment)?;
            seek += m::N_FRAMES;
            if result.no_speech_prob > NO_SPEECH_THRESHOLD
                && result.avg_logprob < LOGPROB_THRESHOLD
            {
                continue;
            }
            let text = result.text.trim();
            if !text.is_empty() {
                texts.push(text.to_string());
            }
        }
        Ok(texts.join(" "))
    }
}

impl Default for EmbeddedWhisperTranscriber {
    fn default() -> Self {
        Self::new()
    }
}

impl Transcriber for EmbeddedWhisperTranscriber {
    fn transcribe(&mut self, pcm_s16le: &[u8]) -> Result<String, AudioError> {
        if pcm_s16le.len() < 2 {
            return Ok(String::new());
        }
        let samples: Vec<f32> = pcm_s16le
            .chunks_exact(2)
            .map(|c| f32::from(i16::from_le_bytes([c[0], c[1]])) / 32768.0)
            .collect();
        let loaded = self.ensure_loaded()?;
        Self::transcribe_samples(loaded, &samples)
    }
}

struct SegmentResult {
    text: String,
    no_speech_prob: f64,
    avg_logprob: f64,
}

impl Loaded {
    fn load() -> Result<Self, AudioError> {
        let config: Config =
            serde_json::from_slice(CONFIG_JSON).map_err(|e| failed(format!("config: {e}")))?;
        let tokenizer = tokenizers::from_bytes(TOKENIZER_JSON)
            .map_err(|e| failed(format!("tokenizer: {e}")))?;
        let mel_filters = decode_mel_filters(MEL_FILTERS)?;
        let expected = config.num_mel_bins * (m::N_FFT / 2 + 1);
        if mel_filters.len() != expected {
            return Err(failed(format!(
                "mel filter bank has {} values, expected {expected}",
                mel_filters.len()
            )));
        }
        let device = Device::Cpu;
        let vb = candle_transformers::quantized_var_builder::VarBuilder::from_gguf_buffer(
            MODEL_GGUF,
            &device,
        )
        .map_err(|e| failed(format!("model weights: {e}")))?;
        let model = m::quantized_model::Whisper::load(&vb, config.clone())
            .map_err(|e| failed(format!("model load: {e}")))?;

        let token_id = |name: &str| -> Result<u32, AudioError> {
            tokenizer
                .token_to_id(name)
                .ok_or_else(|| failed(format!("tokenizer is missing {name}")))
        };
        let sot_token = token_id(SOT_TOKEN)?;
        let no_timestamps_token = token_id(NO_TIMESTAMPS_TOKEN)?;
        let eot_token = token_id(EOT_TOKEN)?;
        let _ = token_id(TRANSCRIBE_TOKEN)?;
        let no_speech_token = token_id(NO_SPEECH_TOKEN)?;

        // Suppress the model's configured non-speech tokens, plus the
        // notimestamps and timestamp tokens (we decode plain text only).
        let mut suppress_tokens = vec![0.0f32; config.vocab_size];
        for &id in &config.suppress_tokens {
            if let Some(slot) = suppress_tokens.get_mut(id as usize) {
                *slot = f32::NEG_INFINITY;
            }
        }
        for id in no_timestamps_token..config.vocab_size as u32 {
            suppress_tokens[id as usize] = f32::NEG_INFINITY;
        }
        // `begin_suppress_tokens` from the HF config: space and eot at step 0.
        let begin_suppress = vec![220, eot_token];

        Ok(Self {
            model,
            tokenizer,
            config,
            device,
            mel_filters,
            suppress_tokens,
            begin_suppress,
            sot_token,
            no_timestamps_token,
            eot_token,
            no_speech_token,
        })
    }

    fn decode_segment(&mut self, mel: &Tensor) -> Result<SegmentResult, AudioError> {
        let audio_features = self
            .model
            .encoder
            .forward(mel, true)
            .map_err(|e| failed(format!("encoder: {e}")))?;

        // English-only tiny.en prompt, matching Hugging Face's
        // forced_decoder_ids and the candle example:
        // <|startoftranscript|>, <|notimestamps|>.
        let mut tokens: Vec<u32> = vec![self.sot_token, self.no_timestamps_token];
        let mut sum_logprob = 0f64;
        let mut logprob_steps = 0usize;
        let mut no_speech_prob = 0f64;
        let max_tokens = MAX_NEW_TOKENS.min(
            self.config
                .max_target_positions
                .saturating_sub(tokens.len() + 1),
        );

        for step in 0..max_tokens {
            let tokens_t = Tensor::new(tokens.as_slice(), &self.device)
                .and_then(|t| t.unsqueeze(0))
                .map_err(|e| failed(format!("token tensor: {e}")))?;
            let ys = self
                .model
                .decoder
                .forward(&tokens_t, &audio_features, step == 0)
                .map_err(|e| failed(format!("decoder: {e}")))?;
            let (_, seq_len, _) = ys.dims3().map_err(|e| failed(format!("decoder dims: {e}")))?;

            // Peek at the no-speech token on the very first step only.
            if step == 0 {
                let first_logits = self
                    .model
                    .decoder
                    .final_linear(&ys.i(..1).map_err(|e| failed(format!("logits slice: {e}")))?)
                    .map_err(|e| failed(format!("final linear: {e}")))?
                    .i(0)
                    .and_then(|t| t.i(0))
                    .map_err(|e| failed(format!("logits row: {e}")))?;
                let raw: Vec<f32> = first_logits
                    .to_vec1()
                    .map_err(|e| failed(format!("logits: {e}")))?;
                let max = raw.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                let denom: f64 = raw.iter().map(|v| f64::from((*v - max).exp())).sum();
                let p = raw
                    .get(self.no_speech_token as usize)
                    .copied()
                    .unwrap_or(f32::NEG_INFINITY);
                no_speech_prob = (f64::from((p - max).exp()) / denom).clamp(0.0, 1.0);
            }

            let logits = self
                .model
                .decoder
                .final_linear(&ys.i((..1, seq_len - 1..)).map_err(|e| failed(format!("logits slice: {e}")))?)
                .map_err(|e| failed(format!("final linear: {e}")))?
                .i(0)
                .and_then(|t| t.i(0))
                .map_err(|e| failed(format!("logits row: {e}")))?;
            let mut values: Vec<f32> = logits
                .to_vec1()
                .map_err(|e| failed(format!("logits: {e}")))?;
            for (value, mask) in values.iter_mut().zip(self.suppress_tokens.iter()) {
                *value += *mask;
            }
            if step == 0 {
                for id in &self.begin_suppress {
                    if let Some(value) = values.get_mut(*id as usize) {
                        *value = f32::NEG_INFINITY;
                    }
                }
            }

            let (next_token, log_prob) = greedy_pick(&values);
            tokens.push(next_token);
            if next_token == self.eot_token {
                break;
            }
            if log_prob.is_finite() {
                sum_logprob += f64::from(log_prob);
                logprob_steps += 1;
            }
        }

        // Drop the prompt tokens; `decode` skips special tokens itself.
        let text = self
            .tokenizer
            .decode(&tokens, &DecodeOptions::default())
            .map_err(|e| failed(format!("decode text: {e}")))?;
        let avg_logprob = if logprob_steps > 0 {
            sum_logprob / logprob_steps as f64
        } else {
            0.0
        };
        Ok(SegmentResult {
            text: clean_transcript(&text),
            no_speech_prob,
            avg_logprob,
        })
    }
}

/// Argmax with the log-probability of the chosen token, computed in f64.
fn greedy_pick(logits: &[f32]) -> (u32, f32) {
    let mut best = 0usize;
    let mut best_value = f32::NEG_INFINITY;
    for (i, &value) in logits.iter().enumerate() {
        if value > best_value {
            best_value = value;
            best = i;
        }
    }
    if !best_value.is_finite() {
        return (best as u32, f32::NEG_INFINITY);
    }
    let max = best_value as f64;
    let mut sum = 0.0f64;
    for &value in logits {
        let v = f64::from(value);
        if v > f64::NEG_INFINITY {
            sum += (v - max).exp();
        }
    }
    let log_prob = if sum > 0.0 { -(sum.ln()) } else { f64::NEG_INFINITY };
    (best as u32, log_prob as f32)
}

fn decode_mel_filters(bytes: &[u8]) -> Result<Vec<f32>, AudioError> {
    if !bytes.len().is_multiple_of(4) {
        return Err(failed("mel filter bank is not a multiple of 4 bytes"));
    }
    Ok(bytes
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect())
}

fn clean_transcript(text: &str) -> String {
    text.trim()
        .trim_start_matches(|c: char| c.is_whitespace())
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn failed(message: impl Into<String>) -> AudioError {
    AudioError::TranscriptionFailed(format!("embedded speech-to-text: {}", message.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_assets_are_present_and_well_formed() {
        let config: Config = serde_json::from_slice(CONFIG_JSON).expect("config parses");
        assert_eq!(config.num_mel_bins, 80);
        assert_eq!(config.vocab_size, 51864);
        assert_eq!(&MODEL_GGUF[..4], b"GGUF");
        let filters = decode_mel_filters(MEL_FILTERS).expect("filters decode");
        assert_eq!(filters.len(), config.num_mel_bins * (m::N_FFT / 2 + 1));
        assert!(filters.iter().all(|v| v.is_finite() && *v >= 0.0));
        assert!(filters.iter().any(|v| *v > 0.0));
    }

    #[test]
    fn tokenizer_has_whisper_special_tokens() {
        let tokenizer = tokenizers::from_bytes(TOKENIZER_JSON).expect("tokenizer loads");
        assert_eq!(tokenizer.token_to_id(SOT_TOKEN), Some(50257));
        assert_eq!(tokenizer.token_to_id(EOT_TOKEN), Some(50256));
        assert_eq!(tokenizer.token_to_id(NO_TIMESTAMPS_TOKEN), Some(50362));
        assert_eq!(tokenizer.token_to_id(TRANSCRIBE_TOKEN), Some(50358));
        let text = tokenizer
            .decode(&[50257, 1280, 6460, 50256], &DecodeOptions::default())
            .expect("decode");
        assert_eq!(text.trim(), "open settings", "decoded: {text:?}");
    }

    #[test]
    fn mel_spectrogram_has_expected_shape_and_finite_values() {
        let config: Config = serde_json::from_slice(CONFIG_JSON).expect("config parses");
        let filters = decode_mel_filters(MEL_FILTERS).expect("filters decode");
        let samples: Vec<f32> = (0..8_000)
            .map(|i| {
                (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 16_000.0).sin() * 0.25
            })
            .collect();
        let mel = audio::pcm_to_mel(&config, &samples, &filters);
        assert_eq!(mel.len(), config.num_mel_bins * m::N_FRAMES);
        assert!(mel.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn empty_audio_returns_empty_without_loading_model() {
        let mut transcriber = EmbeddedWhisperTranscriber::new();
        assert_eq!(transcriber.transcribe(&[]).unwrap(), "");
        assert_eq!(transcriber.transcribe(&[0]).unwrap(), "");
        assert!(!transcriber.is_loaded());
    }

    #[test]
    fn greedy_pick_and_clean_transcript() {
        let (token, log_prob) = greedy_pick(&[0.1, 5.0, -1.0]);
        assert_eq!(token, 1);
        assert!(log_prob < 0.0 && log_prob > -0.1);
        assert_eq!(clean_transcript("  hello   world  "), "hello world");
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

    /// Real end-to-end decode of the embedded model. Slow in a debug build, so
    /// it is ignored by default; run with:
    /// `cargo test -p skyfall-audio --release transcribes_jfk_sample -- --ignored`
    #[test]
    #[ignore = "runs the full embedded model; run in release with --ignored"]
    fn transcribes_jfk_sample() {
        let pcm = read_wav_pcm("tests/data/jfk.wav");
        let mut transcriber = EmbeddedWhisperTranscriber::new();
        let text = transcriber.transcribe(&pcm).expect("transcribe");
        assert!(transcriber.is_loaded());
        let lower = text.to_lowercase();
        assert!(
            lower.contains("fellow americans") && lower.contains("country"),
            "unexpected transcript: {text:?}"
        );
    }
}
