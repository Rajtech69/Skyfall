//! Protocol v1 contract tests.
//!
//! Every message type is built with the Rust types, serialized, validated
//! against the SAME JSON schema file the Python brain uses, then parsed back
//! and compared for round-trip equality.

use serde_json::json;
use skyfall_protocol::action::{Action, ClickButton, ImagePoint, ImageRect, SizePx, UiaMethod, VirtualPoint};
use skyfall_protocol::envelope::{Envelope, MsgType};
use skyfall_protocol::payload::*;
use skyfall_protocol::uia::UiaNode;
use skyfall_protocol::SCHEMA_JSON;
use uuid::Uuid;

fn schema() -> serde_json::Value {
    serde_json::from_str(SCHEMA_JSON).unwrap()
}

fn check(env: &Envelope) {
    let value: serde_json::Value = serde_json::to_value(env).unwrap();
    skyfall_protocol::validate_against_schema(&value)
        .unwrap_or_else(|e| panic!("schema rejected {value}: {e}"));
    // round-trip through the wire
    let wire = env.to_wire().unwrap();
    let back = Envelope::parse(&wire).unwrap();
    assert_eq!(&back, env);
}

fn sample_frame() -> Frame {
    Frame {
        frame_id: Uuid::new_v4(),
        origin: VirtualPoint { x: -1920, y: 0 },
        size_px: SizePx { w: 1920, h: 1080 },
        scale: 1.5,
        image: FrameImage {
            format: ImageFormat::Png,
            width_px: 1280,
            height_px: 720,
            data_b64: "iVBORw0KGgo=".into(),
        },
        cursor: Some(VirtualPoint { x: 10, y: 20 }),
        uia: Some(UiaNode {
            name: "Settings".into(),
            role: "window".into(),
            rect: ImageRect { x: 0, y: 0, w: 100, h: 100 },
            value: None,
            focused: Some(true),
            disabled: Some(false),
            children: Some(vec![UiaNode {
                name: "Dark mode".into(),
                role: "toggle".into(),
                rect: ImageRect { x: 10, y: 10, w: 50, h: 20 },
                value: Some("off".into()),
                focused: None,
                disabled: None,
                children: None,
            }]),
        }),
    }
}

// ---------- one canonical message per type ----------

#[test]
fn hello_client_roundtrips() {
    let env = Envelope::new(
        MsgType::Hello,
        Payload::Hello(Hello::Client(HelloClient {
            token: "t".repeat(40),
            client: AppInfo { name: "skyfall-client".into(), version: "0.1.0".into() },
            mode: Mode::Act,
            displays: vec![Display {
                id: r"\\.\DISPLAY1".into(),
                origin: VirtualPoint { x: 0, y: 0 },
                size_px: SizePx { w: 1920, h: 1080 },
                scale: 1.0,
            }],
            capabilities: vec![Capability::MultiMonitor, Capability::Uia],
        })),
    );
    check(&env);
    let value = serde_json::to_value(&env).unwrap();
    assert_eq!(value["payload"]["role"], "client");
}

#[test]
fn hello_brain_roundtrips() {
    let env = Envelope::new(
        MsgType::Hello,
        Payload::Hello(Hello::Brain(HelloBrain {
            brain: AppInfo { name: "skyfall-brain".into(), version: "0.1.0".into() },
            session_id: Uuid::new_v4(),
            limits: Limits { max_steps: 50, step_timeout_ms: 30_000, task_timeout_ms: 600_000, unchanged_frames_limit: 3 },
            provider: ProviderInfo { name: "gemini".into(), model: "gemini-3.8-flash".into(), vision: true },
        })),
    );
    check(&env);
    let value = serde_json::to_value(&env).unwrap();
    assert_eq!(value["payload"]["role"], "brain");
}

#[test]
fn audio_chunk_roundtrips() {
    let env = Envelope::new(
        MsgType::AudioChunk,
        Payload::AudioChunk(AudioChunk {
            seq: 0,
            is_final: true,
            data_b64: "AAECAw==".into(),
            format: Some(AudioFormat { codec: "pcm_s16le".into(), rate: 16_000, channels: 1 }),
        }),
    );
    check(&env);
    let value = serde_json::to_value(&env).unwrap();
    assert_eq!(value["payload"]["final"], true); // wire field is "final", not "is_final"
}

#[test]
fn transcript_roundtrips() {
    let env = Envelope::new(
        MsgType::Transcript,
        Payload::Transcript(Transcript {
            text: "open settings and turn on dark mode".into(),
            is_final: true,
            language: Some("en".into()),
            confidence: Some(0.93),
            duration_ms: Some(2100),
        }),
    );
    check(&env);
}

#[test]
fn frame_roundtrips_with_uia_and_negative_origin() {
    let env = Envelope::new(MsgType::Frame, Payload::Frame(sample_frame()));
    check(&env);
    let value = serde_json::to_value(&env).unwrap();
    assert_eq!(value["payload"]["origin"]["x"], -1920);
}

#[test]
fn action_request_roundtrips() {
    let env = Envelope::new(
        MsgType::ActionRequest,
        Payload::ActionRequest(ActionRequest {
            frame_id: Uuid::new_v4(),
            action: Action::Click { x: 100, y: 200, button: ClickButton::Left, clicks: 1 },
            explanation: "click the dark mode toggle".into(),
            say: Some("Turning on dark mode".into()),
            safety: SafetyInfo { class: SafetyClass::Safe, category: RiskCategory::NoneRisk, rule_ids: vec![] },
        }),
    );
    check(&env);
    let value = serde_json::to_value(&env).unwrap();
    assert_eq!(value["payload"]["safety"]["category"], "none");
    assert_eq!(value["payload"]["action"]["kind"], "click");
}

#[test]
fn action_result_roundtrips() {
    let env = Envelope::new(
        MsgType::ActionResult,
        Payload::ActionResult(ActionResult {
            ok: true,
            error: None,
            duration_ms: Some(120),
            screen_changed: Some(true),
        }),
    );
    check(&env);
}

#[test]
fn action_result_with_error_roundtrips() {
    let env = Envelope::new(
        MsgType::ActionResult,
        Payload::ActionResult(ActionResult {
            ok: false,
            error: Some(ActionError { code: ActionErrorCode::StaleFrame, message: "frame moved on".into() }),
            duration_ms: None,
            screen_changed: None,
        }),
    );
    check(&env);
}

#[test]
fn plan_update_roundtrips() {
    let env = Envelope::new(
        MsgType::PlanUpdate,
        Payload::PlanUpdate(PlanUpdate {
            steps: vec![
                PlanStep { id: "s1".into(), title: "open settings".into(), status: "done".into() },
                PlanStep { id: "s2".into(), title: "toggle dark mode".into(), status: "active".into() },
            ],
            summary: Some("halfway".into()),
        }),
    );
    check(&env);
}

#[test]
fn confirm_request_roundtrips() {
    let env = Envelope::new(
        MsgType::ConfirmRequest,
        Payload::ConfirmRequest(ConfirmRequest {
            confirm_id: Uuid::new_v4(),
            action: Action::TypeText { text: "hello".into(), pos: Some(ImagePoint { x: 5, y: 6 }) },
            risk_category: RiskCategory::SendMessage,
            reason: "sending a message on your behalf".into(),
            timeout_ms: 30_000,
            say: None,
        }),
    );
    check(&env);
}

#[test]
fn confirm_request_with_say_roundtrips() {
    let env = Envelope::new(
        MsgType::ConfirmRequest,
        Payload::ConfirmRequest(ConfirmRequest {
            confirm_id: Uuid::new_v4(),
            action: Action::Click { x: 10, y: 20, button: ClickButton::Left, clicks: 1 },
            risk_category: RiskCategory::Payment,
            reason: "this opens checkout".into(),
            timeout_ms: 30_000,
            say: Some("I need your approval before I place this order.".into()),
        }),
    );
    check(&env);
}

#[test]
fn confirm_response_roundtrips() {
    let env = Envelope::new(
        MsgType::ConfirmResponse,
        Payload::ConfirmResponse(ConfirmResponse { confirm_id: Uuid::new_v4(), decision: ConfirmDecision::AbortTask }),
    );
    check(&env);
}

#[test]
fn status_state_roundtrips() {
    let env = Envelope::new(
        MsgType::Status,
        Payload::Status(StatusPayload::State(StatusStatePayload {
            state: StatusState::Acting,
            detail: Some("clicking".into()),
            progress: Some(StepProgress { step: 2, max_steps: 50 }),
        })),
    );
    check(&env);
}

#[test]
fn status_set_roundtrips() {
    let env = Envelope::new(
        MsgType::Status,
        Payload::Status(StatusPayload::Set(StatusSetPayload {
            set: SettingsSet { mode: Some(Mode::Guide), mute_voice: Some(true), provider: None, model: None },
        })),
    );
    check(&env);
}

#[test]
fn error_roundtrips() {
    let env = Envelope::new(
        MsgType::Error,
        Payload::Error(ErrorPayload { code: ErrorCode::AuthFailed, message: "invalid token".into(), retryable: false }),
    );
    check(&env);
}

#[test]
fn stop_roundtrips() {
    let env = Envelope::new(
        MsgType::Stop,
        Payload::Stop(StopPayload { reason: StopReason::KillSwitch, detail: Some("esc-esc".into()), say: None }),
    );
    check(&env);
}

#[test]
fn stop_with_say_roundtrips() {
    let env = Envelope::new(
        MsgType::Stop,
        Payload::Stop(StopPayload {
            reason: StopReason::TaskDone,
            detail: Some("opened the settings page".into()),
            say: Some("Done. I opened the settings page for you.".into()),
        }),
    );
    check(&env);
}

// ---------- every action variant validates ----------

#[test]
fn all_action_variants_validate() {
    let actions = vec![
        Action::MouseMove { x: 1, y: 2 },
        Action::Click { x: 1, y: 2, button: ClickButton::Right, clicks: 2 },
        Action::Drag { from: ImagePoint { x: 0, y: 0 }, to: ImagePoint { x: 10, y: 10 }, button: ClickButton::Left },
        Action::Scroll { x: 5, y: 5, delta: -3 },
        Action::Key { combo: "ctrl+shift+t".into() },
        Action::TypeText { text: "hi".into(), pos: None },
        Action::Wait { ms: 500 },
        Action::Highlight { rect: ImageRect { x: 0, y: 0, w: 10, h: 10 } },
        Action::PointAt { x: 3, y: 4 },
        Action::Uia { element_ref: "0/1/2".into(), method: UiaMethod::Invoke, value: None, pos: None, fallback_click: false },
    ];
    for action in actions {
        let env = Envelope::new(
            MsgType::ActionRequest,
            Payload::ActionRequest(ActionRequest {
                frame_id: Uuid::new_v4(),
                action,
                explanation: "e".into(),
                say: None,
                safety: SafetyInfo { class: SafetyClass::Safe, category: RiskCategory::NoneRisk, rule_ids: vec![] },
            }),
        );
        check(&env);
    }
}

// ---------- rejections ----------

fn valid_action_request_json() -> serde_json::Value {
    let env = Envelope::new(
        MsgType::ActionRequest,
        Payload::ActionRequest(ActionRequest {
            frame_id: Uuid::new_v4(),
            action: Action::Click { x: 1, y: 2, button: ClickButton::Left, clicks: 1 },
            explanation: "e".into(),
            say: None,
            safety: SafetyInfo { class: SafetyClass::Safe, category: RiskCategory::NoneRisk, rule_ids: vec![] },
        }),
    );
    serde_json::to_value(env).unwrap()
}

#[test]
fn schema_rejects_unknown_type() {
    let mut v = valid_action_request_json();
    v["type"] = json!("bogus");
    assert!(skyfall_protocol::validate_against_schema(&v).is_err());
}

#[test]
fn schema_rejects_wrong_version() {
    let mut v = valid_action_request_json();
    v["v"] = json!(2);
    assert!(skyfall_protocol::validate_against_schema(&v).is_err());
}

#[test]
fn schema_rejects_uppercase_uuid() {
    let mut v = valid_action_request_json();
    v["id"] = json!(Uuid::new_v4().to_string().to_uppercase());
    assert!(skyfall_protocol::validate_against_schema(&v).is_err());
}

#[test]
fn schema_rejects_extra_payload_field() {
    let mut v = valid_action_request_json();
    v["payload"]["surprise"] = json!(true);
    assert!(skyfall_protocol::validate_against_schema(&v).is_err());
}

#[test]
fn schema_rejects_extra_envelope_field() {
    let mut v = valid_action_request_json();
    v["surprise"] = json!(true);
    assert!(skyfall_protocol::validate_against_schema(&v).is_err());
}

#[test]
fn parse_strict_rejects_bad_version() {
    let mut v = valid_action_request_json();
    v["v"] = json!(2);
    let err = Envelope::parse_strict(&v.to_string()).unwrap_err();
    assert!(matches!(err, skyfall_protocol::ProtocolError::Version(2)));
}

#[test]
fn parse_strict_accepts_valid() {
    let v = valid_action_request_json();
    Envelope::parse_strict(&v.to_string()).unwrap();
}

#[test]
fn schema_itself_loads() {
    let s = schema();
    assert_eq!(s["$schema"], "https://json-schema.org/draft/2020-12/schema");
}

// ---------- safety semantics ----------

#[test]
fn safety_execution_matrix() {
    assert!(SafetyClass::Safe.executable_now());
    assert!(SafetyClass::Confirmed.executable_now());
    assert!(!SafetyClass::NeedsConfirmation.executable_now());
    assert!(!SafetyClass::Blocked.executable_now());
}

#[test]
fn guide_mode_allows_only_overlay_actions() {
    assert!(Action::Highlight { rect: ImageRect { x: 0, y: 0, w: 1, h: 1 } }.is_overlay_only());
    assert!(Action::PointAt { x: 0, y: 0 }.is_overlay_only());
    assert!(!Action::Click { x: 0, y: 0, button: ClickButton::Left, clicks: 1 }.is_overlay_only());
    assert!(!Action::TypeText { text: "x".into(), pos: None }.is_overlay_only());
}

#[test]
fn uia_node_counts_recursively() {
    let tree = UiaNode {
        name: "root".into(),
        role: "window".into(),
        rect: ImageRect { x: 0, y: 0, w: 1, h: 1 },
        value: None,
        focused: None,
        disabled: None,
        children: Some(vec![
            UiaNode {
                name: "a".into(),
                role: "button".into(),
                rect: ImageRect { x: 0, y: 0, w: 1, h: 1 },
                value: None,
                focused: None,
                disabled: None,
                children: Some(vec![UiaNode {
                    name: "b".into(),
                    role: "text".into(),
                    rect: ImageRect { x: 0, y: 0, w: 1, h: 1 },
                    value: None,
                    focused: None,
                    disabled: None,
                    children: None,
                }]),
            },
            UiaNode {
                name: "c".into(),
                role: "button".into(),
                rect: ImageRect { x: 0, y: 0, w: 1, h: 1 },
                value: None,
                focused: None,
                disabled: None,
                children: None,
            },
        ]),
    };
    assert_eq!(tree.count(), 4);
}
