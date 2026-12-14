//! Child-side recorder session (Phase 2B).
//!
//! This is the state machine the real game recorder runs in place of the
//! deterministic test child: it receives the session grant and `START` on the
//! inherited pipe, verifies the tag with the granted key, reports readiness with
//! `READY`, waits for the shutdown request while the game runs, and closes the
//! session with an authenticated `CHILD_FINAL` carrying real accounting rows and
//! real artifact hashes.
//!
//! The transport is abstracted by [`ChildLink`] so the state machine and its
//! protocol behaviour are tested on every host; the Windows pipe link lives in
//! the launcher's `windows` module and the FFI that the native game calls is
//! exported from the crate root. No vector is frozen here: the three frozen
//! protocol vectors stay owned by their existing tests, and every field this
//! module emits is computed from caller-supplied facts.

use std::path::PathBuf;

use crate::capture_attestation::handshake::SessionGrant;
use crate::capture_attestation::mac;
use crate::capture_attestation::mac::KEY_BYTES;
use crate::capture_attestation::messages::Hash;
use crate::capture_attestation::messages::{
    self, Accounting, Artifact, Body, ChildFinal, Ready, SessionId, Start,
};
use crate::capture_attestation::{ProtoError, RECORDER_IDS, ReasonCode, fail};

/// The child side of the inherited pipes, in protocol order.
pub trait ChildLink {
    /// Sends one frame payload.
    fn send(&mut self, payload: &[u8]) -> Result<(), ProtoError>;
    /// Blocks until one frame payload arrives.
    fn recv(&mut self) -> Result<Vec<u8>, ProtoError>;
    /// Returns the next frame payload without blocking, or `None` if the
    /// launcher has not sent one yet.
    fn try_recv(&mut self) -> Result<Option<Vec<u8>>, ProtoError>;
}

/// Facts only the recorder process knows about itself.
#[derive(Clone, Debug)]
pub struct RecorderIdentity {
    pub pid: u32,
    pub process_creation_filetime: u64,
    /// Hash of the recorder build the running game was produced from.
    pub recorder_build_id: Hash,
    /// Recorder identifiers this build actually initialized, sorted.
    pub recorder_set: Vec<String>,
}

/// Facts only the recorder process knows when the session closes.
#[derive(Clone, Debug, Default)]
pub struct SessionFacts {
    /// Windows FILETIME of the moment capture started.
    pub capture_start_filetime: u64,
    /// Windows FILETIME of the moment the shutdown request was accepted.
    pub capture_end_filetime: u64,
    /// One row per recorder in `recorder_set`, in canonical order.
    pub accounting: Vec<Accounting>,
    /// Artifacts this child persisted, with measured sizes and hashes.
    pub artifacts: Vec<Artifact>,
}

/// What the game loop should do next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Poll {
    /// The launcher has not asked for shutdown; keep recording.
    Running,
    /// The authenticated shutdown request arrived; stop recording and call
    /// `finish`.
    Shutdown,
}

/// One child-side session, from grant to `CHILD_FINAL`.
pub struct RecorderSession<L: ChildLink> {
    link: L,
    session_id: SessionId,
    challenge: Hash,
    session_key: [u8; KEY_BYTES],
    capture_root: PathBuf,
    identity: RecorderIdentity,
    closed: bool,
}

impl<L: ChildLink> RecorderSession<L> {
    /// Runs the inbound half of the handshake: reads the grant and `START`,
    /// verifies the tag with the granted key, and sends `READY`.
    pub fn begin(mut link: L, identity: RecorderIdentity) -> Result<Self, ProtoError> {
        let grant = SessionGrant::decode_payload(&link.recv()?)?;
        let start_frame = link.recv()?;
        let decoded = messages::decode_message(&start_frame)?;
        if decoded.body.session_id() != grant.session_id {
            return fail(
                ReasonCode::Schema,
                "START.session_id does not match the session grant",
            );
        }
        mac::verify(
            &grant.session_key,
            mac::DOMAIN_START,
            decoded.body_bytes.as_bytes(),
            &decoded.mac,
        )?;
        let start = match decoded.body {
            Body::Start(start) => start,
            other => {
                return fail(
                    ReasonCode::Schema,
                    format!("expected START, found {}", other.type_name()),
                );
            }
        };
        validate_recorder_set(&identity.recorder_set)?;
        let mut session = Self {
            session_id: grant.session_id,
            challenge: start.challenge,
            session_key: grant.session_key,
            capture_root: PathBuf::from(&grant.capture_root),
            identity,
            link,
            closed: false,
        };
        session.send_ready()?;
        Ok(session)
    }

    /// The authenticated session id, for binding artifacts and keys.
    pub fn session_id(&self) -> SessionId {
        self.session_id
    }

    /// The challenge the launcher chose, echoed in `READY` and `CHILD_FINAL`.
    pub fn challenge(&self) -> Hash {
        self.challenge
    }

    /// The capture root the grant named; artifacts must be written under it.
    pub fn capture_root(&self) -> &std::path::Path {
        &self.capture_root
    }

    /// The granted session key. Callers use it to protect their own envelopes;
    /// it never leaves the process.
    pub fn session_key(&self) -> &[u8; KEY_BYTES] {
        &self.session_key
    }

    /// The underlying link, for tests and for a host that must poll the
    /// transport directly.
    pub fn link_mut(&mut self) -> &mut L {
        &mut self.link
    }

    /// Non-blocking check for the shutdown request.
    pub fn poll(&mut self) -> Result<Poll, ProtoError> {
        if self.closed {
            return fail(ReasonCode::Schema, "the session is already closed");
        }
        match self.link.try_recv()? {
            None => Ok(Poll::Running),
            Some(payload) => {
                crate::capture_attestation::handshake::decode_shutdown_request(&payload)?;
                Ok(Poll::Shutdown)
            }
        }
    }

    /// Blocking wait for the shutdown request, for recorders that stop the game
    /// first and drain the protocol afterwards.
    pub fn wait_for_shutdown(&mut self) -> Result<(), ProtoError> {
        if self.closed {
            return fail(ReasonCode::Schema, "the session is already closed");
        }
        let payload = self.link.recv()?;
        crate::capture_attestation::handshake::decode_shutdown_request(&payload)
    }

    /// Sends the authenticated `CHILD_FINAL` and marks the session closed. The
    /// accounting rows and artifacts are the caller's measured facts; the
    /// verifier recomputes every hash, so a wrong row fails verification.
    pub fn finish(mut self, facts: SessionFacts) -> Result<(), ProtoError> {
        if self.closed {
            return fail(ReasonCode::Schema, "the session is already closed");
        }
        if facts.accounting.len() != self.identity.recorder_set.len() {
            return fail(
                ReasonCode::Schema,
                format!(
                    "accounting has {} rows for {} recorders",
                    facts.accounting.len(),
                    self.identity.recorder_set.len()
                ),
            );
        }
        for (row, recorder_id) in facts.accounting.iter().zip(&self.identity.recorder_set) {
            if row.recorder_id != *recorder_id {
                return fail(
                    ReasonCode::Schema,
                    format!(
                        "accounting row {} is not for \"{recorder_id}\"",
                        row.recorder_id
                    ),
                );
            }
            if !row.accepted_is_fully_accounted() {
                return fail(
                    ReasonCode::Schema,
                    format!(
                        "accounting row \"{}\" does not fully account for its accepted records",
                        row.recorder_id
                    ),
                );
            }
            if !row.enqueued_is_fully_accounted() {
                return fail(
                    ReasonCode::Schema,
                    format!(
                        "accounting row \"{}\" does not fully account for its enqueued records",
                        row.recorder_id
                    ),
                );
            }
        }
        let final_message = ChildFinal {
            session_id: self.session_id,
            challenge: self.challenge,
            pid: self.identity.pid,
            process_creation_filetime: self.identity.process_creation_filetime,
            capture_start_filetime: facts.capture_start_filetime,
            capture_end_filetime: facts.capture_end_filetime,
            recorder_set: self.identity.recorder_set.clone(),
            accounting: facts.accounting,
            shutdown_complete: true,
            artifacts: facts.artifacts,
        };
        let signed = messages::sign_body(&self.session_key, &Body::ChildFinal(final_message))?;
        self.link.send(&signed)?;
        self.closed = true;
        Ok(())
    }

    fn send_ready(&mut self) -> Result<(), ProtoError> {
        let ready = Ready {
            session_id: self.session_id,
            challenge: self.challenge,
            pid: self.identity.pid,
            process_creation_filetime: self.identity.process_creation_filetime,
            recorder_set: self.identity.recorder_set.clone(),
            initialized: true,
            recorder_build_id: self.identity.recorder_build_id,
        };
        let signed = messages::sign_body(&self.session_key, &Body::Ready(ready))?;
        self.link.send(&signed)
    }
}

/// Recorder sets must be non-empty, sorted, deduplicated and known.
fn validate_recorder_set(recorder_set: &[String]) -> Result<(), ProtoError> {
    if recorder_set.is_empty() {
        return fail(ReasonCode::Schema, "the recorder set is empty");
    }
    let mut sorted: Vec<&str> = recorder_set.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    sorted.dedup();
    if sorted != recorder_set.iter().map(String::as_str).collect::<Vec<_>>() {
        return fail(
            ReasonCode::Schema,
            "the recorder set is not sorted, or repeats a recorder",
        );
    }
    for id in sorted {
        if !RECORDER_IDS.contains(&id) {
            return fail(
                ReasonCode::Schema,
                format!("\"{id}\" is not a known recorder identifier"),
            );
        }
    }
    Ok(())
}

/// Decodes a `START` body, for launcher-side tests.
pub fn decode_start(bytes: &[u8]) -> Result<Start, ProtoError> {
    match messages::decode_message(bytes)?.body {
        Body::Start(start) => Ok(start),
        other => fail(
            ReasonCode::Schema,
            format!("expected START, found {}", other.type_name()),
        ),
    }
}
