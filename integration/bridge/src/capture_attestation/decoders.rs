//! Built-in record decoders for the five capture streams.
//!
//! These wire the same strict readers the recorders' recovery paths use into
//! the offline verifier. Every artifact under a recorder directory is decoded
//! with the reader for that recorder's format; a stream that carries a
//! session id is bound per record to the authenticated `CHILD_FINAL` session.
//!
//! Session binding per stream:
//!
//! * `native_events` — session id in the signed-off stream header; checked.
//! * `outcomes` — `session_id` per record; checked.
//! * `transitions` — `session_id` per record; checked.
//! * `transition_links` — `session_id` per record; checked.
//! * `observations` — no session id anywhere in the stream. Binding is
//!   artifact-level only: the exact path, size and SHA-256 recorded in the
//!   authenticated `CHILD_FINAL` inventory. Record-level binding does not
//!   exist for this format and is documented as a limitation, not assumed.
//!
//! An unknown recorder directory or bytes that fail their format's checks is
//! a `Schema` rejection, never a silent pass.

use crate::capture_attestation::messages::SessionId;
use crate::capture_attestation::{ProtoError, ReasonCode};
use crate::{
    native_event_stream, outcome_record, route_sequence, transition_link_record, transition_record,
};

/// What decoding one artifact established.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamDecode {
    /// Every record carried the authenticated session id.
    Bound(u64),
    /// The stream carries no session id. The record count is bound to the
    /// session only through the authenticated artifact inventory.
    Unbound(u64),
}

impl StreamDecode {
    /// The decoded record count, regardless of binding strength.
    pub fn count(self) -> u64 {
        match self {
            StreamDecode::Bound(count) | StreamDecode::Unbound(count) => count,
        }
    }
}

/// The verifier's built-in decoders: real format readers, wired to the
/// authenticated session. Used by the `c01-capture-verify` CLI.
pub struct BuiltInDecoders;

impl crate::capture_attestation::verify::RecordCounter for BuiltInDecoders {
    fn count_records(
        &self,
        path: &str,
        bytes: &[u8],
        session_id: &SessionId,
    ) -> Option<Result<u64, ProtoError>> {
        Some(decode_stream(path, bytes, session_id).map(|decoded| decoded.count()))
    }
}

/// Decodes one artifact with the built-in reader for its recorder directory.
///
/// The recorder directory is taken from the artifact path's first segment and
/// must be one of `RECORDER_IDS`. The decoder then re-validates the bytes
/// against that stream's real format (magic, lengths, checksums, chronology),
/// so a path that promises one format while carrying another is rejected.
pub fn decode_stream(
    path: &str,
    bytes: &[u8],
    session_id: &SessionId,
) -> Result<StreamDecode, ProtoError> {
    let directory = path.split('/').next().unwrap_or_default();
    let bad = |detail: String| ProtoError::new(ReasonCode::Schema, format!("{path}: {detail}"));
    match directory {
        "native_events" => {
            let (session, records) = native_event_stream::decode_file(bytes)
                .map_err(|error| bad(format!("native event stream rejected: {error}")))?;
            if session != *session_id {
                return Err(ProtoError::new(
                    ReasonCode::SessionMismatch,
                    format!(
                        "{path}: stream header session {} does not match the authenticated session",
                        crate::capture_attestation::codec::encode_hex(&session)
                    ),
                ));
            }
            Ok(StreamDecode::Bound(records.len() as u64))
        }
        "observations" => {
            let (records, _checksum) = route_sequence::read_sequence(&mut &bytes[..])
                .map_err(|error| bad(format!("observation stream rejected: {error}")))?;
            Ok(StreamDecode::Unbound(records.len() as u64))
        }
        "outcomes" => {
            let (_header, events) = outcome_record::decode_chunk(bytes)
                .map_err(|error| bad(format!("outcome chunk rejected: {error}")))?;
            check_record_sessions(
                path,
                events.iter().map(|event| &event.session_id),
                session_id,
            )?;
            Ok(StreamDecode::Bound(events.len() as u64))
        }
        "transitions" => {
            let (_header, records) = transition_record::decode_chunk(bytes)
                .map_err(|error| bad(format!("transition chunk rejected: {error}")))?;
            check_record_sessions(
                path,
                records.iter().map(|record| &record.session_id),
                session_id,
            )?;
            Ok(StreamDecode::Bound(records.len() as u64))
        }
        "transition_links" => {
            let (_header, records) = transition_link_record::decode_chunk(bytes)
                .map_err(|error| bad(format!("transition link chunk rejected: {error}")))?;
            check_record_sessions(
                path,
                records.iter().map(|record| &record.session_id),
                session_id,
            )?;
            Ok(StreamDecode::Bound(records.len() as u64))
        }
        other => Err(bad(format!(
            "\"{other}\" is not a recorder directory, so no built-in decoder matches"
        ))),
    }
}

fn check_record_sessions<'a>(
    path: &str,
    records: impl Iterator<Item = &'a SessionId>,
    session_id: &SessionId,
) -> Result<(), ProtoError> {
    for (index, record_session) in records.enumerate() {
        if record_session != session_id {
            return Err(ProtoError::new(
                ReasonCode::SessionMismatch,
                format!(
                    "{path}: record {index} carries session {} but the authenticated session is {}",
                    crate::capture_attestation::codec::encode_hex(record_session),
                    crate::capture_attestation::codec::encode_hex(session_id)
                ),
            ));
        }
    }
    Ok(())
}
