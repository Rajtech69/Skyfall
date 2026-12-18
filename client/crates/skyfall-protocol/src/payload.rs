//! Typed payloads for all 12 message types, mirroring the JSON schema.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::action::{Action, SizePx, VirtualPoint};
use crate::envelope::MsgType;
use crate::uia::UiaNode;

// ---------- small shared enums ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Guide,
    Act,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Uia,
    Voice,
    MultiMonitor,
    Tts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageFormat {
    Png,
    Jpeg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskCategory {
    #[serde(rename = "none")]
    NoneRisk,
    SendMessage,
    Payment,
    DeleteData,
    InstallSoftware,
    SystemSettings,
    SecuritySettings,
    Password,
    Terminal,
    FileWrite,
    BrowserNavigation,
    Uac,
    Other,
}
// The schema's enum value for the first variant is "none".
// (serde will emit "none_risk"; fix via rename.)
// NOTE: handled below by a manual impl-free rename attribute.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetyClass {
    Safe,
    NeedsConfirmation,
    Confirmed,
    Blocked,
}

impl SafetyClass {
    /// May the client execute this action right now?
    /// `needs_confirmation` must have been turned into `confirmed` first.
    pub fn executable_now(&self) -> bool {
        matches!(self, SafetyClass::Safe | SafetyClass::Confirmed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusState {
    Idle,
    Listening,
    Transcribing,
    Thinking,
    Acting,
    WaitingConfirm,
    Done,
    Stopped,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    UserStop,
    KillSwitch,
    MaxSteps,
    TaskTimeout,
    StepTimeout,
    NoChange,
    TaskDone,
    Error,
    SessionEnd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfirmDecision {
    Approve,
    Deny,
    AbortTask,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    AuthFailed,
    SchemaViolation,
    Unsupported,
    ProviderError,
    RateLimited,
    Timeout,
    CaptureFailed,
    InputFailed,
    UiaFailed,
    SttFailed,
    TtsFailed,
    TaskLimit,
    NoChange,
    Internal,
    Closing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionErrorCode {
    StaleFrame,
    GuideMode,
    BlockedByGate,
    Unsupported,
    OutsideFrame,
    InputFailed,
    UiaFailed,
    Cancelled,
    Internal,
}

// ---------- hello ----------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppInfo {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Display {
    pub id: String,
    pub origin: VirtualPoint,
    pub size_px: SizePx,
    pub scale: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelloClient {
    pub token: String,
    pub client: AppInfo,
    pub mode: Mode,
    pub displays: Vec<Display>,
    pub capabilities: Vec<Capability>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub max_steps: u32,
    pub step_timeout_ms: u64,
    pub task_timeout_ms: u64,
    pub unchanged_frames_limit: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderInfo {
    pub name: String,
    pub model: String,
    pub vision: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelloBrain {
    pub brain: AppInfo,
    pub session_id: Uuid,
    pub limits: Limits,
    pub provider: ProviderInfo,
}

/// hello is the only payload with two shapes, distinguished by `role`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum Hello {
    Client(HelloClient),
    Brain(HelloBrain),
}

// ---------- media ----------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioFormat {
    pub codec: String,
    pub rate: u32,
    pub channels: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioChunk {
    pub seq: u64,
    #[serde(rename = "final")]
    pub is_final: bool,
    pub data_b64: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub format: Option<AudioFormat>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transcript {
    pub text: String,
    pub is_final: bool,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub confidence: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameImage {
    pub format: ImageFormat,
    pub width_px: u32,
    pub height_px: u32,
    pub data_b64: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub frame_id: Uuid,
    /// Virtual-screen px of the captured region's top-left.
    pub origin: VirtualPoint,
    /// Real captured size before downscaling.
    pub size_px: SizePx,
    /// DPI scale of the captured region.
    pub scale: f64,
    pub image: FrameImage,
    /// Real cursor position in virtual-screen px, if known.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub cursor: Option<VirtualPoint>,
    /// Compact UIA tree of the focused window (untrusted data).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub uia: Option<UiaNode>,
}

// ---------- actions ----------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SafetyInfo {
    pub class: SafetyClass,
    pub category: RiskCategory,
    #[serde(default)]
    pub rule_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionRequest {
    /// Frame the action was decided from; client rejects mismatches.
    pub frame_id: Uuid,
    pub action: Action,
    pub explanation: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub say: Option<String>,
    pub safety: SafetyInfo,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionError {
    pub code: ActionErrorCode,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionResult {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub error: Option<ActionError>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub screen_changed: Option<bool>,
}

// ---------- plan / confirm ----------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanStep {
    pub id: String,
    pub title: String,
    pub status: String, // pending | active | done | failed | skipped
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanUpdate {
    pub steps: Vec<PlanStep>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub summary: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfirmRequest {
    pub confirm_id: Uuid,
    pub action: Action,
    pub risk_category: RiskCategory,
    pub reason: String,
    pub timeout_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub say: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfirmResponse {
    pub confirm_id: Uuid,
    pub decision: ConfirmDecision,
}

// ---------- status / error / stop ----------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepProgress {
    pub step: u32,
    pub max_steps: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusStatePayload {
    pub state: StatusState,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub progress: Option<StepProgress>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsSet {
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub mode: Option<Mode>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub mute_voice: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusSetPayload {
    pub set: SettingsSet,
}

/// status is a oneOf: either the brain's state machine or a settings change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StatusPayload {
    State(StatusStatePayload),
    Set(StatusSetPayload),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ErrorPayload {
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StopPayload {
    pub reason: StopReason,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub say: Option<String>,
}

// ---------- the payload union ----------

#[derive(Debug, Clone, PartialEq)]
pub enum Payload {
    Hello(Hello),
    AudioChunk(AudioChunk),
    Transcript(Transcript),
    Frame(Frame),
    ActionRequest(ActionRequest),
    ActionResult(ActionResult),
    PlanUpdate(PlanUpdate),
    ConfirmRequest(ConfirmRequest),
    ConfirmResponse(ConfirmResponse),
    Status(StatusPayload),
    Error(ErrorPayload),
    Stop(StopPayload),
}

impl Payload {
    pub fn msg_type(&self) -> MsgType {
        match self {
            Payload::Hello(_) => MsgType::Hello,
            Payload::AudioChunk(_) => MsgType::AudioChunk,
            Payload::Transcript(_) => MsgType::Transcript,
            Payload::Frame(_) => MsgType::Frame,
            Payload::ActionRequest(_) => MsgType::ActionRequest,
            Payload::ActionResult(_) => MsgType::ActionResult,
            Payload::PlanUpdate(_) => MsgType::PlanUpdate,
            Payload::ConfirmRequest(_) => MsgType::ConfirmRequest,
            Payload::ConfirmResponse(_) => MsgType::ConfirmResponse,
            Payload::Status(_) => MsgType::Status,
            Payload::Error(_) => MsgType::Error,
            Payload::Stop(_) => MsgType::Stop,
        }
    }

    /// Payload as a JSON value, for manual envelope (de)serialization.
    pub fn to_value(&self) -> serde_json::Value {
        match self {
            Payload::Hello(p) => serde_json::to_value(p),
            Payload::AudioChunk(p) => serde_json::to_value(p),
            Payload::Transcript(p) => serde_json::to_value(p),
            Payload::Frame(p) => serde_json::to_value(p),
            Payload::ActionRequest(p) => serde_json::to_value(p),
            Payload::ActionResult(p) => serde_json::to_value(p),
            Payload::PlanUpdate(p) => serde_json::to_value(p),
            Payload::ConfirmRequest(p) => serde_json::to_value(p),
            Payload::ConfirmResponse(p) => serde_json::to_value(p),
            Payload::Status(p) => serde_json::to_value(p),
            Payload::Error(p) => serde_json::to_value(p),
            Payload::Stop(p) => serde_json::to_value(p),
        }
        .expect("payload types are always serializable")
    }

    /// Decode a payload value according to the envelope's `type`.
    pub fn from_value(msg_type: MsgType, value: serde_json::Value) -> Result<Payload, String> {
        macro_rules! dec {
            ($variant:ident, $ty:ty) => {
                serde_json::from_value::<$ty>(value)
                    .map(Payload::$variant)
                    .map_err(|e| format!("invalid {} payload: {e}", stringify!($ty)))
            };
        }
        match msg_type {
            MsgType::Hello => dec!(Hello, Hello),
            MsgType::AudioChunk => dec!(AudioChunk, AudioChunk),
            MsgType::Transcript => dec!(Transcript, Transcript),
            MsgType::Frame => dec!(Frame, Frame),
            MsgType::ActionRequest => dec!(ActionRequest, ActionRequest),
            MsgType::ActionResult => dec!(ActionResult, ActionResult),
            MsgType::PlanUpdate => dec!(PlanUpdate, PlanUpdate),
            MsgType::ConfirmRequest => dec!(ConfirmRequest, ConfirmRequest),
            MsgType::ConfirmResponse => dec!(ConfirmResponse, ConfirmResponse),
            MsgType::Status => dec!(Status, StatusPayload),
            MsgType::Error => dec!(Error, ErrorPayload),
            MsgType::Stop => dec!(Stop, StopPayload),
        }
    }
}

// Re-export geometry used in payloads so callers import one module.
pub use crate::action::ImageRect as PayloadRect;
