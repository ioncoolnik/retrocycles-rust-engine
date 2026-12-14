//! Length-prefixed message frames.
//!
//! Every protocol message travels as a 32-bit little-endian byte count followed
//! by that many bytes of canonical JSON. A frame carries no content length of its
//! own beyond the prefix; an empty frame, a frame above 64 KiB, a truncated frame,
//! or trailing bytes that do not form a frame are all protocol errors.

use crate::capture_attestation::{ProtoError, ReasonCode, fail};

/// Largest payload a single frame may carry.
pub const MAX_FRAME_BYTES: usize = 64 * 1024;

/// Bytes in the length prefix.
pub const LENGTH_PREFIX_BYTES: usize = 4;

/// Wraps a payload in a length prefix.
pub fn encode_frame(payload: &[u8]) -> Result<Vec<u8>, ProtoError> {
    if payload.is_empty() {
        return fail(ReasonCode::Frame, "empty frames are not allowed");
    }
    if payload.len() > MAX_FRAME_BYTES {
        return fail(
            ReasonCode::Frame,
            format!(
                "frame payload is {} bytes; the limit is {MAX_FRAME_BYTES}",
                payload.len()
            ),
        );
    }
    let mut out = Vec::with_capacity(LENGTH_PREFIX_BYTES + payload.len());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

/// Splits a message log into frame payloads. Borrows from `bytes`.
pub fn decode_frames(bytes: &[u8]) -> Result<Vec<&[u8]>, ProtoError> {
    let mut frames = Vec::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        if bytes.len() - pos < LENGTH_PREFIX_BYTES {
            return fail(
                ReasonCode::Frame,
                format!(
                    "truncated length prefix at offset {pos}: {} bytes remain",
                    bytes.len() - pos
                ),
            );
        }
        let mut prefix = [0u8; LENGTH_PREFIX_BYTES];
        prefix.copy_from_slice(&bytes[pos..pos + LENGTH_PREFIX_BYTES]);
        let length = u32::from_le_bytes(prefix) as usize;
        pos += LENGTH_PREFIX_BYTES;
        if length == 0 {
            return fail(
                ReasonCode::Frame,
                format!("zero-length frame at offset {}", pos - LENGTH_PREFIX_BYTES),
            );
        }
        if length > MAX_FRAME_BYTES {
            return fail(
                ReasonCode::Frame,
                format!("frame of {length} bytes exceeds the {MAX_FRAME_BYTES}-byte limit"),
            );
        }
        if bytes.len() - pos < length {
            return fail(
                ReasonCode::Frame,
                format!(
                    "truncated frame payload: declared {length} bytes, {} available",
                    bytes.len() - pos
                ),
            );
        }
        frames.push(&bytes[pos..pos + length]);
        pos += length;
    }
    Ok(frames)
}
