//! Skyfall Windows shell (Tauri 2): tray, global hotkey, overlay window,
//! Esc-Esc kill switch, and the brain WebSocket client.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod brain_client;
mod overlay;
mod single_instance;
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
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::os::windows::process::CommandExt;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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
    let _ = app.state::<BrainChannel>().send(env);
    let _ = app.emit("status", format!("mode: {:?}", m).to_lowercase());
    Ok(())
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

fn default_whisper_exe() -> String {
    std::env::var("SKYFALL_WHISPER_EXE").unwrap_or_default()
}

fn default_whisper_model() -> String {
    std::env::var("SKYFALL_WHISPER_MODEL").unwrap_or_default()
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct AppSettings {
    mode: String,
    provider: String,
    model: String,
    mute_voice: bool,
    /// Voice input: optional whisper.cpp executable override (the built-in
    /// Whisper model is used when this path or the model path is blank/missing).
    #[serde(default = "default_whisper_exe")]
    whisper_exe: String,
    /// Voice input: optional ggml model override for the external whisper.cpp CLI.
    #[serde(default = "default_whisper_model")]
    whisper_model: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            mode: "act".into(),
            provider: std::env::var("SKYFALL_PROVIDER").unwrap_or_else(|_| "gemini".into()),
            model: std::env::var("SKYFALL_MODEL").unwrap_or_else(|_| "gemini-2.5-flash".into()),
            mute_voice: false,
            whisper_exe: default_whisper_exe(),
            whisper_model: default_whisper_model(),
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

fn saved_settings_path(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    app.path()
        .app_config_dir()
        .map(|directory| directory.join("settings.json"))
        .map_err(|error| format!("could not locate Skyfall settings folder: {error}"))
}

fn load_saved_settings(app: &AppHandle) -> Option<AppSettings> {
    let path = saved_settings_path(app).ok()?;
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn persist_settings(app: &AppHandle, settings: &AppSettings) -> Result<(), String> {
    let path = saved_settings_path(app)?;
    let directory = path.parent().ok_or("invalid Skyfall settings path")?;
    std::fs::create_dir_all(directory).map_err(|error| format!("could not create settings folder: {error}"))?;
    let json = serde_json::to_vec_pretty(settings).map_err(|error| format!("could not encode settings: {error}"))?;
    std::fs::write(path, json).map_err(|error| format!("could not save settings: {error}"))
}

fn key_manager_python() -> Result<PathBuf, String> {
    let raw = std::env::var("SKYFALL_BRAIN_CMD").unwrap_or_else(|_| "skyfall-brain".into());
    let trimmed = raw.trim();
    let program = if let Some(quoted) = trimmed.strip_prefix('"') {
        quoted.split_once('"').map(|(path, _)| path).unwrap_or(quoted)
    } else {
        trimmed.split_whitespace().next().unwrap_or("skyfall-brain")
    };
    let resolved = if Path::new(program).is_file() {
        PathBuf::from(program)
    } else {
        let output = Command::new("where.exe")
            .arg(program)
            .output()
            .map_err(|_| "Could not find the Skyfall brain command.".to_string())?;
        if !output.status.success() {
            return Err("Could not find the Skyfall brain command. Set SKYFALL_BRAIN_CMD and restart Skyfall.".into());
        }
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .map(PathBuf::from)
            .ok_or("Could not resolve the Skyfall brain command")?
    };
    if resolved.file_name().is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("python.exe")) {
        return Ok(resolved);
    }
    let adjacent_python = resolved.parent().ok_or("Invalid brain command path")?.join("python.exe");
    if adjacent_python.is_file() {
        return Ok(adjacent_python);
    }
    Err("Could not find Python beside the Skyfall brain. Re-run install.ps1 to update its environment.".into())
}

fn bundled_brain() -> Option<PathBuf> {
    let path = std::env::current_exe().ok()?.parent()?.join("skyfall-brain.exe");
    path.is_file().then_some(path)
}

#[tauri::command]
fn apply_settings(app: AppHandle, settings: AppSettings) -> Result<(), String> {
    let mode = if settings.mode == "guide" { Mode::Guide } else { Mode::Act };
    *app.state::<ClientState>().mode.lock().map_err(|_| "poisoned")? = mode;
    app.state::<MuteFlag>().set(settings.mute_voice);
    persist_settings(&app, &settings)?;
    *app.state::<SettingsState>().0.lock().map_err(|_| "poisoned")? = Some(settings.clone());
    let env = Envelope::new(
        MsgType::Status,
        Payload::Status(StatusPayload::Set(StatusSetPayload {
            set: SettingsSet {
                mode: Some(mode),
                mute_voice: Some(settings.mute_voice),
                provider: Some(settings.provider.clone()),
                model: Some(settings.model.trim().to_string()),
            },
        })),
    );
    // The brain is re-configured on reconnect too, so a temporarily
    // disconnected brain must not make saving settings look like a failure.
    if let Err(error) = app.state::<BrainChannel>().send(env) {
        if !error.contains("not connected") && !error.contains("closed") {
            return Err(error);
        }
    }
    Ok(())
}

/// Save a provider key through the brain's Python keyring helper. The key is
/// sent on stdin so it never appears in a process command line or a file.
#[tauri::command(async)]
fn store_api_key(provider: String, key: String) -> Result<(), String> {
    const PROVIDERS: &[&str] = &["gemini", "openai", "anthropic", "openrouter", "groq", "ollama", "lmstudio"];
    let provider = provider.trim().to_ascii_lowercase();
    let key = key.trim();
    if !PROVIDERS.contains(&provider.as_str()) {
        return Err("Choose a supported provider first.".into());
    }
    if key.is_empty() {
        return Err("Paste an API key before saving it.".into());
    }

    let (program, args): (PathBuf, Vec<String>) = if let Some(brain) = bundled_brain() {
        (brain, vec!["--set-key".into(), provider.clone()])
    } else {
        let python = key_manager_python()?;
        (python, vec!["-m".into(), "skyfall.keys".into(), "set-stdin".into(), provider.clone()])
    };
    let mut child = Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "Skyfall's key manager is missing. Update the brain package and restart Skyfall.".to_string())?;
    let mut stdin = child.stdin.take().ok_or("could not open key manager input")?;
    stdin.write_all(key.as_bytes()).map_err(|_| "could not send the key to Windows Credential Manager".to_string())?;
    drop(stdin);

    let output = child.wait_with_output().map_err(|_| "could not finish saving the API key".to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err("Windows Credential Manager could not save this key. Check that the brain package is up to date.".into())
    }
}

/// Run the model catalog helper: the bundled brain when installed, otherwise
/// the brain's Python environment from the source checkout.
fn model_catalog_output(args: &[&str]) -> Result<Vec<u8>, String> {
    let (program, prefix): (PathBuf, Vec<String>) = if let Some(brain) = bundled_brain() {
        (brain, Vec::new())
    } else {
        let python = key_manager_python()?;
        (python, vec!["-m".into(), "skyfall.model_catalog".into()])
    };
    let output = Command::new(program)
        .args(&prefix)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|_| "Could not start Skyfall's model catalog.".to_string())?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if message.is_empty() { "Could not load the provider's models.".into() } else { message });
    }
    Ok(output.stdout)
}

#[tauri::command(async)]
fn list_provider_models(provider: String) -> Result<Vec<String>, String> {
    let provider = provider.trim().to_ascii_lowercase();
    const PROVIDERS: &[&str] = &["gemini", "openai", "anthropic", "openrouter", "groq", "ollama", "lmstudio"];
    if !PROVIDERS.contains(&provider.as_str()) {
        return Err("Choose a supported provider first.".into());
    }
    let stdout = model_catalog_output(&["--list-models", provider.as_str()])?;
    serde_json::from_slice(&stdout).map_err(|_| "The provider returned an invalid model list.".into())
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct ProviderModelOption {
    id: String,
    name: Option<String>,
    vision: Option<bool>,
    context_length: Option<u32>,
    max_output_tokens: Option<u32>,
}

#[tauri::command(async)]
fn list_provider_model_options(provider: String) -> Result<Vec<ProviderModelOption>, String> {
    let provider = provider.trim().to_ascii_lowercase();
    const PROVIDERS: &[&str] = &["gemini", "openai", "anthropic", "openrouter", "groq", "ollama", "lmstudio"];
    if !PROVIDERS.contains(&provider.as_str()) {
        return Err("Choose a supported provider first.".into());
    }
    let stdout = model_catalog_output(&["--list-model-options", provider.as_str()])?;
    serde_json::from_slice(&stdout).map_err(|_| "The provider returned an invalid model catalog.".into())
}

#[tauri::command]
fn toggle_listen(app: AppHandle) {
    voice::set_capture(&app, VoiceCmd::Toggle);
    let _ = app.emit("listen-toggle", "button");
}

#[tauri::command]
fn emergency_stop(app: AppHandle) {
    // Release the microphone immediately (discard any partial utterance), then
    // stop the brain.
    voice::set_capture(&app, VoiceCmd::Cancel);
    let env = Envelope::new(
        MsgType::Stop,
        Payload::Stop(StopPayload {
            reason: StopReason::KillSwitch,
            detail: Some("esc-esc / stop button".into()),
            say: None,
        }),
    );
    let _ = app.state::<BrainChannel>().send(env);
    let _ = app.emit("confirm-clear", ());
    let _ = app.emit("overlay-clear", ());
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
    if let Ok(mut guard) = app.state::<SettingsState>().0.lock() {
        if let Some(settings) = guard.as_mut() {
            settings.mode = if guide { "guide".into() } else { "act".into() };
            let _ = persist_settings(app, settings);
        }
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
    // Keep a single Skyfall running: a second launch focuses the existing
    // window and exits instead of failing on the tray/hotkey it cannot claim
    // twice.
    if !single_instance::claim() {
        return;
    }
    tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler({
                    let last_toggle = std::sync::Mutex::new(None::<std::time::Instant>);
                    move |app, shortcut, event| {
                        // Tap once to start listening; tap again to stop and
                        // transcribe. Capture also stops by itself when you
                        // pause. Released events are ignored.
                        if event.state() != ShortcutState::Pressed {
                            return;
                        }
                        let now = std::time::Instant::now();
                        if let Ok(mut last) = last_toggle.lock() {
                            // Ignore key auto-repeat while the hotkey is held.
                            if last.is_some_and(|t| now.duration_since(t) < std::time::Duration::from_millis(280)) {
                                return;
                            }
                            *last = Some(now);
                        }
                        voice::set_capture(app, VoiceCmd::Toggle);
                        let _ = app.emit("listen-toggle", shortcut.to_string());
                    }
                })
                .build(),
        )
        .manage(ClientState::default())
        .manage(BrainChannel::default())
        .manage(brain_client::BrainProcess::default())
        .manage(VoiceHandle::default())
        .manage(TtsHandle::default())
        .manage(MuteFlag::default())
        .manage(SettingsState::default())
        .invoke_handler(tauri::generate_handler![
            send_task,
            set_mode,
            confirm_action,
            toggle_listen,
            emergency_stop,
            get_settings,
            apply_settings,
            store_api_key,
            list_provider_models,
            list_provider_model_options
        ])
        .setup(|app| {
            let settings = load_saved_settings(app.handle()).unwrap_or_default();
            *app.state::<SettingsState>().0.lock().map_err(|_| "poisoned")? = Some(settings.clone());
            *app.state::<ClientState>().mode.lock().map_err(|_| "poisoned")? =
                if settings.mode == "guide" { Mode::Guide } else { Mode::Act };
            app.state::<MuteFlag>().set(settings.mute_voice);

            let _overlay = overlay::create(app)
                .map_err(|error| std::io::Error::other(format!("could not create the click-through overlay: {error}")))?;
            // The companion cursor follows the real pointer while idle and
            // glides to targets when the agent acts.
            overlay::spawn_cursor_tracker(app.handle().clone());

            // ---- tray ----
            let listen = MenuItem::with_id(app, "listen", "Listen now (tap F8)", true, None::<&str>)
                .map_err(|error| std::io::Error::other(format!("could not create the tray menu: {error}")))?;
            let act = MenuItem::with_id(app, "act", "Act mode", true, None::<&str>)
                .map_err(|error| std::io::Error::other(format!("could not create the tray menu: {error}")))?;
            let guide = MenuItem::with_id(app, "guide", "Guide mode", true, None::<&str>)
                .map_err(|error| std::io::Error::other(format!("could not create the tray menu: {error}")))?;
            let mute = MenuItem::with_id(app, "mute", "Mute spoken replies", true, None::<&str>)
                .map_err(|error| std::io::Error::other(format!("could not create the tray menu: {error}")))?;
            let sep = PredefinedMenuItem::separator(app)
                .map_err(|error| std::io::Error::other(format!("could not create the tray menu: {error}")))?;
            let quit = MenuItem::with_id(app, "quit", "Quit Skyfall", true, None::<&str>)
                .map_err(|error| std::io::Error::other(format!("could not create the tray menu: {error}")))?;
            let menu = Menu::with_items(app, &[&listen, &act, &guide, &mute, &sep, &quit])
                .map_err(|error| std::io::Error::other(format!("could not assemble the tray menu: {error}")))?;

            if let Some(icon) = app.default_window_icon().cloned() {
                TrayIconBuilder::with_id("main-tray")
                    .icon(icon)
                    .menu(&menu)
                    .show_menu_on_left_click(true)
                    .on_menu_event(|app, event| match event.id.as_ref() {
                        "quit" => {
                            brain_client::kill_brain_now(app);
                            app.exit(0);
                        }
                        "listen" => {
                            voice::set_capture(app, VoiceCmd::Toggle);
                            let _ = app.emit("listen-toggle", "tray");
                        }
                        "act" => set_mode_from_menu(app, false),
                        "guide" => set_mode_from_menu(app, true),
                        "mute" => {
                            let muted = app.state::<MuteFlag>().toggle();
                            if let Ok(mut guard) = app.state::<SettingsState>().0.lock() {
                                if let Some(settings) = guard.as_mut() {
                                    settings.mute_voice = muted;
                                    let _ = persist_settings(app, settings);
                                }
                            }
                            let _ = app.emit(
                                "status",
                                if muted { "spoken replies muted" } else { "spoken replies on" },
                            );
                        }
                        _ => {}
                    })
                    .build(app)
                    .map_err(|error| std::io::Error::other(format!("could not create the Skyfall tray icon: {error}")))?;
            }

            // ---- global hotkeys: one tap to listen ----
            // F8 is the single-key shortcut; Ctrl+Alt+Space also works. A
            // conflict (another app owns one) must not take the whole agent
            // down: the other shortcut and the Listen button still work.
            let mut registered = 0;
            let mut last_error = String::new();
            for hotkey in ["F8", "ctrl+alt+space"] {
                match app.global_shortcut().register(hotkey) {
                    Ok(()) => registered += 1,
                    Err(error) => {
                        eprintln!("could not register {hotkey}: {error}");
                        last_error = format!("{hotkey}: {error}");
                    }
                }
            }
            if registered == 0 {
                let _ = app.emit("status", format!("listen hotkey unavailable: {last_error}"));
            }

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
        .build(tauri::generate_context!())
        .expect("error while building Skyfall")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                // Do not leave the Python brain sidecar running after exit.
                brain_client::kill_brain_now(app);
            }
        });
}
