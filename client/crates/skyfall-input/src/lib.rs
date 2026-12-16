//! Input injection for Skyfall.
//!
//! All Win32 calls sit behind the [`InputInjector`] trait so the rest of the
//! client (and every test) can run against [`FakeInjector`]. The real
//! implementation sends humanised, eased cursor motion and Unicode text via
//! `SendInput`.

pub mod chord;
pub mod smooth;

use skyfall_protocol::{ClickButton, VirtualPoint};

pub use chord::{parse_chord, KeyChord, ChordError, Key, Modifier};
pub use smooth::SmoothPath;

/// Everything the client is allowed to do to the user's input devices.
/// Implementations: `Win32Injector` (real) and `FakeInjector` (tests).
pub trait InputInjector {
    /// Move the cursor to `to`. Implementations should animate smoothly.
    fn move_to(&mut self, to: VirtualPoint) -> Result<(), InjectError>;
    /// Click `count` times with `button` at the current position.
    fn click(&mut self, button: ClickButton, count: u8) -> Result<(), InjectError>;
    /// Press `button`, glide from current position to `to`, release.
    fn drag_to(&mut self, to: VirtualPoint, button: ClickButton) -> Result<(), InjectError>;
    /// Scroll wheel `delta` notches (positive = up) at the current position.
    fn scroll(&mut self, delta: i32) -> Result<(), InjectError>;
    /// Type Unicode text.
    fn type_text(&mut self, text: &str) -> Result<(), InjectError>;
    /// Press and release a key chord like `ctrl+shift+t`.
    fn key_chord(&mut self, chord: &KeyChord) -> Result<(), InjectError>;
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum InjectError {
    #[error("SendInput reported {sent} of {requested} events inserted")]
    Partial { sent: u32, requested: u32 },
    #[error("windows error {0}")]
    Win32(u32),
    #[error("unsupported key: {0}")]
    UnsupportedKey(String),
}

/// Records calls instead of touching the real input stack. Never used by the
/// production binary; essential for integration tests.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FakeInjector {
    pub moves: Vec<VirtualPoint>,
    pub clicks: Vec<(ClickButton, u8)>,
    pub drags: Vec<(VirtualPoint, ClickButton)>,
    pub scrolls: Vec<i32>,
    pub texts: Vec<String>,
    pub chords: Vec<KeyChord>,
}

impl InputInjector for FakeInjector {
    fn move_to(&mut self, to: VirtualPoint) -> Result<(), InjectError> {
        self.moves.push(to);
        Ok(())
    }

    fn click(&mut self, button: ClickButton, count: u8) -> Result<(), InjectError> {
        self.clicks.push((button, count));
        Ok(())
    }

    fn drag_to(&mut self, to: VirtualPoint, button: ClickButton) -> Result<(), InjectError> {
        self.drags.push((to, button));
        Ok(())
    }

    fn scroll(&mut self, delta: i32) -> Result<(), InjectError> {
        self.scrolls.push(delta);
        Ok(())
    }

    fn type_text(&mut self, text: &str) -> Result<(), InjectError> {
        self.texts.push(text.to_string());
        Ok(())
    }

    fn key_chord(&mut self, chord: &KeyChord) -> Result<(), InjectError> {
        self.chords.push(*chord);
        Ok(())
    }
}

#[cfg(windows)]
mod win32;

#[cfg(windows)]
pub use win32::Win32Injector;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_injector_records_everything() {
        let mut inj = FakeInjector::default();
        inj.move_to(VirtualPoint { x: 1, y: 2 }).unwrap();
        inj.click(ClickButton::Left, 2).unwrap();
        inj.drag_to(VirtualPoint { x: 3, y: 4 }, ClickButton::Left).unwrap();
        inj.scroll(-2).unwrap();
        inj.type_text("hi").unwrap();
        inj.key_chord(&parse_chord("ctrl+t").unwrap()).unwrap();
        assert_eq!(inj.moves, vec![VirtualPoint { x: 1, y: 2 }]);
        assert_eq!(inj.clicks, vec![(ClickButton::Left, 2)]);
        assert_eq!(inj.drags, vec![(VirtualPoint { x: 3, y: 4 }, ClickButton::Left)]);
        assert_eq!(inj.scrolls, vec![-2]);
        assert_eq!(inj.texts, vec!["hi".to_string()]);
        assert_eq!(inj.chords.len(), 1);
    }
}
