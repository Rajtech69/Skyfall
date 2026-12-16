//! Screen capture for Skyfall.
//!
//! [`ScreenCapturer`] is the seam: the real implementation uses
//! Windows.Graphics.Capture with a DXGI Desktop Duplication fallback, while
//! [`FakeCapturer`] lets the whole agent loop be tested without a desktop.
//!
//! Frames are downscaled before leaving the machine: `max_px` caps the long
//! edge of the image the model sees.

use skyfall_core::coords::DisplayInfo;
use skyfall_protocol::SizePx;
use skyfall_protocol::VirtualPoint;

#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("display not found: {0}")]
    DisplayNotFound(String),
    #[error("capture failed: {0}")]
    Failed(String),
    #[error("not implemented yet: {0}")]
    NotImplemented(&'static str),
    #[error("windows error {0}")]
    Win32(u32),
}

/// One captured, downscaled frame ready to become a `frame` message.
#[derive(Debug, Clone, PartialEq)]
pub struct CapturedFrame {
    /// Virtual-screen px of the captured region's top-left.
    pub origin: VirtualPoint,
    /// Real captured size in physical px.
    pub size_px: SizePx,
    /// DPI scale of the captured monitor.
    pub scale: f64,
    /// Downscaled image dimensions.
    pub image_w: u32,
    pub image_h: u32,
    /// Encoded PNG bytes of the downscaled image.
    pub png: Vec<u8>,
}

/// The seam: everything capture-related goes through this trait.
pub trait ScreenCapturer {
    /// Enumerate monitors (virtual-screen origins, physical sizes, DPI scale).
    fn displays(&self) -> Result<Vec<DisplayInfo>, CaptureError>;
    /// Capture one monitor, downscale so the long edge is at most `max_px`.
    fn capture(&self, display_id: &str, max_px: u32) -> Result<CapturedFrame, CaptureError>;
}

/// Deterministic in-memory capturer for tests: one 1920x1080 display,
/// a solid-color "screenshot" of the requested size.
#[derive(Debug, Default)]
pub struct FakeCapturer;

impl ScreenCapturer for FakeCapturer {
    fn displays(&self) -> Result<Vec<DisplayInfo>, CaptureError> {
        Ok(vec![DisplayInfo {
            id: "fake-display".into(),
            origin: VirtualPoint { x: 0, y: 0 },
            size_px: SizePx { w: 1920, h: 1080 },
            scale: 1.0,
        }])
    }

    fn capture(&self, display_id: &str, max_px: u32) -> Result<CapturedFrame, CaptureError> {
        if display_id != "fake-display" {
            return Err(CaptureError::DisplayNotFound(display_id.into()));
        }
        let (image_w, image_h) = downscale_dims(1920, 1080, max_px);
        Ok(CapturedFrame {
            origin: VirtualPoint { x: 0, y: 0 },
            size_px: SizePx { w: 1920, h: 1080 },
            scale: 1.0,
            image_w,
            image_h,
            png: vec![0x89, b'P', b'N', b'G'], // 4-byte marker, not a real PNG
        })
    }
}

/// Fit width x height into max_px on the long edge, preserving aspect ratio.
pub fn downscale_dims(w: u32, h: u32, max_px: u32) -> (u32, u32) {
    let long = w.max(h);
    if long <= max_px || max_px == 0 {
        return (w.max(1), h.max(1));
    }
    let scale = max_px as f64 / long as f64;
    (((w as f64 * scale) as u32).max(1), ((h as f64 * scale) as u32).max(1))
}

#[cfg(windows)]
mod win32;

#[cfg(windows)]
pub use win32::Win32Capturer;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downscale_keeps_aspect() {
        assert_eq!(downscale_dims(1920, 1080, 1280), (1280, 720));
        assert_eq!(downscale_dims(2560, 1440, 1280), (1280, 720));
        assert_eq!(downscale_dims(1080, 1920, 960), (540, 960));
    }

    #[test]
    fn downscale_noop_when_small() {
        assert_eq!(downscale_dims(800, 600, 1280), (800, 600));
    }

    #[test]
    fn downscale_never_zero() {
        let (w, h) = downscale_dims(10, 1, 1);
        assert!(w >= 1 && h >= 1);
    }

    #[test]
    fn fake_capturer_roundtrip() {
        let c = FakeCapturer;
        let displays = c.displays().unwrap();
        assert_eq!(displays.len(), 1);
        let frame = c.capture(&displays[0].id, 960).unwrap();
        assert_eq!(frame.image_w, 960);
        assert_eq!(frame.image_h, 540);
        assert!(c.capture("nope", 960).is_err());
    }
}
