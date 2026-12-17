//! Click-through overlay window: draws the Skyfall cursor, highlight boxes
//! and the status bubble on top of everything, without ever taking focus.

use tauri::{WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE,
    HWND_TOPMOST, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_SHOWWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT,
};

/// Create the overlay window and make it click-through, topmost and
/// focus-less. Called once from setup.
pub fn create(app: &tauri::App) -> tauri::Result<WebviewWindow> {
    let window = WebviewWindowBuilder::new(app, "overlay", WebviewUrl::App("overlay.html".into()))
        .title("Skyfall Overlay")
        .transparent(true)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .resizable(false)
        .shadow(false)
        .visible(false)
        .build()?;
    // Keep the overlay visible without taking the user's mouse or touchpad
    // input. Tauri's native ignore flag complements the Win32 transparent
    // layered-window styles below.
    window.set_ignore_cursor_events(true)?;
    apply_win32_styles(&window);
    position_over_virtual_screen(&window);
    window.show()?;
    Ok(window)
}

fn hwnd_of(window: &WebviewWindow) -> Option<HWND> {
    window.hwnd().ok().map(|h| HWND(h.0))
}

fn apply_win32_styles(window: &WebviewWindow) {
    let Some(hwnd) = hwnd_of(window) else { return };
    // SAFETY: plain Win32 style manipulation on our own window handle.
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let new = ex
            | WS_EX_LAYERED.0 as isize
            | WS_EX_TRANSPARENT.0 as isize
            | WS_EX_NOACTIVATE.0 as isize
            | WS_EX_TOOLWINDOW.0 as isize;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new);
    }
}

/// Cover the whole virtual desktop (all monitors, including negative origins).
pub fn position_over_virtual_screen(window: &WebviewWindow) {
    let Some(hwnd) = hwnd_of(window) else { return };
    // SAFETY: read-only metrics + moving our own window.
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            w,
            h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
        );
    }
}
