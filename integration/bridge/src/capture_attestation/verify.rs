//! Offline verifier for one capture directory.
//!
//! The verifier reads `messages-v1.bin` and the launcher evidence (v2 receipt
//! preferred, v1 accepted for captures written before receipts existed), checks
//! framing, canonical form, message order, HMAC tags, identity binding, the
//! accounting equations, the launcher receipt, and every artifact's bytes on
//! disk. It never repairs, rewrites, or discards evidence: it reports.
//!
//! Classification is three-valued on purpose:
//!
//! * `VERIFIED` — every check the protocol defines ran and passed.
//! * `INCOMPLETE` — nothing failed, but something could not be checked here
//!   (no key unprotector, no record decoder). Not an acceptance.
//! * `REJECTED` — at least one check failed.
//!
//! Record decoding is built in (`decoders`): a stream whose bytes do not
//! match its recorder's real format is `REJECTED`, and a stream that carries
//! a session id is bound per record to the authenticated session. Observations
//! carry no session id in their format, so they are bound at artifact level
//! only (path, size, SHA-256 in the authenticated `CHILD_FINAL`).

use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::capture_attestation::codec::{Json, encode_hex, to_canonical};
use crate::capture_attestation::envelope::{KeyBinding, KeyUnprotector};
use crate::capture_attestation::evidence::{self, Evidence};
use crate::capture_attestation::frames;
use crate::capture_attestation::mac;
use crate::capture_attestation::messages::{self, Body, ChildFinal, Hash, Ready, SessionId, Start};
use crate::capture_attestation::{
    EVIDENCE_FILE_NAME, EVIDENCE_FILE_NAME_V2, MESSAGE_LOG_FILE_NAME, ProtoError, RECORDER_IDS,
    ReasonCode, TRUST_BOUNDARY_LABEL,
};

/// Outcome of verifying one capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Verified,
    Incomplete,
    Rejected,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Verified => "VERIFIED",
            Self::Incomplete => "INCOMPLETE",
            Self::Rejected => "REJECTED",
        }
    }
}

/// How strong a finding is. `Rejected` outranks `Incomplete`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Incomplete,
    Rejected,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Incomplete => "incomplete",
            Self::Rejected => "rejected",
        }
    }
}

/// One finding, always with a stable reason code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub code: ReasonCode,
    pub severity: Severity,
    pub detail: String,
}

/// Independent record decoder supplied by the caller.
///
/// `session_id` is the authenticated `CHILD_FINAL` session: a decoder may rely
/// on it to bind records to the session. Returning `None` means "no decoder
/// for this artifact", which the verifier reports as `INCOMPLETE`.
///
/// The built-in implementation is `capture_attestation::decoders`, which binds
/// native-events, outcomes, transitions and transition-links per record, and
/// observations only at artifact level (their format carries no session id).
pub trait RecordCounter {
    fn count_records(
        &self,
        path: &str,
        bytes: &[u8],
        session_id: &SessionId,
    ) -> Option<Result<u64, ProtoError>>;
}

/// No record decoders: every count stays unverified.
pub struct NoRecordCounters;

impl RecordCounter for NoRecordCounters {
    fn count_records(
        &self,
        _path: &str,
        _bytes: &[u8],
        _session_id: &SessionId,
    ) -> Option<Result<u64, ProtoError>> {
        None
    }
}

static NO_KEY_UNPROTECTOR: crate::capture_attestation::envelope::NoKeyUnprotector =
    crate::capture_attestation::envelope::NoKeyUnprotector;
static NO_RECORD_COUNTERS: NoRecordCounters = NoRecordCounters;

/// Inputs the caller controls.
pub struct VerifierConfig<'a> {
    /// Recovers the launcher key from the evidence envelope.
    pub key_unprotector: &'a dyn KeyUnprotector,
    /// Independent record counters, if any.
    pub record_counters: &'a dyn RecordCounter,
    /// Rejects a capture whose executable hash differs from this candidate.
    pub expect_executable_sha256: Option<Hash>,
    /// Rejects a capture of a different session (replay guard).
    pub expect_session_id: Option<SessionId>,
}

impl VerifierConfig<'_> {
    /// Portable defaults: no key unprotector, no record counters, no expectations.
    pub fn portable() -> VerifierConfig<'static> {
        VerifierConfig {
            key_unprotector: &NO_KEY_UNPROTECTOR,
            record_counters: &NO_RECORD_COUNTERS,
            expect_executable_sha256: None,
            expect_session_id: None,
        }
    }
}

/// Per-artifact result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtifactCheck {
    pub path: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub records: Option<u64>,
}

/// The verifier's verdict and everything it based it on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub status: Status,
    pub capture_root: String,
    pub session_id: Option<String>,
    pub message_types: Vec<String>,
    pub key_scheme: Option<String>,
    /// Schema of the evidence document that was read: `1`, `2`, or `None` when no
    /// evidence could be read at all.
    ///
    /// A v1 document is verified without a launcher receipt, so a consumer that
    /// needs the launcher-anchored binding must require `2` and a verified
    /// [`Report::receipt`]; anything else is a downgrade.
    pub evidence_schema: Option<u32>,
    /// `"verified"` when the schema v2 receipt tag checked out, `"absent"` for a v1
    /// document, `None` when the receipt could not be checked here.
    pub receipt: Option<String>,
    pub expect_executable_sha256: Option<String>,
    pub artifacts: Vec<ArtifactCheck>,
    pub records_decoded: Option<u64>,
    pub findings: Vec<Finding>,
}

impl Report {
    pub fn rejected(&self) -> bool {
        self.findings
            .iter()
            .any(|finding| finding.severity == Severity::Rejected)
    }

    /// Process exit code: 0 when verified, 1 when rejected, 3 when incomplete.
    pub fn exit_code(&self) -> i32 {
        match self.status {
            Status::Verified => 0,
            Status::Rejected => 1,
            Status::Incomplete => 3,
        }
    }

    /// Single-line machine-readable report.
    pub fn to_json(&self) -> String {
        let mut entries: Vec<(String, Json)> = Vec::new();
        entries.push((
            "status".to_string(),
            Json::Str(self.status.as_str().to_string()),
        ));
        entries.push((
            "trust_boundary".to_string(),
            Json::Str(TRUST_BOUNDARY_LABEL.to_string()),
        ));
        entries.push((
            "capture_root".to_string(),
            Json::Str(self.capture_root.clone()),
        ));
        if let Some(session_id) = &self.session_id {
            entries.push(("session_id".to_string(), Json::Str(session_id.clone())));
        }
        entries.push((
            "messages".to_string(),
            Json::Array(
                self.message_types
                    .iter()
                    .map(|name| Json::Str(name.clone()))
                    .collect(),
            ),
        ));
        if let Some(scheme) = &self.key_scheme {
            entries.push(("key_source".to_string(), Json::Str(scheme.clone())));
        }
        if let Some(schema) = self.evidence_schema {
            entries.push(("evidence_schema".to_string(), Json::Int(i64::from(schema))));
        }
        if let Some(receipt) = &self.receipt {
            entries.push(("receipt".to_string(), Json::Str(receipt.clone())));
        }
        if let Some(expected) = &self.expect_executable_sha256 {
            entries.push((
                "expect_executable_sha256".to_string(),
                Json::Str(expected.clone()),
            ));
        }
        entries.push((
            "artifacts".to_string(),
            Json::Array(
                self.artifacts
                    .iter()
                    .map(|artifact| {
                        let mut fields = vec![
                            ("path".to_string(), Json::Str(artifact.path.clone())),
                            (
                                "size_bytes".to_string(),
                                Json::Int(artifact.size_bytes as i64),
                            ),
                            ("sha256".to_string(), Json::Str(artifact.sha256.clone())),
                        ];
                        if let Some(records) = artifact.records {
                            fields.push(("records".to_string(), Json::Int(records as i64)));
                        }
                        Json::Object(fields)
                    })
                    .collect(),
            ),
        ));
        if let Some(records) = self.records_decoded {
            entries.push(("records_decoded".to_string(), Json::Int(records as i64)));
        }
        entries.push((
            "findings".to_string(),
            Json::Array(
                self.findings
                    .iter()
                    .map(|finding| {
                        Json::Object(vec![
                            (
                                "code".to_string(),
                                Json::Str(finding.code.as_str().to_string()),
                            ),
                            (
                                "severity".to_string(),
                                Json::Str(finding.severity.as_str().to_string()),
                            ),
                            ("detail".to_string(), Json::Str(finding.detail.clone())),
                        ])
                    })
                    .collect(),
            ),
        ));
        to_canonical(&Json::Object(entries)).unwrap_or_else(|_| "{}".to_string())
    }

    /// Human-readable report. Results go to stdout; the CLI prints this.
    pub fn to_human(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("status: {}\n", self.status.as_str()));
        out.push_str(&format!("trust boundary: {TRUST_BOUNDARY_LABEL}\n"));
        out.push_str(&format!("capture: {}\n", self.capture_root));
        match &self.session_id {
            Some(session_id) => out.push_str(&format!("session: {session_id}\n")),
            None => out.push_str("session: unknown\n"),
        }
        out.push_str(&format!(
            "messages: {}\n",
            if self.message_types.is_empty() {
                "none".to_string()
            } else {
                self.message_types.join(" ")
            }
        ));
        out.push_str(&format!(
            "key source: {}\n",
            self.key_scheme.as_deref().unwrap_or("none")
        ));
        match self.evidence_schema {
            Some(schema) => out.push_str(&format!("evidence schema: v{schema}\n")),
            None => out.push_str("evidence schema: none\n"),
        }
        out.push_str(&format!(
            "launcher receipt: {}\n",
            self.receipt.as_deref().unwrap_or("not checked")
        ));
        let verified = self
            .artifacts
            .iter()
            .filter(|artifact| artifact.records.is_some())
            .count();
        out.push_str(&format!(
            "artifacts: {} inventoried, {verified} with decoded record counts\n",
            self.artifacts.len()
        ));
        match self.records_decoded {
            Some(records) => out.push_str(&format!("records decoded: {records}\n")),
            None => out.push_str("records decoded: unavailable\n"),
        }
        if let Some(expected) = &self.expect_executable_sha256 {
            out.push_str(&format!("expected executable: {expected}\n"));
        }
        if self.findings.is_empty() {
            out.push_str("findings: none\n");
            return out;
        }
        out.push_str(&format!("findings: {}\n", self.findings.len()));
        for finding in &self.findings {
            out.push_str(&format!(
                "  {} [{}] {}\n",
                finding.code.as_str(),
                finding.severity.as_str(),
                finding.detail
            ));
        }
        out
    }
}

struct Checker<'a> {
    root: &'a Path,
    config: &'a VerifierConfig<'a>,
    findings: Vec<Finding>,
}

impl Checker<'_> {
    fn reject(&mut self, error: ProtoError) {
        self.findings.push(Finding {
            code: error.code(),
            severity: Severity::Rejected,
            detail: error.detail().to_string(),
        });
    }

    fn reject_code(&mut self, code: ReasonCode, detail: impl Into<String>) {
        self.findings.push(Finding {
            code,
            severity: Severity::Rejected,
            detail: detail.into(),
        });
    }

    fn incomplete(&mut self, code: ReasonCode, detail: impl Into<String>) {
        self.findings.push(Finding {
            code,
            severity: Severity::Incomplete,
            detail: detail.into(),
        });
    }
}

/// Verifies one capture directory. Never panics on malformed input.
pub fn verify_capture(root: &Path, config: &VerifierConfig<'_>) -> Report {
    let mut checker = Checker {
        root,
        config,
        findings: Vec::new(),
    };
    let mut report = Report {
        status: Status::Incomplete,
        capture_root: root.display().to_string(),
        session_id: None,
        message_types: Vec::new(),
        key_scheme: None,
        evidence_schema: None,
        receipt: None,
        expect_executable_sha256: config
            .expect_executable_sha256
            .map(|hash| encode_hex(&hash)),
        artifacts: Vec::new(),
        records_decoded: None,
        findings: Vec::new(),
    };

    let decoded = read_and_decode_messages(&mut checker, &mut report);
    let evidence = read_evidence(&mut checker, &mut report);

    let Some(decoded) = decoded else {
        report.status = classify(&checker.findings);
        report.findings = checker.findings;
        return report;
    };

    if decoded.len() == 3 {
        let bodies: Vec<Body> = decoded.iter().map(|message| message.body.clone()).collect();
        let (Body::Start(start), Body::Ready(ready), Body::ChildFinal(final_message)) =
            (&bodies[0], &bodies[1], &bodies[2])
        else {
            checker.reject_code(
                ReasonCode::MessageOrder,
                format!(
                    "expected START, READY, CHILD_FINAL in that order; log has {}",
                    report.message_types.join(", ")
                ),
            );
            report.status = classify(&checker.findings);
            report.findings = checker.findings;
            return report;
        };
        report.session_id = Some(encode_hex(&start.session_id));
        check_identity(&mut checker, start, ready, final_message);
        if let Some(evidence) = evidence.as_ref() {
            check_evidence_identity(&mut checker, start, evidence);
            check_lifecycle(&mut checker, evidence);
        }
        check_ready(&mut checker, ready);
        check_child_final(&mut checker, final_message);
        check_timing(&mut checker, start, final_message, evidence.as_ref());
        check_executable(&mut checker, start, evidence.as_ref());
        verify_macs(&mut checker, &mut report, &decoded, evidence.as_ref());
        check_artifact_inventory(&mut checker, &mut report, final_message, evidence.as_ref());
    }

    report.status = classify(&checker.findings);
    report.findings = checker.findings;
    report
}

fn classify(findings: &[Finding]) -> Status {
    if findings
        .iter()
        .any(|finding| finding.severity == Severity::Rejected)
    {
        Status::Rejected
    } else if findings.is_empty() {
        Status::Verified
    } else {
        Status::Incomplete
    }
}

fn read_and_decode_messages(
    checker: &mut Checker<'_>,
    report: &mut Report,
) -> Option<Vec<messages::Decoded>> {
    let path = checker.root.join(MESSAGE_LOG_FILE_NAME);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            checker.incomplete(
                ReasonCode::Io,
                format!("cannot read {}: {error}", path.display()),
            );
            return None;
        }
    };
    let payloads = match frames::decode_frames(&bytes) {
        Ok(payloads) => payloads,
        Err(error) => {
            checker.reject(error);
            return None;
        }
    };
    if payloads.len() != 3 {
        checker.reject_code(
            ReasonCode::MessageOrder,
            format!(
                "expected exactly three frames (START, READY, CHILD_FINAL), found {}",
                payloads.len()
            ),
        );
        if payloads.len() < 3 {
            return None;
        }
    }
    let mut decoded = Vec::with_capacity(payloads.len().min(3));
    for payload in payloads.iter().take(3) {
        match messages::decode_message(payload) {
            Ok(message) => {
                report
                    .message_types
                    .push(message.body.type_name().to_string());
                decoded.push(message);
            }
            Err(error) => {
                checker.reject(error);
                return None;
            }
        }
    }
    Some(decoded)
}

fn read_evidence(checker: &mut Checker<'_>, report: &mut Report) -> Option<Evidence> {
    let path = evidence_path(checker.root);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            checker.incomplete(
                ReasonCode::EvidenceMissing,
                format!("cannot read {}: {error}", path.display()),
            );
            return None;
        }
    };
    match evidence::decode_evidence(&bytes) {
        Ok(evidence) => {
            report.key_scheme = Some(evidence.key_envelope.scheme().to_string());
            report.evidence_schema = Some(evidence.schema_version());
            Some(evidence)
        }
        Err(error) => {
            checker.reject(error);
            None
        }
    }
}

/// Chooses the evidence document: v2 when it exists, otherwise the unchanged v1
/// file.
///
/// A v2 document is never verified as v1: if it exists it is the one that is
/// read, and a schema or receipt failure in it is reported rather than retried
/// against the older file.
fn evidence_path(root: &Path) -> PathBuf {
    let authenticated = root.join(EVIDENCE_FILE_NAME_V2);
    if authenticated.exists() {
        return authenticated;
    }
    root.join(EVIDENCE_FILE_NAME)
}

fn check_identity(
    checker: &mut Checker<'_>,
    start: &Start,
    ready: &Ready,
    final_message: &ChildFinal,
) {
    for (name, matches) in [
        ("READY.session_id", ready.session_id == start.session_id),
        (
            "CHILD_FINAL.session_id",
            final_message.session_id == start.session_id,
        ),
    ] {
        if !matches {
            checker.reject_code(
                ReasonCode::SessionMismatch,
                format!("{name} does not match START.session_id"),
            );
        }
    }
    for (name, matches) in [
        ("READY.challenge", ready.challenge == start.challenge),
        (
            "CHILD_FINAL.challenge",
            final_message.challenge == start.challenge,
        ),
    ] {
        if !matches {
            checker.reject_code(
                ReasonCode::ChallengeMismatch,
                format!("{name} does not match START.challenge"),
            );
        }
    }
    for (name, matches) in [
        ("READY.pid", ready.pid == start.pid),
        ("CHILD_FINAL.pid", final_message.pid == start.pid),
    ] {
        if !matches {
            checker.reject_code(
                ReasonCode::PidMismatch,
                format!("{name} does not match START.pid"),
            );
        }
    }
    for (name, matches) in [
        (
            "READY.process_creation_filetime",
            ready.process_creation_filetime == start.process_creation_filetime,
        ),
        (
            "CHILD_FINAL.process_creation_filetime",
            final_message.process_creation_filetime == start.process_creation_filetime,
        ),
    ] {
        if !matches {
            checker.reject_code(
                ReasonCode::ProcessCreationMismatch,
                format!("{name} does not match START.process_creation_filetime"),
            );
        }
    }
    if let Some(expected) = checker.config.expect_session_id
        && expected != start.session_id
    {
        checker.reject_code(
            ReasonCode::SessionMismatch,
            format!(
                "capture session {} is not the expected session {}",
                encode_hex(&start.session_id),
                encode_hex(&expected)
            ),
        );
    }
}

fn check_evidence_identity(checker: &mut Checker<'_>, start: &Start, evidence: &Evidence) {
    if evidence.session_id != start.session_id {
        checker.reject_code(
            ReasonCode::SessionMismatch,
            format!(
                "launcher evidence session {} does not match START.session_id {}",
                encode_hex(&evidence.session_id),
                encode_hex(&start.session_id)
            ),
        );
    }
    if evidence.challenge != start.challenge {
        checker.reject_code(
            ReasonCode::ChallengeMismatch,
            "launcher evidence challenge does not match START.challenge",
        );
    }
    if evidence.launcher_nonce != start.launcher_nonce {
        checker.reject_code(
            ReasonCode::EvidenceMismatch,
            "launcher evidence nonce does not match START.launcher_nonce",
        );
    }
    if evidence.pid != start.pid {
        checker.reject_code(
            ReasonCode::PidMismatch,
            format!(
                "launcher evidence pid {} does not match START.pid {}",
                evidence.pid, start.pid
            ),
        );
    }
    if evidence.process_creation_filetime != start.process_creation_filetime {
        checker.reject_code(
            ReasonCode::ProcessCreationMismatch,
            "launcher evidence process creation time does not match START",
        );
    }
    if evidence.image_path != start.image_path {
        checker.reject_code(
            ReasonCode::EvidenceMismatch,
            format!(
                "launcher evidence image path \"{}\" does not match START.image_path \"{}\"",
                evidence.image_path, start.image_path
            ),
        );
    }
}

fn check_lifecycle(checker: &mut Checker<'_>, evidence: &Evidence) {
    for required in evidence::REQUIRED_LIFECYCLE {
        if !evidence.lifecycle.iter().any(|stage| stage == required) {
            checker.incomplete(
                ReasonCode::LifecycleNarration,
                format!("launcher evidence does not narrate required stage \"{required}\""),
            );
        }
    }
}

fn check_ready(checker: &mut Checker<'_>, ready: &Ready) {
    if !ready.initialized {
        checker.reject_code(
            ReasonCode::RecorderNotInitialized,
            "READY reports initialized=false",
        );
    }
    if ready.recorder_set.len() != RECORDER_IDS.len() {
        checker.reject_code(
            ReasonCode::RecorderSet,
            format!(
                "READY.recorder_set has {} entries, expected {}",
                ready.recorder_set.len(),
                RECORDER_IDS.len()
            ),
        );
    }
}

fn check_child_final(checker: &mut Checker<'_>, final_message: &ChildFinal) {
    if !final_message.shutdown_complete {
        checker.incomplete(
            ReasonCode::ShutdownIncomplete,
            "CHILD_FINAL reports shutdown_complete=false; the capture is not finished",
        );
    }
    for row in &final_message.accounting {
        if !row.accepted_is_fully_accounted() {
            checker.reject_code(
                ReasonCode::AccountingEquation,
                format!(
                    "{}: accepted does not equal the sum of persisted, rejects, drops, errors, \
                     partials and outstanding records",
                    row.recorder_id
                ),
            );
        }
        if !row.enqueued_is_fully_accounted() {
            checker.reject_code(
                ReasonCode::AccountingEquation,
                format!(
                    "{}: enqueued does not equal persisted + worker_dropped + write_errors + \
                     remaining_queued",
                    row.recorder_id
                ),
            );
        }
        if row.reports_loss() {
            checker.incomplete(
                ReasonCode::AccountingLosses,
                format!(
                    "{} reports rejects, drops, write errors, partial records, or outstanding \
                     records; this capture is not a complete, loss-free recording",
                    row.recorder_id
                ),
            );
        }
    }
}

fn check_timing(
    checker: &mut Checker<'_>,
    start: &Start,
    final_message: &ChildFinal,
    evidence: Option<&Evidence>,
) {
    if final_message.capture_start_filetime < start.process_creation_filetime {
        checker.reject_code(
            ReasonCode::TimestampOrder,
            format!(
                "capture window starts at {} before process creation {}",
                final_message.capture_start_filetime, start.process_creation_filetime
            ),
        );
    }
    let Some(evidence) = evidence else {
        return;
    };
    if evidence.process_exit_filetime < final_message.capture_end_filetime {
        checker.reject_code(
            ReasonCode::ReceiptMismatch,
            format!(
                "launcher receipt exit time {} is before the capture window end {}",
                evidence.process_exit_filetime, final_message.capture_end_filetime
            ),
        );
    }
    if evidence.process_exit_filetime < evidence.process_creation_filetime {
        checker.reject_code(
            ReasonCode::TimestampOrder,
            format!(
                "launcher receipt exit time {} is before process creation {}",
                evidence.process_exit_filetime, evidence.process_creation_filetime
            ),
        );
    }
}

fn check_executable(checker: &mut Checker<'_>, start: &Start, evidence: Option<&Evidence>) {
    if let Some(evidence) = evidence {
        if evidence.executable_sha256_pre != start.executable_sha256 {
            checker.reject_code(
                ReasonCode::ExecutableMismatch,
                format!(
                    "launcher pre-launch hash {} does not match START.executable_sha256 {}",
                    encode_hex(&evidence.executable_sha256_pre),
                    encode_hex(&start.executable_sha256)
                ),
            );
        }
        if evidence.executable_sha256_post != evidence.executable_sha256_pre {
            checker.reject_code(
                ReasonCode::ExecutableMismatch,
                format!(
                    "executable changed during the run: pre {} post {}",
                    encode_hex(&evidence.executable_sha256_pre),
                    encode_hex(&evidence.executable_sha256_post)
                ),
            );
        }
    }
    if let Some(expected) = checker.config.expect_executable_sha256
        && expected != start.executable_sha256
    {
        checker.reject_code(
            ReasonCode::ExecutableMismatch,
            format!(
                "capture executable {} is not the expected candidate {}",
                encode_hex(&start.executable_sha256),
                encode_hex(&expected)
            ),
        );
    }
}

fn verify_macs(
    checker: &mut Checker<'_>,
    report: &mut Report,
    decoded: &[messages::Decoded],
    evidence: Option<&Evidence>,
) {
    let Some(evidence) = evidence else {
        checker.incomplete(
            ReasonCode::EvidenceMissing,
            "macs cannot be checked: launcher evidence (and its key envelope) is unavailable",
        );
        return;
    };
    let binding = KeyBinding::session(evidence.session_id);
    let key = match evidence
        .key_envelope
        .unprotect(checker.config.key_unprotector, &binding)
    {
        Ok(key) => key,
        Err(error) => {
            checker.incomplete(error.code(), error.detail().to_string());
            return;
        }
    };
    report.key_scheme = Some(evidence.key_envelope.scheme().to_string());
    for message in decoded {
        if let Err(error) = mac::verify(
            &key,
            message.body.domain(),
            message.body_bytes.as_bytes(),
            &message.mac,
        ) {
            checker.reject(error);
        }
    }
    verify_receipt(checker, report, evidence, &key);
}

/// Checks the schema v2 receipt: its key is separate from the session key, and
/// its tag covers the canonical v2 body with the receipt-key envelope inside.
///
/// A v1 document has no receipt and is left to the v1 checks it already passed;
/// the report records `receipt: "absent"` so a consumer can see that the
/// launcher-anchored binding is missing rather than assume it was checked.
fn verify_receipt(
    checker: &mut Checker<'_>,
    report: &mut Report,
    evidence: &Evidence,
    session_key: &[u8; 32],
) {
    let Some(receipt) = &evidence.receipt else {
        report.receipt = Some("absent".to_string());
        return;
    };
    let binding = KeyBinding::receipt(evidence.session_id);
    let receipt_key = match receipt
        .key_envelope
        .unprotect(checker.config.key_unprotector, &binding)
    {
        Ok(key) => key,
        Err(error) => {
            checker.incomplete(error.code(), error.detail().to_string());
            return;
        }
    };
    if &receipt_key == session_key {
        checker.reject_code(
            ReasonCode::EvidenceMismatch,
            "launcher receipt: the receipt key is the session key, so the receipt proves nothing \
             the child could not forge",
        );
        return;
    }
    match evidence.verify_receipt(&receipt_key) {
        Ok(()) => report.receipt = Some("verified".to_string()),
        Err(error) => checker.reject(error),
    }
}

fn check_artifact_inventory(
    checker: &mut Checker<'_>,
    report: &mut Report,
    final_message: &ChildFinal,
    evidence: Option<&Evidence>,
) {
    if let Some(evidence) = evidence
        && evidence.artifacts != final_message.artifacts
    {
        checker.reject_code(
            ReasonCode::EvidenceMismatch,
            "launcher evidence and CHILD_FINAL disagree about the artifact inventory",
        );
        return;
    }
    let root = match fs::canonicalize(checker.root) {
        Ok(root) => root,
        Err(error) => {
            checker.incomplete(
                ReasonCode::Io,
                format!("cannot canonicalize {}: {error}", checker.root.display()),
            );
            return;
        }
    };
    let mut decoded_counts: Vec<Option<u64>> = Vec::with_capacity(final_message.artifacts.len());
    let mut total_records = 0u64;
    let mut all_decoded = !final_message.artifacts.is_empty();
    for artifact in &final_message.artifacts {
        let path = match resolve_artifact(&root, &artifact.path) {
            Ok(path) => path,
            Err(error) => {
                checker.reject(error);
                decoded_counts.push(None);
                all_decoded = false;
                continue;
            }
        };
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                checker.reject_code(
                    ReasonCode::ArtifactMissing,
                    format!("{}: cannot read artifact: {error}", artifact.path),
                );
                decoded_counts.push(None);
                all_decoded = false;
                continue;
            }
        };
        let size_bytes = bytes.len() as u64;
        if size_bytes != artifact.size_bytes {
            checker.reject_code(
                ReasonCode::ArtifactSize,
                format!(
                    "{}: inventory says {} bytes, file has {size_bytes}",
                    artifact.path, artifact.size_bytes
                ),
            );
        }
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        let hash = hasher.finalize();
        let hash_hex = encode_hex(&hash);
        if hash_hex != encode_hex(&artifact.sha256) {
            checker.reject_code(
                ReasonCode::ArtifactHash,
                format!(
                    "{}: inventory sha256 {} does not match file sha256 {hash_hex}",
                    artifact.path,
                    encode_hex(&artifact.sha256)
                ),
            );
        }
        let records = match checker.config.record_counters.count_records(
            &artifact.path,
            &bytes,
            &final_message.session_id,
        ) {
            None => {
                checker.incomplete(
                    ReasonCode::PersistedCountUnverified,
                    format!(
                        "{}: no record decoder here, so persisted count cannot be checked",
                        artifact.path
                    ),
                );
                all_decoded = false;
                None
            }
            Some(Ok(count)) => {
                total_records = total_records.saturating_add(count);
                Some(count)
            }
            Some(Err(error)) => {
                checker.reject(error);
                all_decoded = false;
                None
            }
        };
        report.artifacts.push(ArtifactCheck {
            path: artifact.path.clone(),
            size_bytes: artifact.size_bytes,
            sha256: encode_hex(&artifact.sha256),
            records,
        });
        decoded_counts.push(records);
    }
    if all_decoded && !final_message.artifacts.is_empty() {
        report.records_decoded = Some(total_records);
        check_persisted_counts(checker, final_message, &decoded_counts);
    } else if !report.artifacts.is_empty() {
        report.records_decoded = None;
    }
}

fn check_persisted_counts(
    checker: &mut Checker<'_>,
    final_message: &ChildFinal,
    decoded_counts: &[Option<u64>],
) {
    let mut per_recorder: Vec<(String, u64)> = Vec::new();
    for (artifact, count) in final_message.artifacts.iter().zip(decoded_counts.iter()) {
        let Some(count) = count else { return };
        let owner = artifact
            .path
            .split('/')
            .next()
            .unwrap_or_default()
            .to_string();
        match per_recorder.iter_mut().find(|(id, _)| *id == owner) {
            Some((_, total)) => *total += *count,
            None => per_recorder.push((owner, *count)),
        }
    }
    for row in &final_message.accounting {
        let decoded = per_recorder
            .iter()
            .find(|(id, _)| *id == row.recorder_id)
            .map(|(_, total)| *total)
            .unwrap_or(0);
        if decoded != row.persisted {
            checker.reject_code(
                ReasonCode::PersistedCountMismatch,
                format!(
                    "{}: accounting persisted {} but artifacts decode to {decoded} records",
                    row.recorder_id, row.persisted
                ),
            );
        }
    }
    for (owner, _) in &per_recorder {
        if !final_message
            .accounting
            .iter()
            .any(|row| row.recorder_id == *owner)
        {
            checker.reject_code(
                ReasonCode::RecorderSet,
                format!("artifact directory \"{owner}\" has no accounting row"),
            );
        }
    }
}

fn resolve_artifact(root: &Path, relative: &str) -> Result<PathBuf, ProtoError> {
    let mut path = root.to_path_buf();
    for segment in relative.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(ProtoError::new(
                ReasonCode::ArtifactPathEscape,
                format!("{relative}: not a normalized relative path"),
            ));
        }
        path.push(segment);
    }
    let canonical = fs::canonicalize(&path).map_err(|error| {
        ProtoError::new(
            ReasonCode::ArtifactMissing,
            format!("{relative}: cannot resolve: {error}"),
        )
    })?;
    if !canonical.starts_with(root) {
        return Err(ProtoError::new(
            ReasonCode::ArtifactPathEscape,
            format!("{relative}: resolves outside the capture root"),
        ));
    }
    Ok(canonical)
}
