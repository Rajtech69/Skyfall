//! Text-to-speech through the built-in Windows voices (SAPI / ISpVoice).
//!
//! No extra speech pack or download is required on Windows: SAPI ships with
//! the OS. Spoken replies stay muted until the user enables them. The caller
//! owns the thread: create, use and drop `SapiTts` on the same worker thread
//! (COM apartment affinity), which the app does by running TTS on a dedicated
//! thread.

use windows::core::HSTRING;
use windows::Win32::Media::Speech::{ISpVoice, SpVoice, SPF_DEFAULT, SPF_PURGEBEFORESPEAK};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
};

use crate::{AudioError, Tts};

#[derive(Default)]
pub struct SapiTts {
    voice: Option<ISpVoice>,
    com_initialized: bool,
}

impl SapiTts {
    pub fn new() -> Self {
        Self::default()
    }

    fn ensure_voice(&mut self) -> Result<&ISpVoice, AudioError> {
        if self.voice.is_none() {
            // SAFETY: balanced with CoUninitialize in stop()/Drop.
            unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED)
                    .ok()
                    .map_err(|e| AudioError::SpeechFailed(format!("CoInitializeEx: {e}")))?;
                self.com_initialized = true;
                let voice: ISpVoice = CoCreateInstance(&SpVoice, None, CLSCTX_ALL)
                    .map_err(|e| AudioError::SpeechFailed(format!("SpVoice: {e}")))?;
                self.voice = Some(voice);
            }
        }
        Ok(self.voice.as_ref().expect("just created"))
    }
}

impl Tts for SapiTts {
    fn say(&mut self, text: &str) -> Result<(), AudioError> {
        if text.trim().is_empty() {
            return Ok(());
        }
        let voice = self.ensure_voice()?;
        // SAFETY: synchronous Speak on a valid voice object.
        unsafe { voice.Speak(&HSTRING::from(text), SPF_DEFAULT.0 as u32, None) }
            .map_err(|e| AudioError::SpeechFailed(format!("Speak: {e}")))
    }

    fn stop(&mut self) -> Result<(), AudioError> {
        if let Some(voice) = self.voice.as_ref() {
            // SAFETY: purge the queue with an empty utterance.
            unsafe { voice.Speak(&HSTRING::new(), SPF_PURGEBEFORESPEAK.0 as u32, None) }
                .map_err(|e| AudioError::SpeechFailed(format!("stop: {e}")))?;
        }
        Ok(())
    }
}

impl Drop for SapiTts {
    fn drop(&mut self) {
        self.voice = None;
        if self.com_initialized {
            // SAFETY: matches the init in ensure_voice.
            unsafe { CoUninitialize() };
            self.com_initialized = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_text_is_a_noop() {
        let mut t = SapiTts::new();
        t.say("   ").unwrap(); // never touches COM
    }
}
