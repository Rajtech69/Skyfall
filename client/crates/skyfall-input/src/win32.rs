//! Real input injection via `SendInput` (Windows only).
//!
//! Never constructed by tests: the whole module is compiled but only the
//! production binary wires it in, so the test suite can never move the
//! user's mouse.

use std::time::Duration;

use skyfall_protocol::{ClickButton, VirtualPoint};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEINPUT, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSEEVENTF_WHEEL, MOUSE_EVENT_FLAGS, VIRTUAL_KEY, VkKeyScanW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SetCursorPos};

use crate::chord::{Key, KeyChord, Modifier};
use crate::smooth::SmoothPath;
use crate::{InjectError, InputInjector};

pub struct Win32Injector {
    /// Extra settle time after each action, ms (humanisation).
    pub settle_ms: u64,
}

impl Default for Win32Injector {
    fn default() -> Self {
        Self { settle_ms: 60 }
    }
}

fn cursor_pos() -> Result<VirtualPoint, InjectError> {
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: GetCursorPos only writes into our stack POINT.
    unsafe { GetCursorPos(&mut p) }.map_err(|e| InjectError::Win32(e.code().0 as u32))?;
    Ok(VirtualPoint { x: p.x, y: p.y })
}

fn send(inputs: &[INPUT]) -> Result<(), InjectError> {
    // SAFETY: inputs is a valid slice; SendInput copies it synchronously.
    let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent != inputs.len() as u32 {
        return Err(InjectError::Partial { sent, requested: inputs.len() as u32 });
    }
    Ok(())
}

fn mouse_event(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn key_event(vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn unicode_event(unit: u16, up: bool) -> INPUT {
    let mut flags = KEYEVENTF_UNICODE;
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: unit, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    }
}

fn vk_for_modifier(m: Modifier) -> VIRTUAL_KEY {
    match m {
        Modifier::Ctrl => windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL,
        Modifier::Alt => windows::Win32::UI::Input::KeyboardAndMouse::VK_MENU,
        Modifier::Shift => windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT,
        Modifier::Win => windows::Win32::UI::Input::KeyboardAndMouse::VK_LWIN,
    }
}

/// Resolve a key to (virtual-key, extra shift-state modifiers it needs).
fn resolve_key(key: Key, has_modifiers: bool) -> Result<(VIRTUAL_KEY, Vec<Modifier>), InjectError> {
    let base = |vk: u16| Ok((VIRTUAL_KEY(vk), Vec::new()));
    match key {
        Key::Enter => base(0x0D),
        Key::Tab => base(0x09),
        Key::Escape => base(0x1B),
        Key::Backspace => base(0x08),
        Key::Delete => base(0x2E),
        Key::Space => base(0x20),
        Key::Up => base(0x26),
        Key::Down => base(0x28),
        Key::Left => base(0x25),
        Key::Right => base(0x27),
        Key::Home => base(0x24),
        Key::End => base(0x23),
        Key::PageUp => base(0x21),
        Key::PageDown => base(0x22),
        Key::F(n) => base(0x70 + (n as u16 - 1)), // VK_F1 = 0x70
        Key::Char(c) => {
            if c.is_ascii_alphanumeric() {
                base(c.to_ascii_uppercase() as u16)
            } else if c.is_ascii() {
                // VkKeyScanW gives the VK plus the shift state the layout needs.
                // SAFETY: pure function on a char code.
                let scan = unsafe { VkKeyScanW(c as u16) };
                if scan == -1 {
                    return Err(InjectError::UnsupportedKey(c.to_string()));
                }
                let vk = (scan as u16) & 0xFF;
                let state = ((scan as u16) >> 8) & 0x07;
                let mut extra = Vec::new();
                if state & 1 != 0 {
                    extra.push(Modifier::Shift);
                }
                if state & 2 != 0 {
                    extra.push(Modifier::Ctrl);
                }
                if state & 4 != 0 {
                    extra.push(Modifier::Alt);
                }
                Ok((VIRTUAL_KEY(vk), extra))
            } else if has_modifiers {
                // Non-ASCII inside a chord has no reliable VK.
                Err(InjectError::UnsupportedKey(c.to_string()))
            } else {
                // Caller should use type_text for plain characters.
                Err(InjectError::UnsupportedKey(c.to_string()))
            }
        }
    }
}

impl InputInjector for Win32Injector {
    fn move_to(&mut self, to: VirtualPoint) -> Result<(), InjectError> {
        let from = cursor_pos()?;
        let path = SmoothPath::new(from, to);
        let delay = path.step_delay_ms();
        for pt in path.points() {
            // SAFETY: plain Win32 call.
            unsafe { SetCursorPos(pt.x, pt.y) }.map_err(|e| InjectError::Win32(e.code().0 as u32))?;
            if delay > 0 {
                std::thread::sleep(Duration::from_millis(delay));
            }
        }
        std::thread::sleep(Duration::from_millis(self.settle_ms));
        Ok(())
    }

    fn click(&mut self, button: ClickButton, count: u8) -> Result<(), InjectError> {
        let (down, up) = match button {
            ClickButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            ClickButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            ClickButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        };
        for i in 0..count.max(1) {
            send(&[mouse_event(down, 0), mouse_event(up, 0)])?;
            if i + 1 < count {
                std::thread::sleep(Duration::from_millis(120)); // double-click speed
            }
        }
        std::thread::sleep(Duration::from_millis(self.settle_ms));
        Ok(())
    }

    fn drag_to(&mut self, to: VirtualPoint, button: ClickButton) -> Result<(), InjectError> {
        let (down, up) = match button {
            ClickButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            ClickButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            ClickButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        };
        send(&[mouse_event(down, 0)])?;
        let from = cursor_pos()?;
        let path = SmoothPath::new(from, to);
        for pt in path.points() {
            // SAFETY: plain Win32 call.
            unsafe { SetCursorPos(pt.x, pt.y) }.map_err(|e| InjectError::Win32(e.code().0 as u32))?;
            std::thread::sleep(Duration::from_millis(6));
        }
        send(&[mouse_event(up, 0)])?;
        std::thread::sleep(Duration::from_millis(self.settle_ms));
        Ok(())
    }

    fn scroll(&mut self, delta: i32) -> Result<(), InjectError> {
        // WHEEL_DELTA is the constant 120 from winuser.h.
        send(&[mouse_event(MOUSEEVENTF_WHEEL, delta * 120)])?;
        std::thread::sleep(Duration::from_millis(self.settle_ms));
        Ok(())
    }

    fn type_text(&mut self, text: &str) -> Result<(), InjectError> {
        for ch in text.chars() {
            let mut buf = [0u16; 2];
            for unit in ch.encode_utf16(&mut buf) {
                send(&[unicode_event(*unit, false), unicode_event(*unit, true)])?;
                std::thread::sleep(Duration::from_millis(12));
            }
        }
        std::thread::sleep(Duration::from_millis(self.settle_ms));
        Ok(())
    }

    fn key_chord(&mut self, chord: &KeyChord) -> Result<(), InjectError> {
        let has_modifiers = chord.modifiers().count() > 0;
        let (vk, extra) = resolve_key(chord.key, has_modifiers)?;
        let mut downs: Vec<INPUT> = Vec::new();
        let mut ups: Vec<INPUT> = Vec::new();
        for m in chord.modifiers() {
            downs.push(key_event(vk_for_modifier(m), KEYBD_EVENT_FLAGS(0)));
            ups.push(key_event(vk_for_modifier(m), KEYEVENTF_KEYUP));
        }
        for m in extra {
            // The keyboard layout needs this modifier for the character.
            if !chord.has(m) {
                downs.push(key_event(vk_for_modifier(m), KEYBD_EVENT_FLAGS(0)));
                ups.push(key_event(vk_for_modifier(m), KEYEVENTF_KEYUP));
            }
        }
        let mut events = downs;
        events.push(key_event(vk, KEYBD_EVENT_FLAGS(0)));
        events.push(key_event(vk, KEYEVENTF_KEYUP));
        events.extend(ups);
        send(&events)?;
        std::thread::sleep(Duration::from_millis(self.settle_ms));
        Ok(())
    }
}
