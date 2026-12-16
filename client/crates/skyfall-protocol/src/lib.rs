//! Rust types and validation for the Skyfall protocol v1.
//!
//! Mirrors `protocol/skyfall-protocol.v1.json` on the Python side: the same
//! envelope shape, the same 12 message types, the same strictness
//! (`deny_unknown_fields` == `additionalProperties: false`).
//!
//! Every message the Windows client sends or receives is validated here
//! before it is acted on. The JSON schema is embedded at compile time so
//! `validate_against_schema` can never drift from the checked-in contract.

pub mod action;
pub mod envelope;
pub mod payload;
pub mod schema;
pub mod uia;

pub use action::{Action, ClickButton, ImagePoint, ImageRect, SizePx, UiaMethod, VirtualPoint};
pub use envelope::{Envelope, MsgType, ProtocolError};
pub use payload::{
    ActionResult, ConfirmDecision, ConfirmRequest, ConfirmResponse, Display, ErrorPayload,
    Frame, FrameImage, HelloBrain, HelloClient, ImageFormat, Limits, Mode, PlanStep, PlanUpdate,
    ProviderInfo, RiskCategory, SafetyClass, SafetyInfo, StatusPayload, StopReason,
};
pub use uia::UiaNode;

/// The protocol schema, embedded at compile time.
pub const SCHEMA_JSON: &str = include_str!("../../../../protocol/skyfall-protocol.v1.json");

/// Validate a raw JSON value against the embedded protocol schema.
///
/// Used by tests and by the client's debug builds; release builds rely on
/// the typed serde deserialization (which is the same contract, expressed
/// as Rust types).
pub fn validate_against_schema(value: &serde_json::Value) -> Result<(), String> {
    let validator = schema::Validator::from_json(SCHEMA_JSON)?;
    validator
        .validate(value)
        .map_err(|errors| format!("schema violation(s): {}", errors.join("; ")))
}

impl Envelope {
    /// Parse and type-check one wire message.
    pub fn parse(raw: &str) -> Result<Envelope, ProtocolError> {
        serde_json::from_str(raw).map_err(ProtocolError::from)
    }

    /// Serialize for the wire.
    pub fn to_wire(&self) -> Result<String, ProtocolError> {
        serde_json::to_string(self).map_err(ProtocolError::from)
    }
}
