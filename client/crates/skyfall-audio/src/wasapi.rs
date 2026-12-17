//! WASAPI microphone capture (Windows only).
//!
//! Captures the default input endpoint in shared mode with its mix format,
//! and converts every packet to the protocol format (PCM s16le / 16 kHz /
//! mono) via the pure DSP in `dsp.rs`.
//!
//! COM apartments are managed around start/stop. The struct is not `Send`:
//! create and use it on ONE dedicated thread (the app's capture thread).

use windows::Win32::Media::Audio::{
    IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, eCapture, eConsole,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};

use crate::dsp::{convert_to_protocol_pcm, CaptureFormat};
use crate::pipeline::Denoiser;
use crate::AudioError;
use crate::AudioSource;

/// Classify a WAVEFORMATEX into our CaptureFormat. Pure and testable.
pub fn classify(tag: u16, bits: u16, channels: u16, rate: u32, subformat_tag: Option<u32>) -> CaptureFormat {
    // 0xFFFE = WAVEFORMATEXTENSIBLE: the real tag is in SubFormat.
    let effective = if tag == 0xFFFE { subformat_tag.unwrap_or(1) } else { tag as u32 };
    let is_float = effective == 3; // IEEE float; 1 = PCM
    CaptureFormat {
        bits,
        channels: channels.max(1),
        rate: rate.max(1),
        is_float: is_float && bits == 32,
    }
}

/// Reads fields out of the mix format pointer.
fn parse_mix_format(wf: *const WAVEFORMATEX) -> CaptureFormat {
    // SAFETY: wf comes from IAudioClient::GetMixFormat and is valid until the
    // client is released; fields are plain reads.
    unsafe {
        let tag = (*wf).wFormatTag;
        let bits = (*wf).wBitsPerSample;
        let channels = (*wf).nChannels;
        let rate = (*wf).nSamplesPerSec;
        let subformat = if tag == 0xFFFE && (*wf).cbSize >= 22 {
            Some((*(wf as *const WAVEFORMATEXTENSIBLE)).SubFormat.data1)
        } else {
            None
        };
        classify(tag, bits, channels, rate, subformat)
    }
}

#[derive(Default)]
pub struct WasapiSource {
    client: Option<IAudioClient>,
    capture: Option<IAudioCaptureClient>,
    format: Option<CaptureFormat>,
    denoiser: Denoiser,
    active: bool,
}

impl WasapiSource {
    pub fn new() -> Self {
        Self::default()
    }
}

impl AudioSource for WasapiSource {
    fn start(&mut self) -> Result<(), AudioError> {
        if self.active {
            return Ok(());
        }
        // SAFETY: balanced CoInitializeEx / CoUninitialize in stop().
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .map_err(|e| AudioError::CaptureFailed(format!("CoInitializeEx: {e}")))?;
        }
        let result = (|| -> Result<(), AudioError> {
            // SAFETY: standard WASAPI activation sequence.
            unsafe {
                let enumerator: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                        .map_err(|e| AudioError::CaptureFailed(format!("MMDeviceEnumerator: {e}")))?;
                let device = enumerator
                    .GetDefaultAudioEndpoint(eCapture, eConsole)
                    .map_err(|e| AudioError::CaptureFailed(format!("no default microphone: {e}")))?;
                let client: IAudioClient = device
                    .Activate::<IAudioClient>(CLSCTX_ALL, None)
                    .map_err(|e| AudioError::CaptureFailed(format!("IAudioClient: {e}")))?;
                let wf = client
                    .GetMixFormat()
                    .map_err(|e| AudioError::CaptureFailed(format!("GetMixFormat: {e}")))?;
                let format = parse_mix_format(wf);
                // 1 s buffer in 100 ns units.
                client
                    .Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 10_000_000, 0, wf, None)
                    .map_err(|e| AudioError::CaptureFailed(format!("Initialize: {e}")))?;
                let capture: IAudioCaptureClient = client
                    .GetService()
                    .map_err(|e| AudioError::CaptureFailed(format!("IAudioCaptureClient: {e}")))?;
                client
                    .Start()
                    .map_err(|e| AudioError::CaptureFailed(format!("Start: {e}")))?;
                self.client = Some(client);
                self.capture = Some(capture);
                self.format = Some(format);
                self.denoiser = Denoiser::new();
                self.active = true;
            }
            Ok(())
        })();
        if result.is_err() {
            // SAFETY: matches the init above.
            unsafe { CoUninitialize() };
        }
        result
    }

    fn poll(&mut self) -> Result<Option<Vec<u8>>, AudioError> {
        if !self.active {
            return Ok(None);
        }
        let capture = self.capture.as_ref().expect("active implies capture client");
        let format = self.format.expect("active implies format");
        // SAFETY: all WASAPI calls follow the documented buffer lifecycle:
        // GetBuffer -> copy -> ReleaseBuffer.
        unsafe {
            let packet = capture
                .GetNextPacketSize()
                .map_err(|e| AudioError::CaptureFailed(format!("GetNextPacketSize: {e}")))?;
            if packet == 0 {
                return Ok(None);
            }
            let mut data: *mut u8 = std::ptr::null_mut();
            let mut frames = 0u32;
            let mut flags = 0u32;
            capture
                .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
                .map_err(|e| AudioError::CaptureFailed(format!("GetBuffer: {e}")))?;
            let bytes = frames as usize * format.channels as usize * (format.bits as usize / 8);
            let pcm = if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                let silence = vec![0u8; bytes];
                convert_to_protocol_pcm(&silence, format)
            } else {
                let slice = std::slice::from_raw_parts(data, bytes);
                convert_to_protocol_pcm(slice, format)
            };
            capture
                .ReleaseBuffer(frames)
                .map_err(|e| AudioError::CaptureFailed(format!("ReleaseBuffer: {e}")))?;
            // Pure-Rust RNNoise suppression on the 16 kHz protocol PCM.
            Ok(Some(self.denoiser.process(&pcm)))
        }
    }

    fn stop(&mut self) -> Result<Vec<u8>, AudioError> {
        if !self.active {
            return Ok(Vec::new());
        }
        // Drain any packets that were captured but not polled yet so the
        // end of the utterance is not clipped.
        let mut tail = Vec::new();
        for _ in 0..256 {
            match self.poll() {
                Ok(Some(chunk)) => tail.extend_from_slice(&chunk),
                _ => break,
            }
        }
        tail.extend_from_slice(&self.denoiser.flush());
        if let Some(client) = self.client.take() {
            // SAFETY: Stop on an initialized, started client.
            unsafe {
                let _ = client.Stop();
            }
        }
        self.capture = None;
        self.format = None;
        self.denoiser = Denoiser::new();
        self.active = false;
        // SAFETY: matches the CoInitializeEx in start().
        unsafe { CoUninitialize() };
        Ok(tail)
    }
}

impl Drop for WasapiSource {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_pcm16() {
        let f = classify(1, 16, 2, 48000, None);
        assert_eq!(f.bits, 16);
        assert!(!f.is_float);
        assert_eq!(f.channels, 2);
    }

    #[test]
    fn classify_float32() {
        let f = classify(3, 32, 2, 48000, None);
        assert!(f.is_float);
    }

    #[test]
    fn classify_extensible_float() {
        // WAVEFORMATEXTENSIBLE with SubFormat IEEE float
        let f = classify(0xFFFE, 32, 2, 48000, Some(3));
        assert!(f.is_float);
        // ...and with SubFormat PCM
        let f = classify(0xFFFE, 16, 2, 48000, Some(1));
        assert!(!f.is_float);
    }

    #[test]
    fn classify_extensible_without_subformat_defaults_to_pcm() {
        let f = classify(0xFFFE, 16, 1, 16000, None);
        assert!(!f.is_float);
    }

    #[test]
    fn classify_guards_zero() {
        let f = classify(1, 16, 0, 0, None);
        assert_eq!(f.channels, 1);
        assert_eq!(f.rate, 1);
    }
}
