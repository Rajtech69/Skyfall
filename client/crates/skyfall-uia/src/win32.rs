//! Real UI Automation (Windows, COM).
//!
//! Every call runs on a freshly COM-initialized MTA thread context and is
//! torn down afterwards, so the rest of the app never holds COM references.
//! The tree is the *control view* of the focused window, depth- and
//! size-capped. Bounding rects are converted into frame-image space when a
//! frame is attached (UIA reports physical virtual-screen pixels in a
//! Per-Monitor-V2 process). Password fields are reported as role
//! "passwordfield" and their value is never read.

use skyfall_core::coords::{virtual_to_image, FrameMeta};
use skyfall_protocol::action::{ImageRect, UiaMethod};
use skyfall_protocol::uia::UiaNode;
use windows::core::BSTR;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationExpandCollapsePattern,
    IUIAutomationInvokePattern, IUIAutomationSelectionItemPattern, IUIAutomationTogglePattern,
    IUIAutomationTreeWalker, IUIAutomationValuePattern, UIA_ExpandCollapsePatternId,
    UIA_InvokePatternId, UIA_SelectionItemPatternId, UIA_TogglePatternId, UIA_ValuePatternId,
};

use crate::{UiaError, UiaReader};

/// Maximum tree depth sent to the model.
const MAX_DEPTH: u32 = 12;

/// Reads and drives the focused window's accessibility tree.
#[derive(Debug, Default, Clone)]
pub struct Win32UiaReader {
    /// When set, UIA rects are converted from virtual-screen px to image px.
    pub frame: Option<FrameMeta>,
}

impl Win32UiaReader {
    pub fn new(frame: Option<FrameMeta>) -> Self {
        Self { frame }
    }
}

/// Run `f` with COM initialized on this thread.
fn with_com<T>(f: impl FnOnce() -> Result<T, UiaError>) -> Result<T, UiaError> {
    // SAFETY: balanced CoInitializeEx / CoUninitialize on the same thread.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|e| UiaError::Failed(format!("CoInitializeEx: {e}")))?;
    }
    let result = f();
    // SAFETY: matches the successful init above.
    unsafe { CoUninitialize() };
    result
}

fn automation() -> Result<IUIAutomation, UiaError> {
    // SAFETY: standard in-proc COM activation of the UIA singleton.
    unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| UiaError::Failed(format!("CoCreateInstance(CUIAutomation): {e}")))
}

/// UIA control-type id -> short role name used in prompts and by the gate.
fn role_name(control_type: i32) -> &'static str {
    // Values from UIAutomationClient.h (UIA_*ControlTypeId).
    match control_type {
        50000 => "button",
        50001 => "calendar",
        50002 => "checkbox",
        50003 => "combobox",
        50004 => "edit",
        50005 => "hyperlink",
        50006 => "image",
        50007 => "listitem",
        50008 => "list",
        50009 => "menu",
        50010 => "menubar",
        50011 => "menuitem",
        50012 => "progressbar",
        50013 => "radiobutton",
        50014 => "scrollbar",
        50015 => "slider",
        50016 => "spinner",
        50017 => "statusbar",
        50018 => "tab",
        50019 => "tabitem",
        50020 => "text",
        50021 => "toolbar",
        50022 => "tooltip",
        50023 => "tree",
        50024 => "treeitem",
        50025 => "custom",
        50026 => "group",
        50027 => "thumb",
        50028 => "datagrid",
        50029 => "dataitem",
        50030 => "document",
        50031 => "splitbutton",
        50032 => "window",
        50033 => "pane",
        50034 => "header",
        50035 => "headeritem",
        50036 => "table",
        50037 => "titlebar",
        50038 => "separator",
        _ => "other",
    }
}

fn bstr_to_string(b: &BSTR) -> String {
    b.display().to_string()
}

fn rect_to_image(rect: &windows::Win32::Foundation::RECT, frame: Option<&FrameMeta>) -> ImageRect {
    let (x0, y0, x1, y1) = (rect.left, rect.top, rect.right, rect.bottom);
    match frame {
        Some(f) => {
            let tl = virtual_to_image(skyfall_protocol::action::VirtualPoint { x: x0, y: y0 }, f)
                .unwrap_or(skyfall_protocol::action::ImagePoint { x: 0, y: 0 });
            let br = virtual_to_image(skyfall_protocol::action::VirtualPoint { x: x1, y: y1 }, f)
                .unwrap_or(skyfall_protocol::action::ImagePoint { x: tl.x + 1, y: tl.y + 1 });
            ImageRect {
                x: tl.x,
                y: tl.y,
                w: br.x.saturating_sub(tl.x).max(1),
                h: br.y.saturating_sub(tl.y).max(1),
            }
        }
        None => ImageRect {
            x: x0.max(0) as u32,
            y: y0.max(0) as u32,
            w: ((x1 - x0).max(1)) as u32,
            h: ((y1 - y0).max(1)) as u32,
        },
    }
}

/// Walk one subtree into `out`, appending at most the remaining node budget.
fn walk(
    reader: &Win32UiaReader,
    walker: &IUIAutomationTreeWalker,
    element: &IUIAutomationElement,
    path: &str,
    depth: u32,
    budget: &mut u32,
    out: &mut Vec<UiaNode>,
) {
    if *budget == 0 || depth > MAX_DEPTH {
        return;
    }
    // SAFETY: property getters on a valid element within the COM apartment.
    let node = unsafe {
        let name = element.CurrentName().map(|b| bstr_to_string(&b)).unwrap_or_default();
        let is_password = element.CurrentIsPassword().map(|b| b.as_bool()).unwrap_or(false);
        let control_type = element.CurrentControlType().map(|t| t.0).unwrap_or(50025);
        let rect = element.CurrentBoundingRectangle().unwrap_or_default();
        let enabled = element.CurrentIsEnabled().map(|b| b.as_bool()).unwrap_or(true);
        let focused = element.CurrentHasKeyboardFocus().map(|b| b.as_bool()).unwrap_or(false);
        let value = if is_password {
            None // never read password values
        } else {
            element
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .ok()
                .and_then(|p| p.CurrentValue().ok())
                .map(|b| {
                    let mut s = bstr_to_string(&b);
                    s.truncate(256);
                    s
                })
        };
        UiaNode {
            name: {
                let mut n = name;
                n.truncate(256);
                n
            },
            role: if is_password { "passwordfield".to_string() } else { role_name(control_type).to_string() },
            rect: rect_to_image(&rect, reader.frame.as_ref()),
            value,
            focused: Some(focused),
            disabled: Some(!enabled),
            children: None,
        }
    };
    *budget -= 1;
    out.push(node);

    // Children
    let mut children: Vec<UiaNode> = Vec::new();
    // SAFETY: tree-walker calls on valid elements.
    let mut child = unsafe { walker.GetFirstChildElement(element) }.ok();
    let mut index = 0u32;
    while let Some(c) = child {
        if *budget == 0 {
            break;
        }
        let child_path = format!("{path}/{index}");
        walk(reader, walker, &c, &child_path, depth + 1, budget, &mut children);
        // SAFETY: as above.
        child = unsafe { walker.GetNextSiblingElement(&c) }.ok();
        index += 1;
    }
    if !children.is_empty() {
        out.last_mut().expect("just pushed").children = Some(children);
    }
}

/// Find an element by its path ("0", "0/1", "0/1/2") under the focused window.
fn find_by_path(
    walker: &IUIAutomationTreeWalker,
    root: &IUIAutomationElement,
    path: &str,
) -> Result<IUIAutomationElement, UiaError> {
    let parts: Vec<usize> = path
        .split('/')
        .map(|p| p.parse::<usize>())
        .collect::<Result<_, _>>()
        .map_err(|_| UiaError::ElementNotFound(format!("malformed path {path:?}")))?;
    if parts.is_empty() || parts[0] != 0 {
        return Err(UiaError::ElementNotFound(format!("path must start at 0: {path:?}")));
    }
    let mut current = root.clone();
    for &idx in &parts[1..] {
        // SAFETY: tree-walker calls on valid elements.
        let mut child = unsafe { walker.GetFirstChildElement(&current) }
            .map_err(|e| UiaError::ElementNotFound(format!("{path}: {e}")))?;
        for _ in 0..idx {
            // SAFETY: as above.
            child = unsafe { walker.GetNextSiblingElement(&child) }
                .map_err(|e| UiaError::ElementNotFound(format!("{path}: {e}")))?;
        }
        current = child;
    }
    Ok(current)
}

impl UiaReader for Win32UiaReader {
    fn focused_tree(&self, max_nodes: u32) -> Result<UiaNode, UiaError> {
        with_com(|| {
            let automation = automation()?;
            // SAFETY: COM objects are valid inside this initialized apartment.
            let root = unsafe { automation.GetFocusedElement() }.map_err(|_| UiaError::NoFocusedWindow)?;
            let walker: IUIAutomationTreeWalker =
                unsafe { automation.ControlViewWalker() }.map_err(|e| UiaError::Failed(format!("walker: {e}")))?;
            let mut nodes = Vec::new();
            let mut budget = max_nodes;
            walk(self, &walker, &root, "0", 0, &mut budget, &mut nodes);
            nodes.pop().ok_or(UiaError::NoFocusedWindow)
        })
    }

    fn perform(&self, element_ref: &str, method: UiaMethod, value: Option<&str>) -> Result<(), UiaError> {
        with_com(|| {
            let automation = automation()?;
            // SAFETY: COM objects are valid inside this initialized apartment.
            let root = unsafe { automation.GetFocusedElement() }.map_err(|_| UiaError::NoFocusedWindow)?;
            let walker = unsafe { automation.ControlViewWalker() }.map_err(|e| UiaError::Failed(format!("walker: {e}")))?;
            let element = find_by_path(&walker, &root, element_ref)?;
            let enabled = unsafe { element.CurrentIsEnabled() }.map(|b| b.as_bool()).unwrap_or(true);
            if !enabled {
                return Err(UiaError::Disabled(element_ref.to_string()));
            }
            let bstr = value.map(|v| BSTR::from(v.to_string()));
            // SAFETY: pattern calls on a valid element; each pattern is checked
            // for support first (GetCurrentPatternAs errors when unsupported).
            unsafe {
                match method {
                    UiaMethod::Invoke => element
                        .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                        .map_err(|e| UiaError::Failed(format!("invoke unsupported: {e}")))?
                        .Invoke()
                        .map_err(|e| UiaError::Failed(format!("invoke: {e}"))),
                    UiaMethod::SetValue => element
                        .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                        .map_err(|e| UiaError::Failed(format!("set_value unsupported: {e}")))?
                        .SetValue(&bstr.unwrap_or_default())
                        .map_err(|e| UiaError::Failed(format!("set_value: {e}"))),
                    UiaMethod::Toggle => element
                        .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
                        .map_err(|e| UiaError::Failed(format!("toggle unsupported: {e}")))?
                        .Toggle()
                        .map_err(|e| UiaError::Failed(format!("toggle: {e}"))),
                    UiaMethod::Select => element
                        .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
                        .map_err(|e| UiaError::Failed(format!("select unsupported: {e}")))?
                        .Select()
                        .map_err(|e| UiaError::Failed(format!("select: {e}"))),
                    UiaMethod::Expand => element
                        .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
                        .map_err(|e| UiaError::Failed(format!("expand unsupported: {e}")))?
                        .Expand()
                        .map_err(|e| UiaError::Failed(format!("expand: {e}"))),
                    UiaMethod::Focus => {
                        element.SetFocus().map_err(|e| UiaError::Failed(format!("focus: {e}")))
                    }
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_focused_window_tree() {
        // Read-only COM walk; injects no input.
        let reader = Win32UiaReader::default();
        match reader.focused_tree(200) {
            Ok(tree) => {
                assert!(!tree.role.is_empty());
                assert!(tree.count() >= 1);
                println!(
                    "uia root: {} {:?} ({} nodes)",
                    tree.role,
                    tree.name,
                    tree.count()
                );
            }
            Err(UiaError::NoFocusedWindow) => {
                eprintln!("no focused window in this session; skipping");
            }
            Err(e) => panic!("unexpected uia error: {e}"),
        }
    }
}
