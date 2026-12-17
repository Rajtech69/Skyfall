//! Single-instance guard: a second copy of Skyfall exits immediately and
//! brings the running window to the front instead of crashing on the tray
//! icon or the Ctrl+Alt+Space hotkey that only one process may own.

use windows::core::w;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, SetLastError, ERROR_ALREADY_EXISTS, ERROR_SUCCESS,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE,
};

/// Returns `true` when this process is the only Skyfall instance. The named
/// mutex stays held (leaked on purpose) for the whole process lifetime.
pub fn claim() -> bool {
    // SAFETY: plain Win32 mutex creation; the handle is either kept forever
    // (first instance) or closed (second instance). `CreateMutexW` reports
    // "already exists" through GetLastError, which is only meaningful after
    // resetting it first (otherwise a stale error can make the first launch
    // think another instance is running and exit).
    let (handle, already_running) = unsafe {
        SetLastError(ERROR_SUCCESS);
        let handle = CreateMutexW(None, false, w!("Skyfall.SingleInstance"));
        (handle, GetLastError() == ERROR_ALREADY_EXISTS)
    };
    match handle {
        Ok(mutex) => {
            if already_running {
                unsafe { let _ = CloseHandle(mutex); }
                focus_running_window();
                false
            } else {
                // HANDLE is Copy with no Drop: not closing it keeps the mutex
                // owned for the rest of the process lifetime.
                let _ = mutex;
                true
            }
        }
        // If the mutex cannot be created, do not block the app from starting.
        Err(_) => true,
    }
}

/// Best-effort: restore and focus the main window of the running instance.
fn focus_running_window() {
    // SAFETY: read-only window lookups plus activate calls on a window we own.
    unsafe {
        let Ok(window) = FindWindowW(None, w!("Skyfall")) else { return };
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_RESTORE);
        }
        let _ = SetForegroundWindow(window);
    }
}
