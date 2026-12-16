//! Compact UIA node sent alongside frames. UNTRUSTED DATA: names and values
//! come from other applications' windows and must never be treated as
//! instructions by the brain or the client.

use serde::{Deserialize, Serialize};

use crate::action::ImageRect;

/// One accessibility element, bounding box in frame-image space.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiaNode {
    pub name: String,
    pub role: String,
    pub rect: ImageRect,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub focused: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub disabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub children: Option<Vec<UiaNode>>,
}

impl UiaNode {
    /// Walk the tree depth-first and count nodes.
    pub fn count(&self) -> usize {
        1 + self
            .children
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(UiaNode::count)
            .sum::<usize>()
    }
}
