//! Brain client: spawns the Python brain, connects over loopback WebSocket,
//! speaks protocol v1, executes actions, and captures frames.
//!
//! Everything the brain decides passes through TWO client-side checks before
//! touching the input stack:
//!   1. `skyfall_core::safety` (hard never-rules, guide mode),
//!   2. the stale-frame guard (only the latest frame can be acted on).

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::os::windows::process::CommandExt;

use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use skyfall_capture::{ScreenCapturer, Win32Capturer};
use skyfall_core::coords::{DisplayInfo, FrameMeta};
use skyfall_core::safety::{client_may_execute, ClientVerdict, RefusalReason};
use skyfall_input::{parse_chord, InputInjector, Win32Injector};
use skyfall_protocol::action::{ClickButton, ImagePoint, VirtualPoint};
use skyfall_protocol::envelope::{Envelope, MsgType};
use skyfall_protocol::payload::*;
use skyfall_protocol::uia::UiaNode;
use skyfall_uia::{UiaReader, Win32UiaReader};

use crate::voice;

/// Map a brain status to one of the cursor animation states.
fn cursor_state_for_status(state: StatusState) -> &'static str {
    match state {
        StatusState::Idle => "idle",
        StatusState::Listening => "listening",
        StatusState::Transcribing | StatusState::Thinking => "thinking",
        StatusState::Acting => "working",
        StatusState::WaitingConfirm => "paused",
        StatusState::Done => "done",
        StatusState::Stopped => "idle",
        StatusState::Error => "error",
    }
}

/// Map a stop reason to a cursor animation state.
fn cursor_state_for_stop(reason: StopReason) -> &'static str {
    match reason {
        StopReason::TaskDone => "done",
        StopReason::UserStop | StopReason::KillSwitch | StopReason::SessionEnd => "idle",
        _ => "error",
    }
}
use tauri::{AppHandle, Emitter, Manager};
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Outbound message queue shared with the Tauri commands.
pub struct BrainChannel {
    pub tx: Mutex<Option<tokio::sync::mpsc::UnboundedSender<Envelope>>>,
}

impl Default for BrainChannel {
    fn default() -> Self {
        Self { tx: Mutex::new(None) }
    }
}

impl BrainChannel {
    pub fn send(&self, msg: Envelope) -> Result<(), String> {
        let guard = self.tx.lock().map_err(|_| "brain channel poisoned")?;
        let tx = guard.as_ref().ok_or("brain is not connected yet")?;
        tx.send(msg).map_err(|_| "brain connection closed".to_string())
    }
}

pub struct ClientState {
    pub mode: Mutex<Mode>,
    pub latest_frame_id: Mutex<Option<Uuid>>,
    /// Geometry of the latest frame, for image-space -> screen conversion.
    pub latest_frame_meta: Mutex<Option<FrameMeta>>,
    /// Consecutive retryable provider errors retried with a fresh frame.
    pub provider_retries: AtomicU32,
    /// True while a task is being stopped because of a provider error: the
    /// brain's generic `Stopped · error` status reply must not overwrite the
    /// detailed error already shown to the user.
    pub suppress_stopped_status: AtomicBool,
    /// Fingerprint of the last captured frame, for `screen_changed` detection.
    pub last_frame_hash: Mutex<Option<u64>>,
}

impl Default for ClientState {
    fn default() -> Self {
        Self {
            mode: Mutex::new(Mode::Act),
            latest_frame_id: Mutex::new(None),
            latest_frame_meta: Mutex::new(None),
            provider_retries: AtomicU32::new(0),
            suppress_stopped_status: AtomicBool::new(false),
            last_frame_hash: Mutex::new(None),
        }
    }
}

fn frame_hash(png: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    png.hash(&mut hasher);
    hasher.finish()
}

/// PID of the currently running brain child ("0" = none), used to make sure
/// the sidecar process does not outlive the UI when the user quits.
#[derive(Default)]
pub struct BrainProcess(pub AtomicU32);

/// Kill the brain sidecar if one is running (called on app exit).
pub fn kill_brain_now(app: &AppHandle) {
    let pid = app.state::<BrainProcess>().0.swap(0, Ordering::SeqCst);
    if pid != 0 {
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn truncate_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

struct ReadyInfo {
    port: u16,
    token: String,
}

/// Spawn the brain process and read its one-line stdout handshake.
fn spawn_brain() -> Result<(Child, ReadyInfo), String> {
    let cmd = match std::env::var("SKYFALL_BRAIN_CMD") {
        Ok(command) => command,
        Err(_) => packaged_brain_path()
            .map(|path| format!("\"{}\"", path.display()))
            .unwrap_or_else(|| "skyfall-brain".to_string()),
    };
    let trimmed = cmd.trim();
    let (program, arguments) = if let Some(quoted) = trimmed.strip_prefix('"') {
        let (program, rest) = quoted.split_once('"').ok_or("unterminated quoted SKYFALL_BRAIN_CMD")?;
        (program, rest.split_whitespace().collect::<Vec<_>>())
    } else {
        let mut parts = trimmed.split_whitespace();
        let program = parts.next().ok_or("empty SKYFALL_BRAIN_CMD")?;
        (program, parts.collect::<Vec<_>>())
    };
    let mut child = Command::new(program)
        .args(arguments)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("failed to start brain ({cmd}): {e}. Set SKYFALL_BRAIN_CMD."))?;
    let stdout = child.stdout.take().ok_or("brain stdout not piped")?;
    let mut line = String::new();
    BufReader::new(stdout)
        .read_line(&mut line)
        .map_err(|e| format!("reading brain ready line: {e}"))?;
    let v: Value =
        serde_json::from_str(line.trim()).map_err(|e| format!("brain ready line is not JSON: {e}"))?;
    if v["skyfall"] != "ready" {
        return Err(format!("unexpected brain handshake: {line}"));
    }
    let port = v["port"].as_u64().ok_or("ready line missing port")? as u16;
    let token = v["token"].as_str().ok_or("ready line missing token")?.to_string();
    Ok((child, ReadyInfo { port, token }))
}

fn packaged_brain_path() -> Option<std::path::PathBuf> {
    let path = std::env::current_exe().ok()?.parent()?.join("skyfall-brain.exe");
    path.is_file().then_some(path)
}

fn client_hello(token: &str, displays: &[DisplayInfo], mode: Mode) -> Envelope {
    Envelope::new(
        MsgType::Hello,
        Payload::Hello(Hello::Client(HelloClient {
            token: token.to_string(),
            client: AppInfo { name: "skyfall-client".into(), version: env!("CARGO_PKG_VERSION").into() },
            mode,
            displays: displays
                .iter()
                .map(|d| Display {
                    id: d.id.clone(),
                    origin: d.origin,
                    size_px: d.size_px,
                    scale: d.scale,
                })
                .collect(),
            capabilities: vec![
                Capability::Uia,
                Capability::Voice,
                Capability::MultiMonitor,
                Capability::Tts,
            ],
        })),
    )
}

/// Encode a captured frame as a protocol Frame, attaching the compact UIA
/// tree of the focused window when it could be read.
fn frame_message(captured: &skyfall_capture::CapturedFrame, uia: Option<UiaNode>) -> Envelope {
    let b64 = base64::engine::general_purpose::STANDARD.encode(&captured.png);
    Envelope::new(
        MsgType::Frame,
        Payload::Frame(Frame {
            frame_id: Uuid::new_v4(),
            origin: captured.origin,
            size_px: captured.size_px,
            scale: captured.scale,
            image: FrameImage {
                format: ImageFormat::Png,
                width_px: captured.image_w,
                height_px: captured.image_h,
                data_b64: b64,
            },
            cursor: None,
            uia,
        }),
    )
}

/// Read the focused window's accessibility tree, converted to image space of
/// `captured`. Failures are ignored: the screenshot alone is still usable.
fn read_uia(captured: &skyfall_capture::CapturedFrame) -> Option<UiaNode> {
    let meta = FrameMeta {
        origin: captured.origin,
        size_px: captured.size_px,
        image_w: captured.image_w,
        image_h: captured.image_h,
        scale: captured.scale,
    };
    let reader = Win32UiaReader::new(Some(meta));
    match reader.focused_tree(200) {
        Ok(tree) => Some(tree),
        Err(e) => {
            eprintln!("uia read failed (continuing without it): {e}");
            None
        }
    }
}

#[derive(Debug)]
enum Refusal {
    Gate(RefusalReason),
    StaleFrame,
    Input(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Gate(r) => write!(f, "refused by client safety: {r:?}"),
            Refusal::StaleFrame => write!(f, "stale frame: the screen moved on"),
            Refusal::Input(e) => write!(f, "input injection failed: {e}"),
        }
    }
}

fn inject_err(e: skyfall_input::InjectError) -> Refusal {
    Refusal::Input(e.to_string())
}

/// Execute one action after the two client-side checks. Action coordinates
/// arrive in frame-image space and are converted to virtual-screen physical
/// pixels using the geometry of the frame the action was decided from.
fn execute_action(
    action: &skyfall_protocol::Action,
    safety: &SafetyInfo,
    mode: Mode,
    frame_id: Uuid,
    state: &ClientState,
) -> Result<&'static str, Refusal> {
    if let ClientVerdict::Refuse(reason) = client_may_execute(action, safety, mode) {
        return Err(Refusal::Gate(reason));
    }
    let latest = *state.latest_frame_id.lock().expect("poisoned");
    if latest != Some(frame_id) {
        return Err(Refusal::StaleFrame);
    }

    let meta = *state.latest_frame_meta.lock().expect("poisoned");
    let to_virtual = |p: ImagePoint| -> Result<VirtualPoint, Refusal> {
        let meta = meta.ok_or_else(|| Refusal::Input("frame geometry unavailable".into()))?;
        skyfall_core::coords::image_to_virtual(p, &meta)
            .map_err(|e| Refusal::Input(format!("coordinates outside frame: {e}")))
    };
    let pt = |x: u32, y: u32| to_virtual(ImagePoint { x, y });

    let mut injector = Win32Injector::default();
    match action {
        skyfall_protocol::Action::MouseMove { x, y } => injector.move_to(pt(*x, *y)?).map_err(inject_err)?,
        skyfall_protocol::Action::Click { x, y, button, clicks } => {
            injector.move_to(pt(*x, *y)?).map_err(inject_err)?;
            injector.click(*button, *clicks).map_err(inject_err)?;
        }
        skyfall_protocol::Action::Scroll { x, y, delta } => {
            injector.move_to(pt(*x, *y)?).map_err(inject_err)?;
            injector.scroll(*delta).map_err(inject_err)?;
        }
        skyfall_protocol::Action::Key { combo } => {
            let chord = parse_chord(combo).map_err(|_| Refusal::Gate(RefusalReason::BlockedByGate))?;
            injector.key_chord(&chord).map_err(inject_err)?;
        }
        skyfall_protocol::Action::TypeText { text, pos } => {
            if let Some(p) = pos {
                injector.move_to(pt(p.x, p.y)?).map_err(inject_err)?;
                injector.click(ClickButton::Left, 1).map_err(inject_err)?;
            }
            injector.type_text(text).map_err(inject_err)?;
        }
        skyfall_protocol::Action::Wait { ms } => {
            std::thread::sleep(std::time::Duration::from_millis(u64::from(*ms)));
        }
        skyfall_protocol::Action::Drag { from, to, button } => {
            injector.move_to(pt(from.x, from.y)?).map_err(inject_err)?;
            injector.drag_to(pt(to.x, to.y)?, *button).map_err(inject_err)?;
        }
        // Drive the accessibility element; optionally fall back to a click.
        skyfall_protocol::Action::Uia { element_ref, method, value, pos, fallback_click } => {
            let reader = Win32UiaReader::default();
            match reader.perform(element_ref, *method, value.as_deref()) {
                Ok(()) => {}
                Err(e) if *fallback_click && pos.is_some() => {
                    let p = pos.expect("checked above");
                    injector.move_to(pt(p.x, p.y)?).map_err(inject_err)?;
                    injector.click(ClickButton::Left, 1).map_err(inject_err)?;
                    eprintln!("uia failed, fell back to click: {e}");
                }
                Err(e) => return Err(Refusal::Input(format!("uia: {e}"))),
            }
        }
        // Overlay-only: never touches the input stack.
        skyfall_protocol::Action::Highlight { .. } | skyfall_protocol::Action::PointAt { .. } => {
            return Ok("overlay")
        }
    }
    Ok("done")
}

/// How long the overlay cursor takes to glide to a target before input lands.
const OVERLAY_ARRIVAL_MS: u64 = 190;

/// Overlay cues returned by `emit_overlay` for the action about to run.
#[derive(Default)]
struct OverlayCue {
    target: Option<(f64, f64)>,
    /// Wait for the cursor to visibly arrive before injecting input.
    wait_for_arrival: bool,
    /// Click ripple/press emitted after the action succeeds.
    click: Option<serde_json::Value>,
}

fn action_kind(action: &skyfall_protocol::Action) -> &'static str {
    use skyfall_protocol::Action as A;
    match action {
        A::PointAt { .. } => "point",
        A::MouseMove { .. } => "move",
        A::Click { .. } => "click",
        A::Scroll { .. } => "scroll",
        A::TypeText { .. } => "type",
        A::Key { .. } => "key",
        A::Wait { .. } => "wait",
        A::Drag { .. } => "drag",
        A::Highlight { .. } => "highlight",
        A::Uia { .. } => "uia",
    }
}

/// Draw the action on the overlay before it happens: the Skyfall cursor moves
/// to the target, highlights get boxes. Image px -> virtual screen px.
fn emit_overlay(
    app: &AppHandle,
    action: &skyfall_protocol::Action,
    explanation: &str,
    state: &ClientState,
) -> OverlayCue {
    use skyfall_protocol::Action as A;

    let meta = *state.latest_frame_meta.lock().expect("poisoned");
    let mut payload = serde_json::json!({
        "explanation": explanation,
        "action": action_kind(action),
    });
    let mut cue = OverlayCue::default();
    if let Some(meta) = meta {
        let to_screen = |x: u32, y: u32| {
            skyfall_core::coords::image_to_virtual(skyfall_protocol::ImagePoint { x, y }, &meta).ok()
        };
        let to_overlay = |x: u32, y: u32| -> Option<(f64, f64)> {
            overlay_point(app, to_screen(x, y)?)
        };
        match action {
            A::PointAt { x, y } | A::MouseMove { x, y } | A::Click { x, y, .. } | A::Scroll { x, y, .. } => {
                cue.target = to_overlay(*x, *y);
            }
            A::TypeText { pos: Some(p), .. } => {
                cue.target = to_overlay(p.x, p.y);
            }
            A::Drag { from, to, .. } => {
                cue.target = to_overlay(from.x, from.y);
                if let Some((tx, ty)) = to_overlay(to.x, to.y) {
                    payload["to"] = serde_json::json!({ "x": tx, "y": ty });
                }
            }
            A::Highlight { rect } => {
                if let (Some(tl), Some(br)) =
                    (to_screen(rect.x, rect.y), to_screen(rect.x + rect.w - 1, rect.y + rect.h - 1))
                {
                    if let (Some((left, top)), Some((right, bottom))) =
                        (overlay_point(app, tl), overlay_point(app, br))
                    {
                        payload["boxes"] = serde_json::json!([{
                            "x": left, "y": top,
                            "w": right - left + 1.0, "h": bottom - top + 1.0
                        }]);
                    }
                }
            }
            _ => {}
        }
        if let Some((x, y)) = cue.target {
            payload["x"] = serde_json::json!(x);
            payload["y"] = serde_json::json!(y);
        }
    }
    match action {
        A::MouseMove { .. }
        | A::Click { .. }
        | A::Scroll { .. }
        | A::TypeText { pos: Some(_), .. }
        | A::Drag { .. } => cue.wait_for_arrival = cue.target.is_some(),
        _ => {}
    }
    if let Some((x, y)) = cue.target {
        match action {
            A::Click { button, clicks, .. } => {
                cue.click = Some(serde_json::json!({
                    "x": x, "y": y,
                    "button": format!("{button:?}").to_lowercase(),
                    "clicks": clicks,
                }));
            }
            A::TypeText { pos: Some(_), .. } => {
                cue.click = Some(serde_json::json!({ "x": x, "y": y, "button": "left", "clicks": 1 }));
            }
            _ => {}
        }
    }
    let _ = app.emit("overlay-update", payload);
    cue
}

/// Convert physical virtual-desktop coordinates into this full-screen
/// overlay's WebView CSS pixels. This accounts for both the monitor origin
/// and the window's DPI scale factor.
fn overlay_point(app: &AppHandle, point: VirtualPoint) -> Option<(f64, f64)> {
    let window = app.get_webview_window("overlay")?;
    let origin = window.outer_position().ok()?;
    let scale = window.scale_factor().ok().filter(|scale| *scale > 0.0).unwrap_or(1.0);
    Some((
        f64::from(point.x - origin.x) / scale,
        f64::from(point.y - origin.y) / scale,
    ))
}

type WsSink = futures_util::stream::SplitSink<
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    Message,
>;

async fn send_ws(sink: &mut WsSink, env: &Envelope) -> Result<(), String> {
    let text = env.to_wire().map_err(|e| e.to_string())?;
    sink.send(Message::Text(text.into())).await.map_err(|e| e.to_string())
}

/// Capture the screen, build the next `frame`, update the stale-frame guard
/// and return `(frame, screen_changed_since_previous_frame)`.
async fn capture_frame(app: &AppHandle) -> Result<(Envelope, bool), String> {
    let state = app.state::<ClientState>();
    let displays = Win32Capturer.displays().unwrap_or_default();
    let target = displays.first().map(|d| d.id.clone()).unwrap_or_default();
    let captured = Win32Capturer.capture(&target, 1280).map_err(|e| e.to_string())?;
    let hash = frame_hash(&captured.png);
    let changed = {
        let mut last = state.last_frame_hash.lock().expect("poisoned");
        let changed = last.is_none_or(|previous| previous != hash);
        *last = Some(hash);
        changed
    };
    let uia = read_uia(&captured);
    let frame = frame_message(&captured, uia);
    if let Payload::Frame(f) = &frame.payload {
        *state.latest_frame_id.lock().expect("poisoned") = Some(f.frame_id);
        *state.latest_frame_meta.lock().expect("poisoned") = Some(FrameMeta {
            origin: f.origin,
            size_px: f.size_px,
            image_w: f.image.width_px,
            image_h: f.image.height_px,
            scale: f.scale,
        });
    }
    Ok((frame, changed))
}

async fn send_capture_error(app: &AppHandle, sink: &mut WsSink, error: &str) -> Result<(), String> {
    let _ = app.emit("status", format!("screen capture failed: {error}"));
    let err = Envelope::new(
        MsgType::Error,
        Payload::Error(ErrorPayload {
            code: ErrorCode::CaptureFailed,
            message: truncate_chars(&format!("screen capture failed: {error}"), 500),
            retryable: true,
        }),
    );
    send_ws(sink, &err).await
}

/// Capture the screen and send it as the next `frame`, updating the
/// stale-frame guard's state so the brain can decide from (and act on) it.
async fn send_fresh_frame(app: &AppHandle, sink: &mut WsSink) -> Result<(), String> {
    match capture_frame(app).await {
        Ok((frame, _)) => send_ws(sink, &frame).await,
        Err(e) => send_capture_error(app, sink, &e).await,
    }
}

/// Entry point: keep the brain alive and reconnect with backoff when the
/// connection drops. Never gives up so the UI stays usable for settings.
pub async fn run(app: AppHandle) {
    let mut backoff_ms: u64 = 500;
    loop {
        let result = run_inner(&app).await;
        if let Ok(mut tx) = app.state::<BrainChannel>().tx.lock() {
            *tx = None;
        }
        if let Ok(mut id) = app.state::<ClientState>().latest_frame_id.lock() {
            *id = None;
        }
        if let Ok(mut meta) = app.state::<ClientState>().latest_frame_meta.lock() {
            *meta = None;
        }
        if let Ok(mut hash) = app.state::<ClientState>().last_frame_hash.lock() {
            *hash = None;
        }
        let _ = app.emit("confirm-clear", ());
        let _ = app.emit("overlay-clear", ());
        match result {
            Ok(()) => {
                let _ = app.emit("status", "brain disconnected · reconnecting");
                backoff_ms = 500;
            }
            Err(e) => {
                let _ = app.emit("status", format!("brain connection failed: {e}"));
                eprintln!("skyfall brain client: {e}");
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
        backoff_ms = (backoff_ms * 2).min(5_000);
    }
}

async fn run_inner(app: &AppHandle) -> Result<(), String> {
    let (mut child, ready) = spawn_brain()?;
    app.state::<BrainProcess>().0.store(child.id(), Ordering::SeqCst);
    let outcome = pump(app, ready).await;
    // Never leave a brain sidecar behind when the connection ends.
    let _ = child.kill();
    let _ = child.wait();
    app.state::<BrainProcess>().0.store(0, Ordering::SeqCst);
    outcome
}

async fn pump(app: &AppHandle, ready: ReadyInfo) -> Result<(), String> {
    let url = format!("ws://127.0.0.1:{}", ready.port);
    let (ws, _) = tokio_tungstenite::connect_async(&url)
        .await
        .map_err(|e| format!("connect {url}: {e}"))?;
    let (mut sink, mut stream) = ws.split();

    let displays = Win32Capturer.displays().unwrap_or_default();
    let state = app.state::<ClientState>();
    let channel = app.state::<BrainChannel>();
    let mode = *state.mode.lock().expect("poisoned");
    let hello = client_hello(&ready.token, &displays, mode);
    send_ws(&mut sink, &hello).await?;

    // Reapply the user's saved provider and preferences to each new brain
    // process. API keys are loaded separately from Windows Credential Manager.
    let settings = app
        .state::<crate::SettingsState>()
        .0
        .lock()
        .map_err(|_| "settings lock poisoned")?
        .clone()
        .unwrap_or_default();
    let settings_env = Envelope::new(
        MsgType::Status,
        Payload::Status(StatusPayload::Set(StatusSetPayload {
            set: SettingsSet {
                mode: Some(mode),
                mute_voice: Some(settings.mute_voice),
                provider: Some(settings.provider),
                model: Some(settings.model.trim().to_string()),
            },
        })),
    );
    send_ws(&mut sink, &settings_env).await?;

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Envelope>();
    *channel.tx.lock().expect("poisoned") = Some(tx);
    state.provider_retries.store(0, Ordering::Relaxed);

    let _ = app.emit("status", "brain connected");

    loop {
        tokio::select! {
            outbound = rx.recv() => {
                let Some(env) = outbound else { break };
                let starts_task = matches!(
                    &env.payload,
                    Payload::Transcript(t) if t.is_final && !t.text.trim().is_empty()
                );
                send_ws(&mut sink, &env).await?;
                // The brain decides from a frame: right after a new task starts
                // (typed or dictated) capture and send the first one.
                if starts_task {
                    state.provider_retries.store(0, Ordering::Relaxed);
                    state.suppress_stopped_status.store(false, Ordering::Relaxed);
                    send_fresh_frame(app, &mut sink).await?;
                }
            }
            inbound = stream.next() => {
                let Some(Ok(message)) = inbound else { break };
                let Message::Text(text) = message else { continue };
                let env = match Envelope::parse_strict(text.as_str()) {
                    Ok(env) => env,
                    Err(e) => { let _ = app.emit("status", format!("protocol error: {e}")); continue; }
                };
                handle_inbound(app, &mut sink, env).await?;
            }
        }
    }
    Ok(())
}

async fn handle_inbound(
    app: &AppHandle,
    sink: &mut WsSink,
    env: Envelope,
) -> Result<(), String> {
    let state = app.state::<ClientState>();
    match env.payload {
        Payload::Hello(Hello::Brain(brain)) => {
            state.provider_retries.store(0, Ordering::Relaxed);
            state.suppress_stopped_status.store(false, Ordering::Relaxed);
            let _ = app.emit(
                "brain-info",
                serde_json::json!({
                    "provider": brain.provider.name,
                    "model": brain.provider.model,
                    "vision": brain.provider.vision,
                    "session": brain.session_id.to_string(),
                }),
            );
            let _ = app.emit(
                "status",
                format!("brain ready · {} · {}", brain.provider.name, brain.provider.model),
            );
        }
        Payload::Status(status) => match status {
            StatusPayload::State(s) => {
                if s.state != StatusState::Stopped {
                    let _ = app.emit("overlay-state", cursor_state_for_status(s.state));
                    state.suppress_stopped_status.store(false, Ordering::Relaxed);
                }
                if matches!(s.state, StatusState::Idle | StatusState::Stopped) {
                    let _ = app.emit("overlay-clear", ());
                }
                // A provider error stopped this task; keep the detailed error
                // visible instead of replacing it with `Stopped · error`.
                let suppress = s.state == StatusState::Stopped
                    && state.suppress_stopped_status.swap(false, Ordering::Relaxed);
                if !suppress {
                    let _ = app.emit(
                        "status",
                        format!(
                            "{:?}{}",
                            s.state,
                            s.detail.map(|d| format!(" · {d}")).unwrap_or_default()
                        ),
                    );
                }
            }
            StatusPayload::Set(set) => {
                if let Some(mode) = set.set.mode {
                    *state.mode.lock().expect("poisoned") = mode;
                }
            }
        },
        Payload::PlanUpdate(plan) => {
            let _ = app.emit("plan", plan);
        }
        Payload::Transcript(t) => {
            let _ = app.emit("transcript", t);
        }
        Payload::ConfirmRequest(c) => {
            let _ = app.emit("overlay-state", "paused");
            if let Some(text) = &c.say {
                voice::speak(app, text);
            }
            let _ = app.emit("confirm-request", c);
        }
        Payload::ActionRequest(req) => {
            state.provider_retries.store(0, Ordering::Relaxed);
            let cue = emit_overlay(app, &req.action, &req.explanation, &state);
            // Speak whatever the agent says, whether it is a progress note or
            // the final reply. Mute is respected by `voice::speak`.
            if let Some(text) = &req.say {
                voice::speak(app, text);
            }
            if cue.wait_for_arrival {
                // Let the overlay cursor visibly glide to the target before
                // the click/keystroke lands so movement and click line up.
                tokio::time::sleep(std::time::Duration::from_millis(OVERLAY_ARRIVAL_MS)).await;
            }
            let mode = *state.mode.lock().expect("poisoned");
            let outcome = execute_action(&req.action, &req.safety, mode, req.frame_id, &state);
            if outcome.is_ok() {
                if let Some(click) = cue.click {
                    let _ = app.emit("overlay-click", click);
                }
                // Give the UI a moment to react before we look at the screen.
                tokio::time::sleep(std::time::Duration::from_millis(120)).await;
            }
            // Capture the result screen first so action_result can report
            // whether anything changed, then send action_result + the frame.
            let captured = capture_frame(app).await;
            let screen_changed = captured.as_ref().ok().map(|(_, changed)| *changed);
            let result = match outcome {
                Ok(_) => ActionResult {
                    ok: true,
                    error: None,
                    duration_ms: None,
                    screen_changed,
                },
                Err(refusal) => {
                    let code = match refusal {
                        Refusal::StaleFrame => ActionErrorCode::StaleFrame,
                        Refusal::Gate(RefusalReason::GuideMode) => ActionErrorCode::GuideMode,
                        Refusal::Gate(_) => ActionErrorCode::BlockedByGate,
                        Refusal::Input(_) => ActionErrorCode::InputFailed,
                    };
                    ActionResult {
                        ok: false,
                        error: Some(ActionError {
                            code,
                            message: truncate_chars(&refusal.to_string(), 300),
                        }),
                        duration_ms: None,
                        screen_changed: None,
                    }
                }
            };
            let reply = Envelope::reply(MsgType::ActionResult, Payload::ActionResult(result), env.id);
            send_ws(sink, &reply).await?;

            // Send the fresh frame so the brain can decide the next step.
            match captured {
                Ok((frame, _)) => send_ws(sink, &frame).await?,
                Err(e) => send_capture_error(app, sink, &e).await?,
            }
        }
        Payload::Stop(stop) => {
            if let Some(say) = stop.say.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                voice::speak(app, say);
            }
            // An error status has already been shown with the real cause;
            // `stopped: Error` would hide it behind a generic label.
            if !matches!(stop.reason, StopReason::Error) {
                let _ = app.emit("overlay-state", cursor_state_for_stop(stop.reason));
                if matches!(stop.reason, StopReason::TaskDone) {
                    let detail = stop.detail.as_deref().unwrap_or("task complete");
                    let _ = app.emit("status", format!("Done - {}", truncate_chars(detail, 300)));
                } else {
                    let _ = app.emit("status", format!("stopped: {:?}", stop.reason));
                }
            }
            let _ = app.emit("confirm-clear", ());
            if matches!(
                stop.reason,
                StopReason::UserStop | StopReason::KillSwitch | StopReason::SessionEnd
            ) {
                let _ = app.emit("overlay-clear", ());
            }
        }
        Payload::Error(e) => {
            let _ = app.emit("overlay-state", "error");
            let retryable = e.retryable
                && matches!(e.code, ErrorCode::ProviderError | ErrorCode::RateLimited | ErrorCode::Timeout);
            if retryable {
                let attempt = state.provider_retries.fetch_add(1, Ordering::Relaxed) + 1;
                if attempt <= 2 {
                    let delay_ms = 800 * u64::from(attempt);
                    let _ = app.emit("status", format!("Provider hiccup · retrying ({attempt}/2)…"));
                    tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                    send_fresh_frame(app, sink).await?;
                    return Ok(());
                }
            }
            // Out of retries (or not retryable): surface the real reason and
            // stop the task instead of leaving it half-alive with no feedback.
            state.provider_retries.store(0, Ordering::Relaxed);
            let is_provider = matches!(
                e.code,
                ErrorCode::ProviderError | ErrorCode::RateLimited | ErrorCode::Timeout
            );
            let label = if is_provider { "Provider error" } else { "Agent error" };
            let _ = app.emit("status", format!("{label}: {}", truncate_chars(&e.message, 400)));
            state.suppress_stopped_status.store(true, Ordering::Relaxed);
            let stop = Envelope::new(
                MsgType::Stop,
                Payload::Stop(StopPayload {
                    reason: StopReason::Error,
                    detail: Some(format!("{:?}", e.code)),
                    say: None,
                }),
            );
            let _ = send_ws(sink, &stop).await;
        }
        Payload::Hello(Hello::Client(_))
        | Payload::AudioChunk(_)
        | Payload::ActionResult(_)
        | Payload::ConfirmResponse(_)
        | Payload::Frame(_) => {}
    }
    Ok(())
}
