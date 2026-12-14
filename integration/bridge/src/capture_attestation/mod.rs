//! C01 capture attestation protocol v1.
//!
//! Portable protocol core for the specification in
//! `integration/docs/c01-capture-attestation-v1.md`: canonical UTF-8 JSON
//! messages, domain-separated HMAC-SHA256, launcher evidence, and an offline
//! verifier.
//!
//! This module is policy free. It never decides whether a capture is acceptable
//! on its own: [`verify`] classifies one capture directory and reports the
//! reason codes it used. The Windows process, pipe, job-object and DPAPI code
//! lives under [`launcher::windows`] behind `cfg(windows)`; the native recorder
//! handshake is not part of this phase.
//!
//! Trust boundary: local Windows development. Evidence authored by the launcher
//! is trusted because the launcher and host are trusted, never because the
//! evidence authenticates itself. The receipt tag proves that the holder of the
//! receipt key authored those facts under the same trust root. Nothing here is
//! hardware-backed, remote, or universal attestation.

use std::fmt;

pub mod codec;
pub mod decoders;
pub mod envelope;
pub mod evidence;
pub mod frames;
pub mod handshake;
pub mod launcher;
pub mod mac;
pub mod messages;
pub mod recorder_ffi;
pub mod recorder_session;
pub mod verify;

/// Protocol version carried in every message.
pub const PROTOCOL_VERSION: u32 = 1;

/// Recorder identifiers, in canonical sorted order.
pub const RECORDER_IDS: [&str; 5] = [
    "native_events",
    "observations",
    "outcomes",
    "transition_links",
    "transitions",
];

/// File holding the length-prefixed message frames, relative to a capture root.
pub const MESSAGE_LOG_FILE_NAME: &str = "messages-v1.bin";

/// File holding launcher evidence, relative to a capture root.
///
/// Schema v1 carries the facts without a receipt. It still decodes, and it is
/// only read when no v2 document is present.
pub const EVIDENCE_FILE_NAME: &str = "launcher-evidence-v1.json";

/// File holding authenticated launcher evidence, relative to a capture root.
///
/// Preferred over the v1 file: a v2 document is never verified as v1.
pub const EVIDENCE_FILE_NAME_V2: &str = "launcher-evidence-v2.json";

/// One-line description of what the verdict does and does not mean.
pub const TRUST_BOUNDARY_LABEL: &str = "local Windows development; launcher-authored evidence is \
     trusted, not hardware-backed";

/// Lifecycle exactly as the specification lists it. Launcher evidence may report
/// a subsequence of this narration; it may not invent stages.
pub const LIFECYCLE: [&str; 10] = [
    "CREATED",
    "IMAGE_MEASURED",
    "PROCESS_CREATED",
    "START_SENT",
    "READY_AUTHENTICATED",
    "CAPTURING",
    "FLUSH_REQUESTED",
    "PROCESS_EXITED",
    "FINAL_AUTHENTICATED",
    "ARTIFACTS_REHASHED",
];

/// Stable reason codes. Each maps to a `E_*` string that appears in reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReasonCode {
    /// Message bytes are not canonical, or a field is missing, extra, misordered, or mistyped.
    Schema,
    /// A length-prefixed frame is truncated, zero-length, oversized, or has trailing bytes.
    Frame,
    /// Messages are missing, duplicated, or out of order.
    MessageOrder,
    /// An HMAC-SHA256 tag does not match.
    Mac,
    /// Two messages disagree about the session, or a message disagrees with the evidence.
    SessionMismatch,
    /// Challenge mismatch between messages or evidence.
    ChallengeMismatch,
    /// PID mismatch between messages or evidence.
    PidMismatch,
    /// Process creation FILETIME mismatch between messages or evidence.
    ProcessCreationMismatch,
    /// `recorder_set` is not exactly the five required recorders.
    RecorderSet,
    /// READY did not report every recorder initialized.
    RecorderNotInitialized,
    /// An accounting row does not satisfy the specification equations.
    AccountingEquation,
    /// Accounting reports rejects, drops, write errors, partials, or outstanding records.
    AccountingLosses,
    /// FINAL and launcher evidence disagree about the artifact inventory.
    EvidenceMismatch,
    /// An artifact path escapes the capture root or is not a normalized relative path.
    ArtifactPathEscape,
    /// An inventoried artifact does not exist.
    ArtifactMissing,
    /// An artifact's size does not match the inventory.
    ArtifactSize,
    /// An artifact's SHA-256 does not match the inventory.
    ArtifactHash,
    /// The capture has no launcher evidence.
    EvidenceMissing,
    /// Launcher evidence is not canonical, or is not the v1 evidence it claims to be.
    EvidenceSchema,
    /// Process exit facts are missing or contradict the capture window.
    ReceiptMismatch,
    /// The receipt MAC over the canonical v2 evidence body does not match.
    ReceiptMac,
    /// FILETIME values are not monotonically ordered.
    TimestampOrder,
    /// Executable hashes differ before and after launch, or differ from the expected candidate.
    ExecutableMismatch,
    /// No key unprotector is available for the envelope scheme in this build.
    KeyUnprotectUnavailable,
    /// The key envelope could not be unprotected.
    KeyUnprotect,
    /// No record decoder exists for an artifact, so persisted counts cannot be checked.
    PersistedCountUnverified,
    /// Decoded record counts disagree with the accounting row.
    PersistedCountMismatch,
    /// FINAL did not report a completed shutdown.
    ShutdownIncomplete,
    /// A file could not be read.
    Io,
    /// Launcher evidence narrates a lifecycle stage that is not in the protocol.
    LifecycleNarration,
}

impl ReasonCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Schema => "E_SCHEMA",
            Self::Frame => "E_FRAME",
            Self::MessageOrder => "E_MESSAGE_ORDER",
            Self::Mac => "E_MAC",
            Self::SessionMismatch => "E_SESSION_MISMATCH",
            Self::ChallengeMismatch => "E_CHALLENGE_MISMATCH",
            Self::PidMismatch => "E_PID_MISMATCH",
            Self::ProcessCreationMismatch => "E_PROCESS_CREATION_MISMATCH",
            Self::RecorderSet => "E_RECORDER_SET",
            Self::RecorderNotInitialized => "E_RECORDER_NOT_INITIALIZED",
            Self::AccountingEquation => "E_ACCOUNTING_EQUATION",
            Self::AccountingLosses => "E_ACCOUNTING_LOSSES",
            Self::EvidenceMismatch => "E_EVIDENCE_MISMATCH",
            Self::ArtifactPathEscape => "E_ARTIFACT_PATH_ESCAPE",
            Self::ArtifactMissing => "E_ARTIFACT_MISSING",
            Self::ArtifactSize => "E_ARTIFACT_SIZE",
            Self::ArtifactHash => "E_ARTIFACT_HASH_MISMATCH",
            Self::EvidenceMissing => "E_EVIDENCE_MISSING",
            Self::EvidenceSchema => "E_EVIDENCE_SCHEMA",
            Self::ReceiptMismatch => "E_RECEIPT_MISMATCH",
            Self::ReceiptMac => "E_RECEIPT_MAC",
            Self::TimestampOrder => "E_TIMESTAMP_ORDER",
            Self::ExecutableMismatch => "E_EXECUTABLE_MISMATCH",
            Self::KeyUnprotectUnavailable => "E_KEY_UNPROTECT_UNAVAILABLE",
            Self::KeyUnprotect => "E_KEY_UNPROTECT",
            Self::PersistedCountUnverified => "E_PERSISTED_COUNT_UNVERIFIED",
            Self::PersistedCountMismatch => "E_PERSISTED_COUNT_MISMATCH",
            Self::ShutdownIncomplete => "E_SHUTDOWN_INCOMPLETE",
            Self::Io => "E_IO",
            Self::LifecycleNarration => "E_LIFECYCLE_NARRATION",
        }
    }
}

/// A protocol failure: a stable reason code plus a human-readable detail.
///
/// Errors never carry the HMAC key or derived key material.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtoError {
    code: ReasonCode,
    detail: String,
}

impl ProtoError {
    pub fn new(code: ReasonCode, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }

    pub fn code(&self) -> ReasonCode {
        self.code
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for ProtoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.detail)
    }
}

impl std::error::Error for ProtoError {}

pub(crate) fn fail<T>(code: ReasonCode, detail: impl Into<String>) -> Result<T, ProtoError> {
    Err(ProtoError::new(code, detail))
}
