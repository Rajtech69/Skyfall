//! UI Automation for Skyfall.
//!
//! The client reads the accessibility tree of the focused window and sends a
//! compact version to the model alongside the screenshot, so clicks can be
//! resolved to real elements instead of pixels. When an element is found the
//! client prefers UIA invoke/set-value over blind clicking.
//!
//! Everything sits behind [`UiaReader`] so the agent loop is testable with
//! [`FakeUiaReader`]; the COM implementation is [`Win32UiaReader`] (Windows).

use skyfall_protocol::action::{ImageRect, UiaMethod};
use skyfall_protocol::uia::UiaNode;

#[derive(Debug, thiserror::Error)]
pub enum UiaError {
    #[error("no focused window")]
    NoFocusedWindow,
    #[error("element not found: {0}")]
    ElementNotFound(String),
    #[error("element is disabled: {0}")]
    Disabled(String),
    #[error("uia call failed: {0}")]
    Failed(String),
    #[error("not implemented yet: {0}")]
    NotImplemented(&'static str),
}

/// The seam: all UIA access goes through this trait.
pub trait UiaReader {
    /// Compact accessibility tree of the focused window, at most `max_nodes`.
    /// Bounding rects are in frame-image space when a `frame` is supplied
    /// (the caller converts), otherwise virtual-screen physical pixels.
    fn focused_tree(&self, max_nodes: u32) -> Result<UiaNode, UiaError>;
    /// Drive an element identified by its path (e.g. "0/1/2").
    fn perform(&self, element_ref: &str, method: UiaMethod, value: Option<&str>) -> Result<(), UiaError>;
}

/// Recorded `perform` calls: `(element_ref, method, value)`.
pub type PerformedLog = std::sync::Arc<std::sync::Mutex<Vec<(String, UiaMethod, Option<String>)>>>;

/// Deterministic tree for tests.
#[derive(Debug, Default, Clone)]
pub struct FakeUiaReader {
    pub tree: Option<UiaNode>,
    pub performed: PerformedLog,
}

impl FakeUiaReader {
    pub fn with_tree(tree: UiaNode) -> Self {
        Self { tree: Some(tree), performed: Default::default() }
    }
}

impl UiaReader for FakeUiaReader {
    fn focused_tree(&self, _max_nodes: u32) -> Result<UiaNode, UiaError> {
        self.tree.clone().ok_or(UiaError::NoFocusedWindow)
    }

    fn perform(&self, element_ref: &str, method: UiaMethod, value: Option<&str>) -> Result<(), UiaError> {
        self.performed
            .lock()
            .expect("poisoned")
            .push((element_ref.to_string(), method, value.map(str::to_string)));
        Ok(())
    }
}

/// Example tree used by fake-based tests.
pub fn sample_tree() -> UiaNode {
    UiaNode {
        name: "Settings".into(),
        role: "window".into(),
        rect: ImageRect { x: 0, y: 0, w: 1280, h: 800 },
        value: None,
        focused: Some(true),
        disabled: Some(false),
        children: Some(vec![UiaNode {
            name: "Dark mode".into(),
            role: "toggle".into(),
            rect: ImageRect { x: 100, y: 200, w: 60, h: 24 },
            value: Some("off".into()),
            focused: None,
            disabled: None,
            children: None,
        }]),
    }
}

#[cfg(windows)]
mod win32;

#[cfg(windows)]
pub use win32::Win32UiaReader;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_reads_tree() {
        let fake = FakeUiaReader::with_tree(sample_tree());
        let tree = fake.focused_tree(100).unwrap();
        assert_eq!(tree.name, "Settings");
        assert_eq!(tree.count(), 2);
    }

    #[test]
    fn fake_without_tree_errors() {
        let fake = FakeUiaReader::default();
        assert!(matches!(fake.focused_tree(100), Err(UiaError::NoFocusedWindow)));
    }

    #[test]
    fn fake_records_performed_actions() {
        let fake = FakeUiaReader::with_tree(sample_tree());
        fake.perform("0/1", UiaMethod::SetValue, Some("on")).unwrap();
        let log = fake.performed.lock().unwrap();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].0, "0/1");
        assert_eq!(log[0].1, UiaMethod::SetValue);
        assert_eq!(log[0].2.as_deref(), Some("on"));
    }
}
