//! Message envelope: `{v, type, id, reply_to?, ts, payload}`.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::payload::Payload;
/// Protocol major version. Incompatible changes add a new schema file.
pub const PROTOCOL_VERSION: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MsgType {
    Hello,
    AudioChunk,
    Transcript,
    Frame,
    ActionRequest,
    ActionResult,
    PlanUpdate,
    ConfirmRequest,
    ConfirmResponse,
    Status,
    Error,
    Stop,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Envelope {
    /// Protocol major version; must be 1.
    pub v: u8,
    pub msg_type: MsgType,
    /// uuid4, lowercase, unique per message.
    pub id: Uuid,
    /// Id of the message this one answers, if any.
    pub reply_to: Option<Uuid>,
    /// RFC 3339 UTC timestamp.
    pub ts: String,
    pub payload: Payload,
}

impl Serialize for Envelope {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("Envelope", 6)?;
        st.serialize_field("v", &self.v)?;
        st.serialize_field("type", &self.msg_type)?;
        st.serialize_field("id", &self.id)?;
        if let Some(reply_to) = &self.reply_to {
            st.serialize_field("reply_to", reply_to)?;
        }
        st.serialize_field("ts", &self.ts)?;
        st.serialize_field("payload", &self.payload.to_value())?;
        st.end()
    }
}

impl<'de> Deserialize<'de> for Envelope {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            v: u8,
            #[serde(rename = "type")]
            msg_type: MsgType,
            id: Uuid,
            #[serde(default)]
            reply_to: Option<Uuid>,
            ts: String,
            payload: serde_json::Value,
        }
        let raw = Raw::deserialize(d)?;
        let payload = Payload::from_value(raw.msg_type, raw.payload)
            .map_err(serde::de::Error::custom)?;
        Ok(Envelope {
            v: raw.v,
            msg_type: raw.msg_type,
            id: raw.id,
            reply_to: raw.reply_to,
            ts: raw.ts,
            payload,
        })
    }
}

impl Envelope {
    /// Build an envelope with a fresh id and the current UTC timestamp.
    pub fn new(msg_type: MsgType, payload: Payload) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            msg_type,
            id: Uuid::new_v4(),
            reply_to: None,
            ts: now_ts(),
            payload,
        }
    }

    /// Same, but marked as answering `reply_to`.
    pub fn reply(msg_type: MsgType, payload: Payload, reply_to: Uuid) -> Self {
        Self {
            reply_to: Some(reply_to),
            ..Self::new(msg_type, payload)
        }
    }
}

/// RFC 3339 UTC timestamp with millisecond precision, e.g.
/// `2026-12-17T00:00:00.000Z`.
pub fn now_ts() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    format_ts(now.as_secs(), now.subsec_millis())
}

/// Format unix seconds + millis as an RFC 3339 UTC timestamp.
pub fn format_ts(secs: u64, millis: u32) -> String {
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let (y, mo, d) = civil_from_days(days as i64);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}.{millis:03}Z")
}

/// Days since 1970-01-01 -> (year, month, day). Howard Hinnant's algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    #[error("message is not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported protocol version: {0}")]
    Version(u8),
    #[error("schema violation: {0}")]
    Schema(String),
}

impl Envelope {
    /// Parse + check version + validate against the embedded schema.
    /// This is the strict entry point used by the client's receive loop.
    pub fn parse_strict(raw: &str) -> Result<Envelope, ProtocolError> {
        let value: serde_json::Value =
            serde_json::from_str(raw).map_err(ProtocolError::from)?;
        if let Some(v) = value.get("v").and_then(|v| v.as_u64()) {
            if v != PROTOCOL_VERSION as u64 {
                return Err(ProtocolError::Version(v as u8));
            }
        }
        crate::validate_against_schema(&value).map_err(ProtocolError::Schema)?;
        let env: Envelope = serde_json::from_value(value).map_err(ProtocolError::from)?;
        if env.v != PROTOCOL_VERSION {
            return Err(ProtocolError::Version(env.v));
        }
        Ok(env)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ts_format_is_rfc3339() {
        // 2026-12-17T00:00:00.000Z == 1797465600 unix seconds
        let ts = format_ts(1_797_465_600, 0);
        assert_eq!(ts, "2026-12-17T00:00:00.000Z");
    }

    #[test]
    fn ts_handles_leap_day() {
        // 2024-02-29T12:00:00Z == 1709208000
        let ts = format_ts(1_709_208_000, 500);
        assert_eq!(ts, "2024-02-29T12:00:00.500Z");
    }

    #[test]
    fn now_ts_ends_with_z() {
        assert!(now_ts().ends_with('Z'));
    }
}
