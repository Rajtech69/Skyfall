//! Skyfall core: coordinate conversion across the four spaces involved in
//! driving a mixed-DPI Windows desktop from screenshots.
//!
//! The spaces:
//!
//! 1. **Image space** -- pixels of the downscaled screenshot the model saw
//!    (`ImagePoint`, 0-based, top-left of the image).
//! 2. **Virtual-screen space** -- physical pixels in the Windows virtual
//!    desktop (`VirtualPoint`, origin may be negative when a monitor sits
//!    left/above the primary one).
//! 3. **Monitor-local space** -- physical pixels relative to one monitor.
//! 4. **Logical (DPI-scaled) space** -- what classic non-DPI-aware apps and
//!    UIA bounding rects sometimes report: physical / scale.
//!
//! The conversion pipeline used by the client for every action:
//!
//! ```text
//! image px --(frame.origin, frame.size_px / image size)--> virtual px
//! virtual px --(monitor hit test)--> monitor + local px
//! local px  --(/ scale)--> logical px   (only when a source reports logical)
//! ```
//!
//! This crate is pure math: no Win32 calls, fully testable on any platform.

pub mod coords;
pub mod safety;

pub use coords::{
    convert, image_to_virtual, monitor_at, physical_to_logical, virtual_to_image,
    ConversionError, DisplayInfo, FrameMeta, MonitorId,
};
pub use safety::{client_may_execute, ClientVerdict};
