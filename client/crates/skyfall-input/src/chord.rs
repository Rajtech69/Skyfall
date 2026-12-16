//! Strict parser for key-chord strings like `ctrl+shift+t`, `enter`, `win`.
//!
//! Grammar: zero or more modifiers (`ctrl`, `alt`, `shift`, `win`, at most
//! one of each, case-insensitive), then exactly one key token which is
//! either a named key or a single character.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Modifier {
    Ctrl,
    Alt,
    Shift,
    Win,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// Printable ASCII / Unicode char typed via a virtual key.
    Char(char),
    Enter,
    Tab,
    Escape,
    Backspace,
    Delete,
    Space,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    F(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyChord {
    pub modifiers: [bool; 4], // ctrl, alt, shift, win
    pub key: Key,
}

impl KeyChord {
    pub fn with(mods: &[Modifier], key: Key) -> Self {
        let mut flags = [false; 4];
        for m in mods {
            flags[*m as usize] = true;
        }
        Self { modifiers: flags, key }
    }

    pub fn has(&self, m: Modifier) -> bool {
        self.modifiers[m as usize]
    }

    /// Modifiers in press order.
    pub fn modifiers(&self) -> impl Iterator<Item = Modifier> + '_ {
        [Modifier::Ctrl, Modifier::Alt, Modifier::Shift, Modifier::Win]
            .into_iter()
            .filter(|m| self.has(*m))
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ChordError {
    #[error("chord is empty")]
    Empty,
    #[error("duplicate modifier: {0}")]
    DuplicateModifier(String),
    #[error("unknown modifier: {0}")]
    UnknownModifier(String),
    #[error("chord must end with exactly one key, got: {0}")]
    MissingKey(String),
    #[error("unknown key: {0}")]
    UnknownKey(String),
}

/// Parse a chord string. Strict: unknown tokens are errors, never guesses.
///
/// The plus key itself is written `+` (alone) or as a trailing `++`
/// (`ctrl++` = Ctrl + '+'); a single trailing `+` is a typo and rejected.
pub fn parse_chord(s: &str) -> Result<KeyChord, ChordError> {
    let s = s.trim();
    if s.is_empty() {
        return Err(ChordError::Empty);
    }
    let (mods_part, key_token): (&str, &str) = if s == "+" {
        ("", "+")
    } else if let Some(mods) = s.strip_suffix("++") {
        (mods, "+")
    } else if s.ends_with('+') {
        return Err(ChordError::MissingKey(s.to_string()));
    } else {
        match s.rfind('+') {
            Some(idx) => (&s[..idx], &s[idx + 1..]),
            None => ("", s),
        }
    };

    let mut mods: Vec<Modifier> = Vec::new();
    if !mods_part.trim().is_empty() {
        for tok in mods_part.split('+').map(str::trim) {
            let m = match tok.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => Modifier::Ctrl,
                "alt" => Modifier::Alt,
                "shift" => Modifier::Shift,
                "win" | "meta" | "super" => Modifier::Win,
                other => {
                    if is_modifier_like(other) {
                        return Err(ChordError::DuplicateModifier(other.to_string()));
                    }
                    return Err(ChordError::UnknownModifier(other.to_string()));
                }
            };
            if mods.contains(&m) {
                return Err(ChordError::DuplicateModifier(tok.to_string()));
            }
            mods.push(m);
        }
    }
    if key_token.is_empty() || is_modifier_like(&key_token.to_ascii_lowercase()) {
        return Err(ChordError::MissingKey(s.to_string()));
    }
    let key = parse_key(key_token.trim())?;
    Ok(KeyChord::with(&mods, key))
}

fn is_modifier_like(s: &str) -> bool {
    matches!(s, "ctrl" | "control" | "alt" | "shift" | "win" | "meta" | "super")
}

fn parse_key(tok: &str) -> Result<Key, ChordError> {
    if tok.chars().count() == 1 {
        return Ok(Key::Char(tok.chars().next().expect("count 1")));
    }
    let lower = tok.to_ascii_lowercase();
    let key = match lower.as_str() {
        "enter" | "return" => Key::Enter,
        "tab" => Key::Tab,
        "esc" | "escape" => Key::Escape,
        "backspace" => Key::Backspace,
        "delete" | "del" => Key::Delete,
        "space" => Key::Space,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" | "page_up" => Key::PageUp,
        "pagedown" | "page_down" => Key::PageDown,
        f if f.starts_with('f') && f[1..].parse::<u8>().map(|n| (1..=24).contains(&n)).unwrap_or(false) => {
            Key::F(f[1..].parse().expect("checked above"))
        }
        _ => return Err(ChordError::UnknownKey(tok.to_string())),
    };
    Ok(key)
}

impl fmt::Display for KeyChord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for m in self.modifiers() {
            match m {
                Modifier::Ctrl => write!(f, "ctrl+")?,
                Modifier::Alt => write!(f, "alt+")?,
                Modifier::Shift => write!(f, "shift+")?,
                Modifier::Win => write!(f, "win+")?,
            }
        }
        match self.key {
            Key::Char(c) => write!(f, "{c}"),
            Key::F(n) => write!(f, "f{n}"),
            k => write!(f, "{k:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_key() {
        let c = parse_chord("enter").unwrap();
        assert_eq!(c, KeyChord::with(&[], Key::Enter));
    }

    #[test]
    fn modifier_combo() {
        let c = parse_chord("ctrl+shift+t").unwrap();
        assert_eq!(c, KeyChord::with(&[Modifier::Ctrl, Modifier::Shift], Key::Char('t')));
        assert!(c.has(Modifier::Ctrl));
        assert!(c.has(Modifier::Shift));
        assert!(!c.has(Modifier::Alt));
    }

    #[test]
    fn case_and_spacing_insensitive() {
        let a = parse_chord("Ctrl + Alt + Delete").unwrap();
        let b = parse_chord("ctrl+alt+delete").unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn function_keys() {
        assert_eq!(parse_chord("f12").unwrap().key, Key::F(12));
        assert!(parse_chord("f25").is_err());
        assert!(parse_chord("f0").is_err());
    }

    #[test]
    fn single_char_key() {
        assert_eq!(parse_chord("a").unwrap().key, Key::Char('a'));
        assert_eq!(parse_chord("A").unwrap().key, Key::Char('A'));
        assert_eq!(parse_chord("+").unwrap().key, Key::Char('+'));
        assert_eq!(parse_chord("?") .unwrap().key, Key::Char('?'));
    }

    #[test]
    fn plus_key_with_modifiers() {
        let c = parse_chord("ctrl++").unwrap();
        assert_eq!(c.key, Key::Char('+'));
        assert!(c.has(Modifier::Ctrl));
        let c = parse_chord("ctrl+shift++").unwrap();
        assert_eq!(c.key, Key::Char('+'));
        assert!(c.has(Modifier::Ctrl) && c.has(Modifier::Shift));
    }

    #[test]
    fn duplicate_modifier_rejected() {
        assert_eq!(parse_chord("ctrl+ctrl+t"), Err(ChordError::DuplicateModifier("ctrl".into())));
    }

    #[test]
    fn unknown_modifier_rejected() {
        assert_eq!(parse_chord("hyper+t"), Err(ChordError::UnknownModifier("hyper".into())));
    }

    #[test]
    fn missing_key_rejected() {
        assert_eq!(parse_chord("ctrl+"), Err(ChordError::MissingKey("ctrl+".into())));
        assert_eq!(parse_chord("ctrl+shift"), Err(ChordError::MissingKey("ctrl+shift".into())));
    }

    #[test]
    fn unknown_key_rejected() {
        assert_eq!(parse_chord("ctrl+frobnicate"), Err(ChordError::UnknownKey("frobnicate".into())));
    }

    #[test]
    fn empty_rejected() {
        assert_eq!(parse_chord(""), Err(ChordError::Empty));
        assert_eq!(parse_chord("   "), Err(ChordError::Empty));
    }

    #[test]
    fn display_roundtrip() {
        let c = parse_chord("ctrl+alt+shift+win+x").unwrap();
        let s = c.to_string();
        assert_eq!(parse_chord(&s).unwrap(), c);
    }
}
