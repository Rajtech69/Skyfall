//! Skyfall Windows shell (Tauri 2): tray, global hotkey, overlay window,
//! Esc-Esc kill switch, and the brain WebSocket client.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod brain_client;
mod overlay;
mod voice;

use brain_client::{BrainChannel, ClientState};
use skyfall_protocol::envelope::{Envelope, MsgType};
use skyfall_protocol::payload::{
    ConfirmDecision, ConfirmResponse, Mode, Payload, SettingsSet, StatusPayload, StatusSetPayload,
    StopPayload, StopReason, Transcript,
};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use voice::{MuteFlag, TtsHandle, VoiceCmd, VoiceHandle};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};

// ---------- commands (called from the UI) ----------

#[tauri::command]
fn send_task(app: AppHandle, text: String) -> Result<(), String> {
    let env = Envelope::new(
        MsgType::Transcript,
        Payload::Transcript(Transcript {
            text,
            is_final: true,
            language: None,
            confidence: None,
            duration_ms: None,
        }),
    );
    app.state::<BrainChannel>().send(env)
}

#[tauri::command]
fn set_mode(app: AppHandle, mode: String) -> Result<(), String> {
    let m = if mode == "guide" { Mode::Guide } else { Mode::Act };
    *app.state::<ClientState>().mode.lock().map_err(|_| "poisoned")? = m;
    let env = Envelope::new(
        MsgType::Status,
        Payload::Status(StatusPayload::Set(StatusSetPayload {
            set: SettingsSet { mode: Some(m), mute_voice: None, provider: None, model: None },
        })),
    );
    app.state::<BrainChannel>().send(env)
}

#[tauri::command]
fn confirm_action(app: AppHandle, confirm_id: String, decision: String) -> Result<(), String> {
    let confirm_id = uuid::Uuid::parse_str(&confirm_id).map_err(|e| e.to_string())?;
    let decision = match decision.as_str() {
        "approve" => ConfirmDecision::Approve,
        "deny" => ConfirmDecision::Deny,
        _ => ConfirmDecision::AbortTask,
    };
    let env = Envelope::new(
        MsgType::ConfirmResponse,
        Payload::ConfirmResponse(ConfirmResponse { confirm_id, decision }),
    );
    app.state::<BrainChannel>().send(env)
}

// ---------- settings (the configuration UI) ----------

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct AppSettings {
    mode: String,
    provider: String,
    model: String,
    mute_voice: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            mode: "act".into(),
            provider: std::env::var("SKYFALL_PROVIDER").unwrap_or_else(|_| "gemini".into()),
            model: std::env::var("SKYFALL_MODEL").unwrap_or_else(|_| "gemini-3.8-flash".into()),
            mute_voice: true,
        }
    }
}

#[derive(Default)]
struct SettingsState(std::sync::Mutex<Option<AppSettings>>);

#[tauri::command]
fn get_settings(app: AppHandle) -> AppSettings {
    app.state::<SettingsState>()
        .0
        .lock()
        .ok()
        .and_then(|s| s.clone())
        .unwrap_or_default()
}

#[tauri::command]
fn apply_settings(app: AppHandle, settings: AppSettings) -> Result<(), String> {
    let mode = if settings.mode == "guide" { Mode::Guide } else { Mode::Act };
    *app.state::<ClientState>().mode.lock().map_err(|_| "poisoned")? = mode;
    app.state::<MuteFlag>().set(settings.mute_voice);
    let env = Envelope::new(
        MsgType::Status,
        Payload::Status(StatusPayload::Set(StatusSetPayload {
            set: SettingsSet {
                mode: Some(mode),
                mute_voice: Some(settings.mute_voice),
                provider: Some(settings.provider.clone()),
                model: Some(settings.model.clone()),
            },
        })),
    );
    app.state::<BrainChannel>().send(env)?;
    *app.state::<SettingsState>().0.lock().map_err(|_| "poisoned")? = Some(settings);
    Ok(())
}

#[tauri::command]
fn emergency_stop(app: AppHandle) {
    // Release the microphone immediately, then stop the brain.
    voice::set_capture(&app, VoiceCmd::Stop);
    let env = Envelope::new(
        MsgType::Stop,
        Payload::Stop(StopPayload {
            reason: StopReason::KillSwitch,
            detail: Some("esc-esc / stop button".into()),
        }),
    );
    let _ = app.state::<BrainChannel>().send(env);
    let _ = app.emit("confirm-clear", ());
    let _ = app.emit("status", "emergency stop");
}

// ---------- Esc-Esc kill switch ----------

/// Poll Esc twice within 600 ms -> emergency stop. Works from any app,
/// including fullscreen ones, because it only reads the async key state.
fn esc_esc_watcher(app: AppHandle) {
    let mut last_press: Option<std::time::Instant> = None;
    let mut was_down = false;
    loop {
        // SAFETY: GetAsyncKeyState is a read-only query.
        let down = unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) } as u16 & 0x8000 != 0;
        if down && !was_down {
            let now = std::time::Instant::now();
            match last_press {
                Some(t) if now.duration_since(t).as_millis() < 600 => {
                    emergency_stop(app.clone());
                    last_press = None;
                }
                _ => last_press = Some(now),
            }
        }
        was_down = down;
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
}

// ---------- app ----------

fn set_mode_from_menu(app: &AppHandle, guide: bool) {
    let m = if guide { Mode::Guide } else { Mode::Act };
    if let Ok(mut mode) = app.state::<ClientState>().mode.lock() {
        *mode = m;
    }
    let env = Envelope::new(
        MsgType::Status,
        Payload::Status(StatusPayload::Set(StatusSetPayload {
            set: SettingsSet { mode: Some(m), mute_voice: None, provider: None, model: None },
        })),
    );
    let _ = app.state::<BrainChannel>().send(env);
    let _ = app.emit("status", format!("mode: {:?}", m));
}

fn main() {
    tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| match event.state() {
                    ShortcutState::Pressed => {
                        // Push-to-talk: stream the mic to the brain.
                        voice::set_capture(app, VoiceCmd::Start);
                        let _ = app.emit("overlay-state", "listening");
                        let _ = app.emit("push-to-talk", shortcut.to_string());
                    }
                    ShortcutState::Released => {
                        voice::set_capture(app, VoiceCmd::Stop);
                        let _ = app.emit("overlay-state", "idle");
                        let _ = app.emit("push-to-talk-release", shortcut.to_string());
                    }
                })
                .build(),
        )
        .manage(ClientState::default())
        .manage(BrainChannel::default())
        .manage(VoiceHandle::default())
        .manage(TtsHandle::default())
        .manage(MuteFlag::default())
        .manage(SettingsState::default())
        .invoke_handler(tauri::generate_handler![
            send_task,
            set_mode,
            confirm_action,
            emergency_stop,
            get_settings,
            apply_settings
        ])
        .setup(|app| {
            let _overlay = overlay::create(app)?;

            // ---- tray ----
            let act = MenuItem::with_id(app, "act", "Act mode", true, None::<&str>)?;
            let guide = MenuItem::with_id(app, "guide", "Guide mode", true, None::<&str>)?;
            let mute = MenuItem::with_id(app, "mute", "Mute spoken replies", true, None::<&str>)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Skyfall", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&act, &guide, &mute, &sep, &quit])?;

            if let Some(icon) = app.default_window_icon().cloned() {
                TrayIconBuilder::with_id("main-tray")
                    .icon(icon)
                    .menu(&menu)
                    .show_menu_on_left_click(true)
                    .on_menu_event(|app, event| match event.id.as_ref() {
                        "quit" => app.exit(0),
                        "act" => set_mode_from_menu(app, false),
                        "guide" => set_mode_from_menu(app, true),
                        "mute" => {
                            let muted = app.state::<MuteFlag>().toggle();
                            let _ = app.emit(
                                "status",
                                if muted { "spoken replies muted" } else { "spoken replies on" },
                            );
                        }
                        _ => {}
                    })
                    .build(app)?;
            }

            // ---- global hotkey: push-to-talk ----
            app.global_shortcut().register("ctrl+alt+space")?;

            // ---- voice threads (capture + TTS) ----
            voice::spawn_capture_thread(app.handle().clone());
            voice::spawn_tts_thread(app.handle());

            // ---- kill switch ----
            let handle = app.handle().clone();
            std::thread::spawn(move || esc_esc_watcher(handle));

            // ---- brain client ----
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move { brain_client::run(handle).await });

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Skyfall");
}
