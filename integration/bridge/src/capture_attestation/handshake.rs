//! Launcher-to-child control frames.
//!
//! Two control frames travel over the inherited pipe and are never written to
//! the message log: the session grant, sent before `START`, and the shutdown
//! request, sent after `READY`. The grant carries the session id, the capture
//! root, and the raw session key; the key therefore never appears in argv, the
//! environment, or on disk.
//!
//! Control frames are not MACed. They are protected by the pipe itself: the
//! launcher creates one child and inherits the write end to exactly that child,
//! and any tampering that matters (a changed key, session id or capture root)
//! makes the three authenticated messages fail their tags.

use crate::capture_attestation::codec::{
    self, Fields, Json, decode_hex, expect_str, expect_u32, to_canonical,
};
use crate::capture_attestation::frames;
use crate::capture_attestation::mac::KEY_BYTES;
use crate::capture_attestation::messages::SessionId;
use crate::capture_attestation::{PROTOCOL_VERSION, ProtoError, ReasonCode, fail};

/// `type` of the session grant frame.
pub const GRANT_TYPE: &str = "SESSION_GRANT";

/// `type` of the shutdown request frame.
pub const SHUTDOWN_TYPE: &str = "SHUTDOWN_REQUEST";

/// Longest capture root a grant will carry.
pub const MAX_CAPTURE_ROOT_BYTES: usize = 1024;

/// Session material handed to one child over the inherited pipe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionGrant {
    pub session_id: SessionId,
    /// Absolute capture root the child writes under.
    pub capture_root: String,
    /// Raw HMAC key for START, READY and CHILD_FINAL.
    pub session_key: [u8; KEY_BYTES],
}

impl SessionGrant {
    /// Canonical payload, without the length prefix.
    pub fn encode_payload(&self) -> Result<Vec<u8>, ProtoError> {
        if self.capture_root.is_empty() {
            return fail(ReasonCode::Schema, "session grant: capture_root is empty");
        }
        if self.capture_root.len() > MAX_CAPTURE_ROOT_BYTES {
            return fail(
                ReasonCode::Schema,
                format!(
                    "session grant: capture_root is {} bytes; the limit is {MAX_CAPTURE_ROOT_BYTES}",
                    self.capture_root.len()
                ),
            );
        }
        let entries = vec![
            (
                "version".to_string(),
                Json::Int(i64::from(PROTOCOL_VERSION)),
            ),
            ("type".to_string(), Json::Str(GRANT_TYPE.to_string())),
            (
                "session_id".to_string(),
                Json::Str(codec::encode_hex(&self.session_id)),
            ),
            (
                "capture_root".to_string(),
                Json::Str(self.capture_root.clone()),
            ),
            (
                "session_key".to_string(),
                Json::Str(codec::encode_hex(&self.session_key)),
            ),
        ];
        to_canonical(&Json::Object(entries)).map(String::into_bytes)
    }

    /// Decodes an unframed payload.
    pub fn decode_payload(bytes: &[u8]) -> Result<Self, ProtoError> {
        let value = codec::parse(bytes)?;
        let reencoded = to_canonical(&value)?;
        if reencoded.as_bytes() != bytes {
            return fail(
                ReasonCode::Schema,
                "session grant is not canonical: re-encoding changed the bytes",
            );
        }
        let mut fields = Fields::new(GRANT_TYPE, &value)?;
        let version = expect_u32(fields.take("version")?, "version")?;
        if version != PROTOCOL_VERSION {
            return fail(
                ReasonCode::Schema,
                format!("session grant: unsupported version {version}"),
            );
        }
        let declared = expect_str(fields.take("type")?, "type")?;
        if declared != GRANT_TYPE {
            return fail(
                ReasonCode::Schema,
                format!("session grant: type field reads \"{declared}\""),
            );
        }
        let session_id = decode_fixed::<16>(&mut fields, "session_id")?;
        let capture_root = expect_str(fields.take("capture_root")?, "capture_root")?.to_string();
        if capture_root.is_empty() || capture_root.len() > MAX_CAPTURE_ROOT_BYTES {
            return fail(
                ReasonCode::Schema,
                format!(
                    "session grant: capture_root is {} bytes; expected 1..={MAX_CAPTURE_ROOT_BYTES}",
                    capture_root.len()
                ),
            );
        }
        let session_key = decode_fixed::<KEY_BYTES>(&mut fields, "session_key")?;
        fields.finish()?;
        Ok(Self {
            session_id,
            capture_root,
            session_key,
        })
    }

    /// Encodes the payload as one length-prefixed frame.
    pub fn encode_frame(&self) -> Result<Vec<u8>, ProtoError> {
        frames::encode_frame(&self.encode_payload()?)
    }

    /// Decodes exactly one frame carrying a grant.
    pub fn decode_frame(bytes: &[u8]) -> Result<Self, ProtoError> {
        let payloads = frames::decode_frames(bytes)?;
        match payloads.as_slice() {
            [payload] => Self::decode_payload(payload),
            other => fail(
                ReasonCode::Frame,
                format!("session grant: expected one frame, found {}", other.len()),
            ),
        }
    }
}

/// Asks the child to flush, finish its artifacts and send `CHILD_FINAL`.
pub fn encode_shutdown_request() -> Result<Vec<u8>, ProtoError> {
    let entries = vec![
        (
            "version".to_string(),
            Json::Int(i64::from(PROTOCOL_VERSION)),
        ),
        ("type".to_string(), Json::Str(SHUTDOWN_TYPE.to_string())),
    ];
    frames::encode_frame(&to_canonical(&Json::Object(entries))?.into_bytes())
}

/// Validates one frame carrying a shutdown request.
pub fn decode_shutdown_request(bytes: &[u8]) -> Result<(), ProtoError> {
    let payloads = frames::decode_frames(bytes)?;
    let payload = match payloads.as_slice() {
        [payload] => *payload,
        other => {
            return fail(
                ReasonCode::Frame,
                format!(
                    "shutdown request: expected one frame, found {}",
                    other.len()
                ),
            );
        }
    };
    let value = codec::parse(payload)?;
    let mut fields = Fields::new(SHUTDOWN_TYPE, &value)?;
    let version = expect_u32(fields.take("version")?, "version")?;
    if version != PROTOCOL_VERSION {
        return fail(
            ReasonCode::Schema,
            format!("shutdown request: unsupported version {version}"),
        );
    }
    let declared = expect_str(fields.take("type")?, "type")?;
    if declared != SHUTDOWN_TYPE {
        return fail(
            ReasonCode::Schema,
            format!("shutdown request: type field reads \"{declared}\""),
        );
    }
    fields.finish()
}

fn decode_fixed<const N: usize>(fields: &mut Fields<'_>, key: &str) -> Result<[u8; N], ProtoError> {
    let text = expect_str(fields.take(key)?, key)?;
    let bytes = decode_hex(text, N, key)?;
    let mut out = [0u8; N];
    out.copy_from_slice(&bytes);
    Ok(out)
}
