//! Coordinate conversion between image space, virtual-screen space and
//! per-monitor physical/logical space. See the crate docs for the pipeline.

use serde::{Deserialize, Serialize};
use skyfall_protocol::{ImagePoint, SizePx, VirtualPoint};

/// One monitor as reported by the Windows client in `hello`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayInfo {
    pub id: String,
    /// Virtual-screen px of the monitor's top-left (may be negative).
    pub origin: VirtualPoint,
    /// Physical resolution.
    pub size_px: SizePx,
    /// DPI scale: 1.0, 1.25, 1.5, 2.0 ...
    pub scale: f64,
}

impl DisplayInfo {
    /// Is the virtual point inside this monitor? Right/bottom edges are
    /// exclusive.
    pub fn contains(&self, p: VirtualPoint) -> bool {
        let x = p.x as i64;
        let y = p.y as i64;
        let ox = self.origin.x as i64;
        let oy = self.origin.y as i64;
        x >= ox && y >= oy && x < ox + self.size_px.w as i64 && y < oy + self.size_px.h as i64
    }

    /// Point relative to this monitor's top-left, in physical px.
    pub fn local_of(&self, p: VirtualPoint) -> VirtualPoint {
        VirtualPoint { x: p.x - self.origin.x, y: p.y - self.origin.y }
    }
}

/// Geometry of one captured frame as sent over the wire in `frame`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameMeta {
    /// Virtual-screen px of the captured region's top-left.
    pub origin: VirtualPoint,
    /// Real captured size in physical px (before downscaling).
    pub size_px: SizePx,
    /// Width of the downscaled image the model saw.
    pub image_w: u32,
    /// Height of the downscaled image.
    pub image_h: u32,
    /// DPI scale of the captured region.
    pub scale: f64,
}

impl FrameMeta {
    /// Build from the wire frame payload.
    pub fn from_frame(f: &skyfall_protocol::Frame) -> Option<Self> {
        if f.image.width_px == 0 || f.image.height_px == 0 {
            return None;
        }
        Some(Self {
            origin: f.origin,
            size_px: f.size_px,
            image_w: f.image.width_px,
            image_h: f.image.height_px,
            scale: f.scale,
        })
    }
}

/// Stable monitor key (device name like `\\.\DISPLAY1`).
pub type MonitorId = String;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConversionError {
    #[error("point {0:?} is outside the captured frame image")]
    OutsideImage(ImagePoint),
    #[error("frame image has zero size")]
    EmptyImage,
    #[error("no monitor contains virtual point {0:?}")]
    OutsideDisplays(VirtualPoint),
    #[error("display list is empty")]
    NoDisplays,
}

/// Map an image-space point to virtual-screen physical px.
///
/// `virtual = frame.origin + round(image_px * frame.size_px / image_size)`
pub fn image_to_virtual(p: ImagePoint, frame: &FrameMeta) -> Result<VirtualPoint, ConversionError> {
    if frame.image_w == 0 || frame.image_h == 0 {
        return Err(ConversionError::EmptyImage);
    }
    if p.x >= frame.image_w || p.y >= frame.image_h {
        return Err(ConversionError::OutsideImage(p));
    }
    let sx = frame.size_px.w as f64 / frame.image_w as f64;
    let sy = frame.size_px.h as f64 / frame.image_h as f64;
    Ok(VirtualPoint {
        x: frame.origin.x + (p.x as f64 * sx).round() as i32,
        y: frame.origin.y + (p.y as f64 * sy).round() as i32,
    })
}

/// Inverse of [`image_to_virtual`]: virtual px back to image px (clamped into
/// the image). Used to draw the model's actions back on the overlay.
pub fn virtual_to_image(p: VirtualPoint, frame: &FrameMeta) -> Result<ImagePoint, ConversionError> {
    if frame.image_w == 0 || frame.image_h == 0 {
        return Err(ConversionError::EmptyImage);
    }
    let sx = frame.image_w as f64 / frame.size_px.w as f64;
    let sy = frame.image_h as f64 / frame.size_px.h as f64;
    let x = ((p.x - frame.origin.x) as f64 * sx).round().max(0.0) as u32;
    let y = ((p.y - frame.origin.y) as f64 * sy).round().max(0.0) as u32;
    Ok(ImagePoint { x: x.min(frame.image_w - 1), y: y.min(frame.image_h - 1) })
}

/// Find the monitor containing a virtual-screen point.
pub fn monitor_at<'a>(
    p: VirtualPoint,
    displays: &'a [DisplayInfo],
) -> Result<&'a DisplayInfo, ConversionError> {
    if displays.is_empty() {
        return Err(ConversionError::NoDisplays);
    }
    displays
        .iter()
        .find(|d| d.contains(p))
        .ok_or(ConversionError::OutsideDisplays(p))
}

/// Physical px -> logical (DPI-scaled) px, as reported by non-DPI-aware apps
/// and some UIA bounding rects.
pub fn physical_to_logical(p: VirtualPoint, scale: f64) -> VirtualPoint {
    VirtualPoint {
        x: (p.x as f64 / scale).round() as i32,
        y: (p.y as f64 / scale).round() as i32,
    }
}

/// Logical px -> physical px.
pub fn logical_to_physical(p: VirtualPoint, scale: f64) -> VirtualPoint {
    VirtualPoint { x: (p.x as f64 * scale).round() as i32, y: (p.y as f64 * scale).round() as i32 }
}

/// Full pipeline result for one action point.
#[derive(Debug, Clone, PartialEq)]
pub struct Converted {
    /// Physical virtual-screen point (what SendInput wants).
    pub screen: VirtualPoint,
    /// Monitor that owns the point.
    pub monitor: MonitorId,
    /// Point relative to that monitor, physical px.
    pub local_physical: VirtualPoint,
    /// Point relative to that monitor, logical px (for UIA comparison).
    pub local_logical: VirtualPoint,
}

/// image px -> virtual px -> owning monitor -> local physical/logical.
pub fn convert(
    p: ImagePoint,
    frame: &FrameMeta,
    displays: &[DisplayInfo],
) -> Result<Converted, ConversionError> {
    let screen = image_to_virtual(p, frame)?;
    let display = monitor_at(screen, displays)?;
    let local_physical = display.local_of(screen);
    Ok(Converted {
        screen,
        monitor: display.id.clone(),
        local_physical,
        local_logical: physical_to_logical(local_physical, display.scale),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn displays() -> Vec<DisplayInfo> {
        vec![
            // primary, 100%
            DisplayInfo {
                id: "primary".into(),
                origin: VirtualPoint { x: 0, y: 0 },
                size_px: SizePx { w: 1920, h: 1080 },
                scale: 1.0,
            },
            // right of primary, 150%
            DisplayInfo {
                id: "right".into(),
                origin: VirtualPoint { x: 1920, y: 0 },
                size_px: SizePx { w: 2560, h: 1440 },
                scale: 1.5,
            },
            // left of primary (negative origin), 125%
            DisplayInfo {
                id: "left".into(),
                origin: VirtualPoint { x: -1280, y: 0 },
                size_px: SizePx { w: 1280, h: 1024 },
                scale: 1.25,
            },
        ]
    }

    fn frame_on_right() -> FrameMeta {
        // capture the 150% monitor, downscaled 2560x1440 -> 1280x720
        FrameMeta {
            origin: VirtualPoint { x: 1920, y: 0 },
            size_px: SizePx { w: 2560, h: 1440 },
            image_w: 1280,
            image_h: 720,
            scale: 1.5,
        }
    }

    #[test]
    fn image_to_virtual_scales_and_offsets() {
        let f = frame_on_right();
        assert_eq!(
            image_to_virtual(ImagePoint { x: 0, y: 0 }, &f).unwrap(),
            VirtualPoint { x: 1920, y: 0 }
        );
        // center of the image lands in the center of the monitor
        assert_eq!(
            image_to_virtual(ImagePoint { x: 640, y: 360 }, &f).unwrap(),
            VirtualPoint { x: 3200, y: 720 }
        );
        // last pixel maps to just inside the right/bottom edge
        let last = image_to_virtual(ImagePoint { x: 1279, y: 719 }, &f).unwrap();
        assert!(last.x < 1920 + 2560 && last.y < 1440);
        assert!(last.x >= 1920 + 2560 - 3); // round() keeps it within 2px of the edge
    }

    #[test]
    fn image_to_virtual_rejects_out_of_bounds() {
        let f = frame_on_right();
        assert_eq!(
            image_to_virtual(ImagePoint { x: 1280, y: 0 }, &f),
            Err(ConversionError::OutsideImage(ImagePoint { x: 1280, y: 0 }))
        );
        assert_eq!(
            image_to_virtual(ImagePoint { x: 0, y: 720 }, &f),
            Err(ConversionError::OutsideImage(ImagePoint { x: 0, y: 720 }))
        );
    }

    #[test]
    fn image_to_virtual_rejects_empty_image() {
        let f = FrameMeta { image_w: 0, ..frame_on_right() };
        assert_eq!(image_to_virtual(ImagePoint { x: 0, y: 0 }, &f), Err(ConversionError::EmptyImage));
    }

    #[test]
    fn monitor_hit_testing_includes_negative_origin() {
        let d = displays();
        assert_eq!(monitor_at(VirtualPoint { x: 0, y: 0 }, &d).unwrap().id, "primary");
        assert_eq!(monitor_at(VirtualPoint { x: 1919, y: 1079 }, &d).unwrap().id, "primary");
        // boundary belongs to the next monitor: primary is [0,1920)
        assert_eq!(monitor_at(VirtualPoint { x: 1920, y: 0 }, &d).unwrap().id, "right");
        assert_eq!(monitor_at(VirtualPoint { x: -1, y: 0 }, &d).unwrap().id, "left");
        assert_eq!(monitor_at(VirtualPoint { x: -1280, y: 1023 }, &d).unwrap().id, "left");
    }

    #[test]
    fn monitor_hit_testing_rejects_outside() {
        let d = displays();
        assert_eq!(
            monitor_at(VirtualPoint { x: 5000, y: 0 }, &d),
            Err(ConversionError::OutsideDisplays(VirtualPoint { x: 5000, y: 0 }))
        );
        assert_eq!(
            monitor_at(VirtualPoint { x: 0, y: -1 }, &d),
            Err(ConversionError::OutsideDisplays(VirtualPoint { x: 0, y: -1 }))
        );
    }

    #[test]
    fn monitor_hit_testing_empty_list() {
        assert_eq!(monitor_at(VirtualPoint { x: 0, y: 0 }, &[]), Err(ConversionError::NoDisplays));
    }

    #[test]
    fn physical_logical_roundtrip_at_150_percent() {
        let p = VirtualPoint { x: 300, y: 450 };
        let logical = physical_to_logical(p, 1.5);
        assert_eq!(logical, VirtualPoint { x: 200, y: 300 });
        assert_eq!(logical_to_physical(logical, 1.5), p);
    }

    #[test]
    fn physical_logical_roundtrip_at_100_percent() {
        let p = VirtualPoint { x: 123, y: 456 };
        assert_eq!(physical_to_logical(p, 1.0), p);
    }

    #[test]
    fn full_pipeline_second_monitor_at_150() {
        let d = displays();
        let f = frame_on_right();
        // click image (640, 360) -> virtual (3200, 720) -> right monitor
        let c = convert(ImagePoint { x: 640, y: 360 }, &f, &d).unwrap();
        assert_eq!(c.screen, VirtualPoint { x: 3200, y: 720 });
        assert_eq!(c.monitor, "right");
        assert_eq!(c.local_physical, VirtualPoint { x: 1280, y: 720 });
        assert_eq!(c.local_logical, VirtualPoint { x: 853, y: 480 }); // 1280/1.5, 720/1.5
    }

    #[test]
    fn full_pipeline_negative_origin_monitor() {
        let d = displays();
        // capture the left monitor (125%), 1280x1024 -> image 640x512
        let f = FrameMeta {
            origin: VirtualPoint { x: -1280, y: 0 },
            size_px: SizePx { w: 1280, h: 1024 },
            image_w: 640,
            image_h: 512,
            scale: 1.25,
        };
        let c = convert(ImagePoint { x: 320, y: 256 }, &f, &d).unwrap();
        assert_eq!(c.screen, VirtualPoint { x: -640, y: 512 });
        assert_eq!(c.monitor, "left");
        assert_eq!(c.local_physical, VirtualPoint { x: 640, y: 512 });
        assert_eq!(c.local_logical, VirtualPoint { x: 512, y: 410 }); // 640/1.25=512, 512/1.25=409.6->410
    }

    #[test]
    fn virtual_to_image_roundtrips() {
        let f = frame_on_right();
        for (ix, iy) in [(0u32, 0u32), (640, 360), (1279, 719)] {
            let v = image_to_virtual(ImagePoint { x: ix, y: iy }, &f).unwrap();
            let back = virtual_to_image(v, &f).unwrap();
            assert!((back.x as i64 - ix as i64).abs() <= 1, "{back:?} vs {ix}");
            assert!((back.y as i64 - iy as i64).abs() <= 1, "{back:?} vs {iy}");
        }
    }

    #[test]
    fn frame_meta_from_wire_frame() {
        use skyfall_protocol::{Frame, FrameImage, ImageFormat};
        let frame = Frame {
            frame_id: uuid::Uuid::nil(),
            origin: VirtualPoint { x: 10, y: 20 },
            size_px: SizePx { w: 200, h: 100 },
            scale: 2.0,
            image: FrameImage { format: ImageFormat::Png, width_px: 100, height_px: 50, data_b64: "AAAA".into() },
            cursor: None,
            uia: None,
        };
        let meta = FrameMeta::from_frame(&frame).unwrap();
        assert_eq!(meta.origin, VirtualPoint { x: 10, y: 20 });
        assert_eq!(meta.image_w, 100);
    }
}
