//! Real screen capture (Windows only).
//!
//! Display enumeration is implemented for real (read-only Win32 calls) and
//! pixel capture uses DXGI Desktop Duplication: acquire a frame, copy it to a
//! CPU-readable staging texture, map it, convert BGRA -> RGBA, downscale and
//! PNG-encode. Windows.Graphics.Capture is the planned primary path (needs a
//! message loop + frame pool); Desktop Duplication covers all Win10/11 GPUs
//! meanwhile.
//!
//! Everything is created per capture call. Capture happens between agent
//! actions (seconds apart), so the ~100 ms device setup is acceptable in v1
//! and keeps the code free of long-lived GPU state.

use skyfall_core::coords::DisplayInfo;
use skyfall_protocol::{SizePx, VirtualPoint};
use windows::core::{Interface, BOOL};
use windows::Win32::Foundation::{LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
    D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{
    IDXGIAdapter, IDXGIOutput, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
    DXGI_ERROR_WAIT_TIMEOUT,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

use crate::{downscale_dims, CaptureError, CapturedFrame, ScreenCapturer};

pub struct Win32Capturer;

struct MonitorCollector {
    monitors: Vec<DisplayInfo>,
}

unsafe extern "system" fn enum_proc(hmon: HMONITOR, _hdc: HDC, _rect: *mut RECT, lparam: LPARAM) -> BOOL {
    // SAFETY: lparam is a pointer to MonitorCollector owned by the caller for
    // the duration of EnumDisplayMonitors.
    let collector = unsafe { &mut *(lparam.0 as *mut MonitorCollector) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: info is a valid MONITORINFOEXW with cbSize set.
    if unsafe { GetMonitorInfoW(hmon, &mut info.monitorInfo) }.as_bool() {
        let rc = info.monitorInfo.rcMonitor;
        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;
        // SAFETY: hmon is valid; out pointers are valid stack locals.
        let _ = unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
        collector.monitors.push(DisplayInfo {
            id: String::from_utf16_lossy(
                &info.szDevice.iter().take_while(|c| **c != 0).copied().collect::<Vec<u16>>(),
            ),
            origin: VirtualPoint { x: rc.left, y: rc.top },
            size_px: SizePx { w: (rc.right - rc.left) as u32, h: (rc.bottom - rc.top) as u32 },
            scale: dpi_x as f64 / 96.0,
        });
    }
    TRUE
}

fn enumerate_displays() -> Result<Vec<DisplayInfo>, CaptureError> {
    let mut collector = MonitorCollector { monitors: Vec::new() };
    // SAFETY: the collector outlives the enumeration; enum_proc only writes
    // into it.
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(enum_proc),
            LPARAM(&mut collector as *mut MonitorCollector as isize),
        )
    };
    if collector.monitors.is_empty() {
        return Err(CaptureError::Failed("no monitors enumerated".into()));
    }
    collector.monitors.sort_by_key(|m| (m.origin.x, m.origin.y));
    Ok(collector.monitors)
}

struct D3d {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
}

fn create_d3d() -> Result<D3d, CaptureError> {
    let mut device: Option<ID3D11Device> = None;
    let mut context: Option<ID3D11DeviceContext> = None;
    let mut level = D3D_FEATURE_LEVEL::default();
    let levels = [D3D_FEATURE_LEVEL::default()];
    // SAFETY: standard D3D11 device creation; all out params are valid locals.
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            Default::default(),
            Default::default(),
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            Some(&mut level),
            Some(&mut context),
        )
        .map_err(|e| CaptureError::Failed(format!("D3D11CreateDevice: {e}")))?;
    }
    Ok(D3d {
        device: device.ok_or_else(|| CaptureError::Failed("no D3D11 device".into()))?,
        context: context.ok_or_else(|| CaptureError::Failed("no D3D11 context".into()))?,
    })
}

/// Find the DXGI output whose device name matches `display_id`.
fn find_output(d3d: &D3d, display_id: &str) -> Result<IDXGIOutput, CaptureError> {
    let dxgi_device: windows::Win32::Graphics::Dxgi::IDXGIDevice = d3d
        .device
        .cast()
        .map_err(|e| CaptureError::Failed(format!("IDXGIDevice: {e}")))?;
    let adapter: IDXGIAdapter = unsafe { dxgi_device.GetAdapter() }
        .map_err(|e| CaptureError::Failed(format!("GetAdapter: {e}")))?;
    let mut i = 0u32;
    loop {
        match unsafe { adapter.EnumOutputs(i) } {
            Ok(output) => {
                let desc = unsafe { output.GetDesc() }
                    .map_err(|e| CaptureError::Failed(format!("GetDesc: {e}")))?;
                let name = String::from_utf16_lossy(
                    &desc.DeviceName.iter().take_while(|c| **c != 0).copied().collect::<Vec<u16>>(),
                );
                if name.eq_ignore_ascii_case(display_id) {
                    return Ok(output);
                }
                i += 1;
            }
            Err(_) => break, // DXGI_ERROR_NOT_FOUND: no more outputs
        }
    }
    Err(CaptureError::DisplayNotFound(display_id.to_string()))
}

fn duplicate_output(
    d3d: &D3d,
    output: &IDXGIOutput,
) -> Result<IDXGIOutputDuplication, CaptureError> {
    let output1: IDXGIOutput1 = output
        .cast()
        .map_err(|e| CaptureError::Failed(format!("IDXGIOutput1: {e}")))?;
    unsafe { output1.DuplicateOutput(&d3d.device) }
        .map_err(|e| CaptureError::Failed(format!("DuplicateOutput: {e}")))
}

/// One duplication round trip: grab the next frame as RGBA rows.
fn grab_frame(d3d: &D3d, dupl: &IDXGIOutputDuplication) -> Result<(Vec<u8>, u32, u32), CaptureError> {
    let mut resource: Option<IDXGIResource> = None;
    let mut info = Default::default();
    // SAFETY: standard acquire/map/copy sequence; every resource is released.
    unsafe {
        match dupl.AcquireNextFrame(1000, &mut info, &mut resource) {
            Ok(()) => {}
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                return Err(CaptureError::Failed("no frame arrived (timeout)".into()))
            }
            Err(e) => return Err(CaptureError::Failed(format!("AcquireNextFrame: {e}"))),
        }
        let result = (|| -> Result<(Vec<u8>, u32, u32), CaptureError> {
            let resource = resource.as_ref().ok_or_else(|| CaptureError::Failed("no frame resource".into()))?;
            let texture: ID3D11Texture2D = resource
                .cast()
                .map_err(|e| CaptureError::Failed(format!("ID3D11Texture2D: {e}")))?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut desc);
            if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
                return Err(CaptureError::Failed(format!(
                    "unsupported desktop format {:?}",
                    desc.Format
                )));
            }
            let staging_desc = D3D11_TEXTURE2D_DESC {
                Usage: D3D11_USAGE_STAGING,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                BindFlags: 0,
                MiscFlags: 0,
                ..desc
            };
            let mut staging: Option<ID3D11Texture2D> = None;
            d3d.device
                .CreateTexture2D(&staging_desc, None, Some(&mut staging))
                .map_err(|e| CaptureError::Failed(format!("CreateTexture2D: {e}")))?;
            let staging = staging.ok_or_else(|| CaptureError::Failed("no staging texture".into()))?;
            d3d.context.CopyResource(&staging, &texture);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            d3d.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(|e| CaptureError::Failed(format!("Map: {e}")))?;
            let mut rgba = vec![0u8; (desc.Width * desc.Height * 4) as usize];
            let src = mapped.pData as *const u8;
            let row_pitch = mapped.RowPitch as usize;
            for y in 0..desc.Height {
                for x in 0..desc.Width {
                    let off = y as usize * row_pitch + x as usize * 4;
                    let px = src.add(off);
                    let o = ((y * desc.Width + x) * 4) as usize;
                    // BGRA -> RGBA
                    rgba[o] = *px.add(2);
                    rgba[o + 1] = *px.add(1);
                    rgba[o + 2] = *px;
                    rgba[o + 3] = 255;
                }
            }
            d3d.context.Unmap(&staging, 0);
            Ok((rgba, desc.Width, desc.Height))
        })();
        dupl.ReleaseFrame()
            .map_err(|e| CaptureError::Failed(format!("ReleaseFrame: {e}")))?;
        result
    }
}

impl ScreenCapturer for Win32Capturer {
    fn displays(&self) -> Result<Vec<DisplayInfo>, CaptureError> {
        enumerate_displays()
    }

    fn capture(&self, display_id: &str, max_px: u32) -> Result<CapturedFrame, CaptureError> {
        let displays = enumerate_displays()?;
        let display = displays
            .iter()
            .find(|d| d.id.eq_ignore_ascii_case(display_id))
            .ok_or_else(|| CaptureError::DisplayNotFound(display_id.to_string()))?
            .clone();

        let d3d = create_d3d()?;
        let output = find_output(&d3d, &display.id)?;
        let dupl = duplicate_output(&d3d, &output)?;
        let (rgba, width, height) = grab_frame(&d3d, &dupl)?;
        drop(dupl);

        let img = image::RgbaImage::from_raw(width, height, rgba)
            .ok_or_else(|| CaptureError::Failed("RGBA buffer size mismatch".into()))?;
        let (image_w, image_h) = downscale_dims(width, height, max_px);
        let scaled = image::imageops::resize(
            &img,
            image_w,
            image_h,
            image::imageops::FilterType::Triangle,
        );

        let mut png = Vec::new();
        let encoder = image::codecs::png::PngEncoder::new(&mut png);
        image::ImageEncoder::write_image(
            encoder,
            scaled.as_raw(),
            image_w,
            image_h,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| CaptureError::Failed(format!("PNG encode: {e}")))?;

        Ok(CapturedFrame {
            origin: display.origin,
            size_px: SizePx { w: width, h: height },
            scale: display.scale,
            image_w,
            image_h,
            png,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enumerates_the_real_desktop() {
        // Read-only Win32 call: safe to run anywhere, no input is injected.
        let displays = Win32Capturer.displays().expect("should enumerate monitors");
        assert!(!displays.is_empty());
        for d in &displays {
            assert!(d.size_px.w > 0 && d.size_px.h > 0);
            assert!(d.scale >= 0.5 && d.scale <= 4.0, "unexpected DPI scale {} on {}", d.scale, d.id);
            assert!(!d.id.is_empty());
        }
        println!("displays: {displays:#?}");
    }

    #[test]
    fn captures_the_primary_monitor() {
        // Safe: reads pixels, injects no input.
        let displays = Win32Capturer.displays().unwrap();
        let frame = Win32Capturer.capture(&displays[0].id, 1280).expect("capture should work");
        assert!(frame.image_w <= 1280 && frame.image_h <= 1280);
        assert!(frame.image_w > 0 && frame.image_h > 0);
        assert!(frame.png.starts_with(&[0x89, b'P', b'N', b'G']));
        println!("captured {}x{} -> image {}x{} ({} png bytes)",
            frame.size_px.w, frame.size_px.h, frame.image_w, frame.image_h, frame.png.len());
    }

    #[test]
    fn unknown_display_is_an_error() {
        assert!(matches!(
            Win32Capturer.capture(r"\\.\NOPE", 640),
            Err(CaptureError::DisplayNotFound(_))
        ));
    }
}
