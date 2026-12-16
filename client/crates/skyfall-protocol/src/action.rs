//! Actions the brain can ask the client to perform.
//!
//! Every `x`/`y` is a pixel in the IMAGE space of the frame the action was
//! decided from (see `Frame`). The client maps image px -> virtual-screen px
//! before touching the input stack.

use serde::{Deserialize, Serialize};

/// Point in frame-image space (0-based, non-negative).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImagePoint {
    pub x: u32,
    pub y: u32,
}

/// Rectangle in frame-image space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl ImageRect {
    /// Does this rect contain the point?
    pub fn contains(&self, p: ImagePoint) -> bool {
        p.x >= self.x
            && p.y >= self.y
            && p.x < self.x.saturating_add(self.w)
            && p.y < self.y.saturating_add(self.h)
    }
}

/// Point in Windows virtual-screen coordinates (physical pixels,
/// Per-Monitor-V2 aware process; origin may be negative).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VirtualPoint {
    pub x: i32,
    pub y: i32,
}

/// Size in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SizePx {
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickButton {
    #[default]
    Left,
    Right,
    Middle,
}

/// Which UIA pattern to use on an element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiaMethod {
    Invoke,
    SetValue,
    Toggle,
    Select,
    Expand,
    Focus,
}

fn one() -> u8 {
    1
}

/// One step of the agent loop. Tagged by `kind`.
///
/// Note: serde does not support `deny_unknown_fields` on internally tagged
/// enums; strictness comes from schema validation (`Envelope::parse_strict`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    MouseMove {
        x: u32,
        y: u32,
    },
    Click {
        x: u32,
        y: u32,
        #[serde(default)]
        button: ClickButton,
        #[serde(default = "one")]
        clicks: u8,
    },
    Drag {
        from: ImagePoint,
        to: ImagePoint,
        #[serde(default)]
        button: ClickButton,
    },
    Scroll {
        x: u32,
        y: u32,
        /// Wheel notches; positive = up.
        delta: i32,
    },
    Key {
        /// e.g. "ctrl+shift+t", "enter", "win".
        combo: String,
    },
    TypeText {
        text: String,
        /// Optional: click here before typing.
        #[serde(skip_serializing_if = "Option::is_none", default)]
        pos: Option<ImagePoint>,
    },
    Wait {
        ms: u32,
    },
    /// Overlay-only: draw a box. Never touches input. Allowed in Guide mode.
    Highlight {
        rect: ImageRect,
    },
    /// Overlay-only: point an arrow at a spot. Allowed in Guide mode.
    PointAt {
        x: u32,
        y: u32,
    },
    /// Drive a UI Automation element instead of blind-clicking.
    Uia {
        /// Element path inside the frame's UIA tree.
        #[serde(rename = "ref")]
        element_ref: String,
        method: UiaMethod,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        value: Option<String>,
        /// Fallback click position if the UIA method fails.
        #[serde(skip_serializing_if = "Option::is_none", default)]
        pos: Option<ImagePoint>,
        #[serde(default)]
        fallback_click: bool,
    },
}

impl Action {
    /// True for overlay-only actions that never touch the input stack.
    /// These are the only actions allowed in Guide mode.
    pub fn is_overlay_only(&self) -> bool {
        matches!(self, Action::Highlight { .. } | Action::PointAt { .. })
    }
}
