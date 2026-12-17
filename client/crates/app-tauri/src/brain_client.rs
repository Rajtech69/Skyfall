//! Brain client: spawns the Python brain, connects over loopback WebSocket,
//! speaks protocol v1, executes actions, and captures frames.
//!
//! Everything the brain decides passes through TWO client-side checks before
//! touching the input stack:
//!   1. `skyfall_core::safety` (hard never-rules, guide mode),
//!   2. the stale-frame guard (only the latest frame can be acted on).

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::os::windows::process::CommandExt;

use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use skyfall_capture::{ScreenCapturer, Win32Capturer};
use skyfall_core::coords::{DisplayInfo, FrameMeta};
use skyfall_core::safety::{client_may_execute, ClientVerdict, RefusalReason};
use skyfall_input::{parse_chord, InputInjector, Win32Injector};
use skyfall_protocol::action::VirtualPoint;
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
}

impl Default for ClientState {
    fn default() -> Self {
        Self {
            mode: Mutex::new(Mode::Act),
            latest_frame_id: Mutex::new(None),
            latest_frame_meta: Mutex::new(None),
        }
    }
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
            capabilities: vec![Capability::Uia, Capability::MultiMonitor],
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

/// Execute one action after the two client-side checks.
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

    let pt = |x: u32, y: u32| VirtualPoint { x: x as i32, y: y as i32 };
    let mut injector = Win32Injector::default();
    match action {
        skyfall_protocol::Action::MouseMove { x, y } => injector.move_to(pt(*x, *y)).map_err(inject_err)?,
        skyfall_protocol::Action::Click { x, y, button, clicks } => {
            injector.move_to(pt(*x, *y)).map_err(inject_err)?;
            injector.click(*button, *clicks).map_err(inject_err)?;
        }
        skyfall_protocol::Action::Scroll { x, y, delta } => {
            injector.move_to(pt(*x, *y)).map_err(inject_err)?;
            injector.scroll(*delta).map_err(inject_err)?;
        }
        skyfall_protocol::Action::Key { combo } => {
            let chord = parse_chord(combo).map_err(|_| Refusal::Gate(RefusalReason::BlockedByGate))?;
            injector.key_chord(&chord).map_err(inject_err)?;
        }
        skyfall_protocol::Action::TypeText { text, .. } => injector.type_text(text).map_err(inject_err)?,
        skyfall_protocol::Action::Wait { ms } => {
            std::thread::sleep(std::time::Duration::from_millis(u64::from(*ms)));
        }
        skyfall_protocol::Action::Drag { from, to, button } => {
            injector.move_to(pt(from.x, from.y)).map_err(inject_err)?;
            injector.drag_to(pt(to.x, to.y), *button).map_err(inject_err)?;
        }
        // Drive the accessibility element; optionally fall back to a click.
        skyfall_protocol::Action::Uia { element_ref, method, value, pos, fallback_click } => {
            let reader = Win32UiaReader::default();
            match reader.perform(element_ref, *method, value.as_deref()) {
                Ok(()) => {}
                Err(e) if *fallback_click && pos.is_some() => {
                    let p = pos.expect("checked above");
                    injector.move_to(pt(p.x, p.y)).map_err(inject_err)?;
                    injector.click(skyfall_protocol::ClickButton::Left, 1).map_err(inject_err)?;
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

/// Draw the action on the overlay before it happens: the Skyfall cursor moves
/// to the target, highlights get boxes. Image px -> virtual screen px.
fn emit_overlay(app: &AppHandle, action: &skyfall_protocol::Action, explanation: &str, state: &ClientState) {
    let meta = *state.latest_frame_meta.lock().expect("poisoned");
    let mut payload = serde_json::json!({ "explanation": explanation });
    if let Some(meta) = meta {
        let to_screen = |x: u32, y: u32| {
            skyfall_core::coords::image_to_virtual(skyfall_protocol::ImagePoint { x, y }, &meta).ok()
        };
        match action {
            skyfall_protocol::Action::PointAt { x, y }
            | skyfall_protocol::Action::MouseMove { x, y }
            | skyfall_protocol::Action::Click { x, y, .. }
            | skyfall_protocol::Action::Scroll { x, y, .. } => {
                if let Some(p) = to_screen(*x, *y) {
                    if let Some((x, y)) = overlay_point(app, p) {
                        payload["x"] = serde_json::json!(x);
                        payload["y"] = serde_json::json!(y);
                    }
                }
            }
            skyfall_protocol::Action::TypeText { pos: Some(p), .. } => {
                if let Some(s) = to_screen(p.x, p.y) {
                    if let Some((x, y)) = overlay_point(app, s) {
                        payload["x"] = serde_json::json!(x);
                        payload["y"] = serde_json::json!(y);
                    }
                }
            }
            skyfall_protocol::Action::Drag { from, .. } => {
                if let Some(s) = to_screen(from.x, from.y) {
                    if let Some((x, y)) = overlay_point(app, s) {
                        payload["x"] = serde_json::json!(x);
                        payload["y"] = serde_json::json!(y);
                    }
                }
            }
            skyfall_protocol::Action::Highlight { rect } => {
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
    }
    let _ = app.emit("overlay-update", payload);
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

async fn send_ws(
    sink: &mut futures_util::stream::SplitSink<
        tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
        Message,
    >,
    env: &Envelope,
) -> Result<(), String> {
    let text = env.to_wire().map_err(|e| e.to_string())?;
    sink.send(Message::Text(text.into())).await.map_err(|e| e.to_string())
}

/// Entry point: spawn brain, connect, handshake, then pump messages.
pub async fn run(app: AppHandle) {
    if let Err(e) = run_inner(&app).await {
        let _ = app.emit("status", format!("brain connection failed: {e}"));
        eprintln!("skyfall brain client: {e}");
    }
}

async fn run_inner(app: &AppHandle) -> Result<(), String> {
    let (_child, ready) = spawn_brain()?;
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

    let _ = app.emit("status", "brain connected");

    loop {
        tokio::select! {
            outbound = rx.recv() => {
                let Some(env) = outbound else { break };
                send_ws(&mut sink, &env).await?;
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
    sink: &mut futures_util::stream::SplitSink<
        tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
        Message,
    >,
    env: Envelope,
) -> Result<(), String> {
    let state = app.state::<ClientState>();
    match env.payload {
        Payload::Hello(Hello::Brain(brain)) => {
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
                let _ = app.emit("overlay-state", cursor_state_for_status(s.state));
                let _ = app.emit("status", format!("{:?}{}", s.state, s.detail.map(|d| format!(" · {d}")).unwrap_or_default()));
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
            let _ = app.emit("confirm-request", c);
        }
        Payload::ActionRequest(req) => {
            emit_overlay(app, &req.action, &req.explanation, &state);
            if let Some(text) = &req.say {
                voice::speak(app, text);
            }
            let mode = *state.mode.lock().expect("poisoned");
            let outcome = execute_action(&req.action, &req.safety, mode, req.frame_id, &state);
            let result = match outcome {
                Ok(_) => ActionResult { ok: true, error: None, duration_ms: None, screen_changed: None },
                Err(refusal) => {
                    let code = match refusal {
                        Refusal::StaleFrame => ActionErrorCode::StaleFrame,
                        Refusal::Gate(RefusalReason::GuideMode) => ActionErrorCode::GuideMode,
                        Refusal::Gate(_) => ActionErrorCode::BlockedByGate,
                        Refusal::Input(_) => ActionErrorCode::InputFailed,
                    };
                    ActionResult {
                        ok: false,
                        error: Some(ActionError { code, message: refusal.to_string() }),
                        duration_ms: None,
                        screen_changed: None,
                    }
                }
            };
            let reply = Envelope::reply(MsgType::ActionResult, Payload::ActionResult(result), env.id);
            send_ws(sink, &reply).await?;

            // Ask for a fresh frame so the brain can decide the next step.
            let displays = Win32Capturer.displays().unwrap_or_default();
            let target = displays.first().map(|d| d.id.clone()).unwrap_or_default();
            match Win32Capturer.capture(&target, 1280) {
                Ok(captured) => {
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
                    send_ws(sink, &frame).await?;
                }
                Err(e) => {
                    let err = Envelope::new(
                        MsgType::Error,
                        Payload::Error(ErrorPayload {
                            code: ErrorCode::CaptureFailed,
                            message: format!("screen capture failed: {e}"),
                            retryable: true,
                        }),
                    );
                    send_ws(sink, &err).await?;
                }
            }
        }
        Payload::Stop(stop) => {
            let _ = app.emit("overlay-state", cursor_state_for_stop(stop.reason));
            let _ = app.emit("status", format!("stopped: {:?}", stop.reason));
            let _ = app.emit("confirm-clear", ());
        }
        Payload::Error(e) => {
            let _ = app.emit("overlay-state", "error");
            let _ = app.emit("status", format!("brain error: {} ({:?})", e.message, e.code));
        }
        Payload::Hello(Hello::Client(_))
        | Payload::AudioChunk(_)
        | Payload::ActionResult(_)
        | Payload::ConfirmResponse(_)
        | Payload::Frame(_) => {}
    }
    Ok(())
}
