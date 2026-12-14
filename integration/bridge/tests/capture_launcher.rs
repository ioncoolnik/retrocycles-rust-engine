//! Phase 2A tests: launcher evidence schema v2, the receipt MAC, the inherited-
//! pipe handshake, and the launcher's portable receipt assembly.
//!
//! The Windows process, pipe, job-object and DPAPI code cannot run here, so this
//! file covers what is portable: the receipt is built by the same
//! `launcher::build_receipt` the launcher calls, the envelopes use the test-only
//! plaintext scheme the frozen vectors use, and the assembled capture is handed to
//! the Phase 1 verifier unchanged.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use retrocycles_arena_bridge::capture_attestation::decoders::BuiltInDecoders;
use retrocycles_arena_bridge::capture_attestation::envelope::{
    KeyBinding, KeyEnvelope, KeyUnprotector, NoKeyUnprotector, SCHEME_DPAPI_SESSION_BOUND,
    TestOnlyPlaintextUnprotector, default_unprotector, key_entropy, select_unprotector,
};
use retrocycles_arena_bridge::capture_attestation::evidence::{
    self, Evidence, RECEIPT_DOMAIN, SCHEMA_V2,
};
use retrocycles_arena_bridge::capture_attestation::frames;
use retrocycles_arena_bridge::capture_attestation::handshake::{
    self, GRANT_TYPE, MAX_CAPTURE_ROOT_BYTES, SHUTDOWN_TYPE, SessionGrant,
};
use retrocycles_arena_bridge::capture_attestation::launcher::{
    self, LauncherFacts, RandomSource, ReceiptInput, SessionMaterial,
};
use retrocycles_arena_bridge::capture_attestation::mac;
use retrocycles_arena_bridge::capture_attestation::messages::{
    self, Accounting, Artifact, Body, ChildFinal, Hash, Ready, SessionId, Start,
};
use retrocycles_arena_bridge::capture_attestation::verify::{
    Status, VerifierConfig, verify_capture,
};
use retrocycles_arena_bridge::capture_attestation::{
    EVIDENCE_FILE_NAME, EVIDENCE_FILE_NAME_V2, MESSAGE_LOG_FILE_NAME, RECORDER_IDS, ReasonCode,
};

/// Fixture executable. Its bytes are hashed, not run.
const IMAGE: &[u8] = b"MZ c01 launcher fixture image; never executed";

const PID: u32 = 4242;
const CREATION: u64 = 133_485_408_000_000_000;
const CAPTURE_START: u64 = CREATION + 10_000_000;
const CAPTURE_END: u64 = CREATION + 20_000_000;
const EXIT_TIME: u64 = CREATION + 30_000_000;

const SESSION_ID: SessionId = [
    0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x10,
];
const CHALLENGE: Hash = [0x21; 32];
const NONCE: Hash = [0x31; 32];
const SESSION_KEY: [u8; 32] = [0x51; 32];
const RECEIPT_KEY: [u8; 32] = [0x61; 32];
const RECORDER_BUILD: Hash = [0x71; 32];

static TEST_KEY: TestOnlyPlaintextUnprotector = TestOnlyPlaintextUnprotector;
static NO_KEY: NoKeyUnprotector = NoKeyUnprotector;
static DECODERS: BuiltInDecoders = BuiltInDecoders;

/// Writes one real native event stream into a capture and returns the artifact
/// entry the recorder and the launcher both measure.
fn write_native_events(root: &Path) -> Vec<Artifact> {
    use retrocycles_arena_bridge::native_event_stream::{
        self, ATTRIBUTION_DIRECT, KIND_ACTION, NativeEventInput, NativeEventRecorder, RELATION_NONE,
    };
    let mut recorder = NativeEventRecorder::start(root.join("native_events"), SESSION_ID)
        .expect("start the native event recorder");
    recorder.emit(NativeEventInput {
        kind: KIND_ACTION,
        relation: RELATION_NONE,
        generation: 1,
        round: 1,
        player_id: 1,
        other_player_id: 0,
        callback_tick: 10,
        action_sequence: 0,
        related_event_sequence: 0,
        source_observation_tick: 0,
        source_observation_generation: 0,
        value: 0,
        action_source: 0,
        attribution_state: ATTRIBUTION_DIRECT,
    });
    let stats = recorder.finish();
    assert_eq!(
        stats.persisted, 1,
        "the fixture stream must persist exactly one record"
    );
    let path = format!("native_events/{}", native_event_stream::FILE_NAME);
    let full = root.join(&path);
    let size_bytes = fs::metadata(&full).expect("artifact metadata").len();
    vec![Artifact {
        path,
        size_bytes,
        sha256: launcher::hash_file(&full).expect("artifact hash"),
    }]
}

fn material() -> SessionMaterial {
    SessionMaterial {
        session_id: SESSION_ID,
        challenge: CHALLENGE,
        launcher_nonce: NONCE,
        session_key: SESSION_KEY,
        receipt_key: RECEIPT_KEY,
    }
}

fn image_hash() -> Hash {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(IMAGE);
    hasher.finalize().into()
}

fn start_body() -> Start {
    Start {
        session_id: SESSION_ID,
        challenge: CHALLENGE,
        executable_sha256: image_hash(),
        pid: PID,
        process_creation_filetime: CREATION,
        image_path: "C:/fixture/Retrocycles.exe".to_string(),
        launcher_nonce: NONCE,
    }
}

fn ready_body() -> Ready {
    Ready {
        session_id: SESSION_ID,
        challenge: CHALLENGE,
        pid: PID,
        process_creation_filetime: CREATION,
        recorder_set: RECORDER_IDS.iter().map(|id| (*id).to_string()).collect(),
        initialized: true,
        recorder_build_id: RECORDER_BUILD,
    }
}

fn child_final_body(artifacts: Vec<Artifact>) -> ChildFinal {
    let persisted = artifacts
        .iter()
        .filter(|artifact| artifact.path.starts_with("native_events/"))
        .count() as u64;
    ChildFinal {
        session_id: SESSION_ID,
        challenge: CHALLENGE,
        pid: PID,
        process_creation_filetime: CREATION,
        capture_start_filetime: CAPTURE_START,
        capture_end_filetime: CAPTURE_END,
        recorder_set: RECORDER_IDS.iter().map(|id| (*id).to_string()).collect(),
        accounting: RECORDER_IDS
            .iter()
            .map(|id| {
                let is_events = *id == "native_events";
                Accounting {
                    recorder_id: (*id).to_string(),
                    accepted: if is_events { persisted } else { 0 },
                    enqueued: if is_events { persisted } else { 0 },
                    persisted: if is_events { persisted } else { 0 },
                    explicitly_rejected: 0,
                    queue_dropped: 0,
                    worker_dropped: 0,
                    write_errors: 0,
                    partial_records: 0,
                    remaining_queued: 0,
                    remaining_in_progress: 0,
                }
            })
            .collect(),
        shutdown_complete: true,
        artifacts,
    }
}

fn facts(artifacts: Vec<Artifact>) -> LauncherFacts {
    LauncherFacts {
        pid: PID,
        process_creation_filetime: CREATION,
        process_exit_filetime: EXIT_TIME,
        process_exit_code: 0,
        executable_sha256_pre: image_hash(),
        executable_sha256_post: image_hash(),
        artifacts,
    }
}

/// Builds the signed v2 evidence exactly as the launcher does.
fn build_evidence(artifacts: Vec<Artifact>) -> Evidence {
    launcher::build_receipt(ReceiptInput {
        material: &material(),
        image_path: "C:/fixture/Retrocycles.exe".to_string(),
        session_envelope: KeyEnvelope::test_only_plaintext(&SESSION_KEY),
        receipt_envelope: KeyEnvelope::test_only_plaintext(&RECEIPT_KEY),
        facts: facts(artifacts),
    })
    .expect("build receipt")
}

fn message_log(artifacts: Vec<Artifact>) -> Vec<u8> {
    let mut log = Vec::new();
    for body in [
        Body::Start(start_body()),
        Body::Ready(ready_body()),
        Body::ChildFinal(child_final_body(artifacts)),
    ] {
        let signed = messages::sign_body(&SESSION_KEY, &body).expect("sign message");
        log.extend_from_slice(&frames::encode_frame(&signed).expect("frame"));
    }
    log
}

/// Writes a capture directory with the given log and evidence documents.
fn write_capture(
    root: &Path,
    log: Option<&[u8]>,
    v1: Option<&[u8]>,
    v2: Option<&[u8]>,
    artifacts: &[(String, Vec<u8>)],
) {
    if let Some(log) = log {
        fs::write(root.join(MESSAGE_LOG_FILE_NAME), log).expect("write log");
    }
    if let Some(v1) = v1 {
        fs::write(root.join(EVIDENCE_FILE_NAME), v1).expect("write v1 evidence");
    }
    if let Some(v2) = v2 {
        fs::write(root.join(EVIDENCE_FILE_NAME_V2), v2).expect("write v2 evidence");
    }
    for (path, bytes) in artifacts {
        let full = root.join(path);
        fs::create_dir_all(full.parent().expect("artifact parent")).expect("create artifact dir");
        fs::write(full, bytes).expect("write artifact");
    }
}

fn verify(root: &Path) -> retrocycles_arena_bridge::capture_attestation::verify::Report {
    let config = VerifierConfig {
        key_unprotector: &TEST_KEY,
        record_counters: &DECODERS,
        expect_executable_sha256: None,
        expect_session_id: None,
    };
    verify_capture(root, &config)
}

fn has_code(
    report: &retrocycles_arena_bridge::capture_attestation::verify::Report,
    code: ReasonCode,
) -> bool {
    report.findings.iter().any(|finding| finding.code == code)
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let path = env::temp_dir().join(format!(
            "c01-launcher-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Deterministic source for `generate_material`: every byte differs.
struct CountingSource(u8);

impl RandomSource for CountingSource {
    fn fill(
        &mut self,
        dst: &mut [u8],
    ) -> Result<(), retrocycles_arena_bridge::capture_attestation::ProtoError> {
        for byte in dst.iter_mut() {
            self.0 = self.0.wrapping_add(1);
            *byte = self.0;
        }
        Ok(())
    }
}

struct ConstantSource(u8);

impl RandomSource for ConstantSource {
    fn fill(
        &mut self,
        dst: &mut [u8],
    ) -> Result<(), retrocycles_arena_bridge::capture_attestation::ProtoError> {
        dst.fill(self.0);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Receipt schema v2
// ---------------------------------------------------------------------------

#[test]
fn launcher_receipt_seals_a_capture_the_verifier_accepts() {
    let dir = TempDir::new();
    let artifacts = write_native_events(dir.path());
    let evidence = build_evidence(artifacts.clone());
    assert_eq!(evidence.schema_version(), SCHEMA_V2);
    let bytes = evidence::encode_evidence(&evidence).expect("encode v2 evidence");
    write_capture(
        dir.path(),
        Some(&message_log(artifacts)),
        None,
        Some(&bytes),
        &[],
    );

    let report = verify(dir.path());
    assert_eq!(report.status, Status::Verified, "{}", report.to_human());
    assert_eq!(report.evidence_schema, Some(2));
    assert_eq!(
        report.receipt.as_deref(),
        Some("verified"),
        "the v2 receipt is the launcher anchoring and must be reported:\n{}",
        report.to_human()
    );
}

#[test]
fn a_v1_capture_reports_an_absent_receipt_rather_than_a_verified_one() {
    let dir = TempDir::new();
    let artifacts = write_native_events(dir.path());
    let mut evidence = build_evidence(artifacts.clone());
    evidence.receipt = None;
    assert_eq!(evidence.schema_version(), 1);
    let bytes = evidence::encode_evidence(&evidence).expect("encode v1 evidence");
    write_capture(
        dir.path(),
        Some(&message_log(artifacts)),
        Some(&bytes),
        None,
        &[],
    );

    let report = verify(dir.path());
    assert_eq!(report.status, Status::Verified, "{}", report.to_human());
    // A v1 document carries no launcher receipt, so a consumer that needs the
    // launcher-anchored binding must be able to see the difference.
    assert_eq!(report.evidence_schema, Some(1));
    assert_eq!(report.receipt.as_deref(), Some("absent"));
    let json = report.to_json();
    assert!(json.contains("\"evidence_schema\":1"), "{json}");
    assert!(json.contains("\"receipt\":\"absent\""), "{json}");
}

#[test]
fn receipt_authenticates_the_canonical_body_without_the_tag() {
    let evidence = build_evidence(Vec::new());
    let body = evidence.receipt_body().expect("receipt body");
    let body_text = String::from_utf8(body.clone()).expect("utf8");
    assert!(
        !body_text.contains("receipt_mac"),
        "the authenticated body must omit receipt_mac"
    );
    assert!(
        body_text.contains("receipt_key_envelope"),
        "the receipt-key envelope must be inside the authenticated body"
    );
    let tag = evidence
        .receipt
        .as_ref()
        .and_then(|receipt| receipt.mac)
        .expect("signed receipt");
    assert_eq!(
        mac::compute_hex(&RECEIPT_KEY, RECEIPT_DOMAIN, &body),
        retrocycles_arena_bridge::capture_attestation::codec::encode_hex(&tag)
    );

    let encoded =
        String::from_utf8(evidence::encode_evidence(&evidence).expect("encode")).expect("utf8");
    let sealed = encoded.replace(
        &format!(
            "\"receipt_mac\":\"{}\"",
            retrocycles_arena_bridge::capture_attestation::codec::encode_hex(&tag)
        ),
        "SENTINEL",
    );
    assert_eq!(
        sealed.replace(",SENTINEL", ""),
        body_text,
        "the encoded document is the authenticated body plus the tag"
    );
}

#[test]
fn every_authenticated_fact_breaks_the_receipt_when_changed() {
    let original = build_evidence(Vec::new());

    let mut changed = original.clone();
    changed.process_exit_code = 7;
    let bytes = evidence::encode_evidence(&changed).expect("encode");
    let decoded = evidence::decode_evidence(&bytes).expect("decode");
    let error = decoded
        .verify_receipt(&RECEIPT_KEY)
        .expect_err("a changed exit code must break the receipt");
    assert_eq!(error.code(), ReasonCode::ReceiptMac);

    let mut changed = original.clone();
    changed.pid = 999;
    let decoded = evidence::decode_evidence(&evidence::encode_evidence(&changed).expect("encode"))
        .expect("decode");
    assert_eq!(
        decoded
            .verify_receipt(&RECEIPT_KEY)
            .expect_err("pid")
            .code(),
        ReasonCode::ReceiptMac
    );

    let mut changed = original.clone();
    changed.executable_sha256_post = [0x99; 32];
    let decoded = evidence::decode_evidence(&evidence::encode_evidence(&changed).expect("encode"))
        .expect("decode");
    assert_eq!(
        decoded
            .verify_receipt(&RECEIPT_KEY)
            .expect_err("hash")
            .code(),
        ReasonCode::ReceiptMac
    );
    assert!(
        original.verify_receipt(&RECEIPT_KEY).is_ok(),
        "the unmodified receipt still verifies"
    );
}

#[test]
fn a_swapped_receipt_envelope_breaks_the_receipt() {
    let mut evidence = build_evidence(Vec::new());
    evidence.receipt.as_mut().expect("receipt").key_envelope =
        KeyEnvelope::test_only_plaintext(&[0x77; 32]);
    let bytes = evidence::encode_evidence(&evidence).expect("encode");
    let decoded = evidence::decode_evidence(&bytes).expect("decode");
    assert_eq!(
        decoded
            .verify_receipt(&RECEIPT_KEY)
            .expect_err("envelope is inside the body")
            .code(),
        ReasonCode::ReceiptMac
    );
}

#[test]
fn schema_v1_still_decodes_without_a_receipt() {
    let mut evidence = build_evidence(Vec::new());
    evidence.receipt = None;
    assert_eq!(evidence.schema_version(), 1);
    let bytes = evidence::encode_evidence(&evidence).expect("encode v1");
    let decoded = evidence::decode_evidence(&bytes).expect("decode v1");
    assert!(decoded.receipt.is_none());
    assert_eq!(decoded.schema_version(), 1);
    assert_eq!(decoded.process_exit_code, 0);
    assert_eq!(
        decoded
            .verify_receipt(&RECEIPT_KEY)
            .expect_err("no receipt")
            .code(),
        ReasonCode::EvidenceSchema
    );
}

#[test]
fn a_v2_document_without_its_tag_is_a_schema_error() {
    let evidence = build_evidence(Vec::new());
    let bytes = evidence::encode_evidence(&evidence).expect("encode");
    let text = String::from_utf8(bytes).expect("utf8");
    let tag = evidence
        .receipt
        .as_ref()
        .and_then(|receipt| receipt.mac)
        .expect("tag");
    let stripped = text.replace(
        &format!(
            ",\"receipt_mac\":\"{}\"",
            retrocycles_arena_bridge::capture_attestation::codec::encode_hex(&tag)
        ),
        "",
    );
    let error = evidence::decode_evidence(stripped.as_bytes()).expect_err("missing tag");
    // A missing field is reported by the canonical field reader, so the code is
    // the generic schema code; what matters is that the document is refused, not
    // accepted as an unsigned v2 receipt.
    assert_eq!(error.code(), ReasonCode::Schema);
}

#[test]
fn an_unknown_schema_version_is_rejected() {
    let evidence = build_evidence(Vec::new());
    let bytes = evidence::encode_evidence(&evidence).expect("encode");
    let text = String::from_utf8(bytes).expect("utf8");
    let bumped = text.replacen("\"version\":2", "\"version\":3", 1);
    let error = evidence::decode_evidence(bumped.as_bytes()).expect_err("unknown version");
    assert_eq!(error.code(), ReasonCode::EvidenceSchema);
}

#[test]
fn a_receipt_signed_with_the_session_key_is_refused() {
    let dir = TempDir::new();
    let artifacts = write_native_events(dir.path());
    let mut evidence = build_evidence(artifacts.clone());
    // The receipt envelope now holds the session key: the receipt would prove
    // nothing the child could not forge.
    evidence.receipt.as_mut().expect("receipt").key_envelope =
        KeyEnvelope::test_only_plaintext(&SESSION_KEY);
    let mut forged = evidence.clone();
    forged
        .sign_receipt(&SESSION_KEY)
        .expect("sign with session key");
    let bytes = evidence::encode_evidence(&forged).expect("encode");
    write_capture(
        dir.path(),
        Some(&message_log(artifacts)),
        None,
        Some(&bytes),
        &[],
    );

    let report = verify(dir.path());
    assert_eq!(report.status, Status::Rejected, "{}", report.to_human());
    assert!(
        has_code(&report, ReasonCode::EvidenceMismatch),
        "expected key separation to be enforced:\n{}",
        report.to_human()
    );
}

#[test]
fn a_tampered_v2_document_is_rejected_and_never_verified_as_v1() {
    let dir = TempDir::new();
    let artifacts = write_native_events(dir.path());
    let mut evidence = build_evidence(artifacts.clone());
    let v1_bytes = {
        let mut unsigned = evidence.clone();
        unsigned.receipt = None;
        evidence::encode_evidence(&unsigned).expect("encode v1")
    };
    evidence.process_exit_code = 9;
    let v2_bytes = evidence::encode_evidence(&evidence).expect("encode tampered v2");
    write_capture(
        dir.path(),
        Some(&message_log(artifacts)),
        Some(&v1_bytes),
        Some(&v2_bytes),
        &[],
    );

    let report = verify(dir.path());
    assert_eq!(report.status, Status::Rejected, "{}", report.to_human());
    assert!(
        has_code(&report, ReasonCode::ReceiptMac),
        "the v2 receipt must fail:\n{}",
        report.to_human()
    );
}

#[test]
fn unsigned_v2_evidence_is_never_written() {
    let mut evidence = build_evidence(Vec::new());
    evidence.receipt.as_mut().expect("receipt").mac = None;
    let error = evidence::encode_evidence(&evidence).expect_err("unsigned receipt");
    assert_eq!(error.code(), ReasonCode::EvidenceSchema);
}

// ---------------------------------------------------------------------------
// Launcher assemblies
// ---------------------------------------------------------------------------

#[test]
fn session_material_is_independent() {
    let mut source = CountingSource(0);
    let material = launcher::generate_material(&mut source).expect("material");
    assert_ne!(material.session_key, material.receipt_key);
    assert_ne!(material.challenge, material.launcher_nonce);
    assert_ne!(material.session_id, [0u8; 16]);

    let mut constant = ConstantSource(0x5a);
    let error = launcher::generate_material(&mut constant).expect_err("identical keys");
    assert_eq!(error.code(), ReasonCode::EvidenceSchema);
}

#[test]
fn artifacts_are_measured_independently_and_sorted() {
    let dir = TempDir::new();
    fs::create_dir_all(dir.path().join("observations")).expect("dir");
    fs::write(dir.path().join("observations/b.ard"), b"second").expect("write");
    fs::write(dir.path().join("a.arc"), b"first").expect("write");

    let measured = launcher::measure_artifacts(
        dir.path(),
        &["observations/b.ard".to_string(), "a.arc".to_string()],
    )
    .expect("measure");
    assert_eq!(measured.len(), 2);
    assert_eq!(measured[0].path, "a.arc");
    assert_eq!(measured[0].size_bytes, 5);
    assert_eq!(measured[1].path, "observations/b.ard");
    assert_eq!(measured[1].size_bytes, 6);
    assert_eq!(
        launcher::hash_file(&dir.path().join("a.arc")).expect("hash"),
        measured[0].sha256
    );
}

#[test]
fn a_child_argument_cannot_inject_extra_flags() {
    // Before quoting, this value reached the child as three arguments and the
    // last two were read as `--exit-code 7`, so the caller of the launcher could
    // rewrite the child's exit code.
    let injected = "--build-label x --exit-code 7";
    let quoted = launcher::quote_windows_argument(injected);
    assert_eq!(quoted, "\"--build-label x --exit-code 7\"");
    assert_eq!(quoted.matches('"').count(), 2, "{quoted}");

    // A plain value stays bare.
    assert_eq!(launcher::quote_windows_argument("7"), "7");
    assert_eq!(launcher::quote_windows_argument(""), "\"\"");

    // A capture path with a space survives, and its trailing separator is doubled
    // so it does not escape the closing quote.
    assert_eq!(
        launcher::quote_windows_argument("C:\\captures\\a b\\"),
        "\"C:\\captures\\a b\\\\\""
    );

    // An embedded quote is escaped instead of ending the argument early.
    assert_eq!(launcher::quote_windows_argument("a\"b"), "\"a\\\"b\"");
    assert_eq!(
        launcher::quote_windows_argument("a\\\\\"b"),
        "\"a\\\\\\\\\\\"b\""
    );
}

#[test]
fn windows_paths_are_serialized_in_protocol_form() {
    // A drive-letter path with backslashes — what the user passes on the command
    // line and what `fs::canonicalize` returns on Windows once the `\\?\` prefix
    // is accounted for — is what broke the child's START decode.
    assert_eq!(
        launcher::protocol_path(Path::new(r"\\?\C:\Games\Retrocycles.exe")),
        "C:/Games/Retrocycles.exe"
    );
    assert_eq!(
        launcher::protocol_path(Path::new(r"C:\Games\Retrocycles.exe")),
        "C:/Games/Retrocycles.exe"
    );

    // A verbatim UNC capture root keeps its UNC shape, minus the prefix.
    assert_eq!(
        launcher::protocol_path(Path::new(r"\\?\UNC\server\share\captures")),
        "//server/share/captures"
    );

    // Already-protocol forms, including mixed separators, pass through.
    assert_eq!(
        launcher::protocol_path(Path::new("C:/Games/Retrocycles.exe")),
        "C:/Games/Retrocycles.exe"
    );
    assert_eq!(
        launcher::protocol_path(Path::new(r"C:\Games/capture")),
        "C:/Games/capture"
    );
}

#[test]
fn a_canonicalized_windows_image_path_decodes_only_after_normalization() {
    // `fs::canonicalize` on Windows yields the verbatim backslash form; that is
    // the path the launcher used to serialize into START, and the child refused
    // it with `E_SCHEMA: START.image_path: must use forward slashes`.
    let native_form = Path::new(r"\\?\C:\fixture\Retrocycles.exe");

    let mut raw = start_body();
    raw.image_path = native_form.to_string_lossy().to_string();
    let raw_frame = messages::sign_body(&SESSION_KEY, &Body::Start(raw)).expect("sign");
    let raw_error = messages::decode_message(&raw_frame).expect_err("backslash path");
    assert_eq!(raw_error.code(), ReasonCode::Schema);

    let mut normalized = start_body();
    normalized.image_path = launcher::protocol_path(native_form);
    let normalized_frame =
        messages::sign_body(&SESSION_KEY, &Body::Start(normalized)).expect("sign");
    messages::decode_message(&normalized_frame).expect("forward-slash path");
}

#[test]
fn a_normalized_capture_root_round_trips_in_the_grant() {
    let mut normalized = grant();
    normalized.capture_root = launcher::protocol_path(Path::new(r"\\?\C:\captures\run"));
    assert_eq!(normalized.capture_root, "C:/captures/run");
    let frame = normalized.encode_payload().expect("encode grant");
    let decoded = SessionGrant::decode_payload(&frame).expect("decode grant");
    assert_eq!(decoded.capture_root, "C:/captures/run");
}

#[cfg(windows)]
#[test]
fn a_protocol_path_is_still_a_valid_native_windows_path() {
    // Process creation and filesystem access keep using native paths; this pins
    // that the serialized form never loses that property on a real host.
    let native = fs::canonicalize(env::current_exe().expect("current exe")).expect("canonicalize");
    let protocol = launcher::protocol_path(&native);
    assert!(!protocol.contains('\\'), "{protocol}");
    let reparsed = Path::new(&protocol);
    assert!(reparsed.is_absolute(), "{protocol}");
    assert_eq!(
        fs::canonicalize(reparsed).expect("resolve the forward-slash path"),
        native
    );
}

#[test]
fn artifact_paths_may_not_escape_the_capture_root() {
    let dir = TempDir::new();
    let error = launcher::measure_artifacts(dir.path(), &["../escape.arc".to_string()])
        .expect_err("escape");
    assert_eq!(error.code(), ReasonCode::ArtifactPathEscape);
}

#[test]
fn a_changed_executable_is_never_sealed_into_a_receipt() {
    let mut facts = facts(Vec::new());
    facts.executable_sha256_post = [0x44; 32];
    let error = launcher::build_receipt(ReceiptInput {
        material: &material(),
        image_path: "C:/fixture/Retrocycles.exe".to_string(),
        session_envelope: KeyEnvelope::test_only_plaintext(&SESSION_KEY),
        receipt_envelope: KeyEnvelope::test_only_plaintext(&RECEIPT_KEY),
        facts,
    })
    .expect_err("executable changed");
    assert_eq!(error.code(), ReasonCode::ExecutableMismatch);
}

// ---------------------------------------------------------------------------
// Handshake control frames
// ---------------------------------------------------------------------------

fn grant() -> SessionGrant {
    SessionGrant {
        session_id: SESSION_ID,
        capture_root: "C:/captures/c01-20261214-0001".to_string(),
        session_key: SESSION_KEY,
    }
}

#[test]
fn session_grant_round_trips_over_one_frame() {
    let framed = grant().encode_frame().expect("encode grant");
    let decoded = SessionGrant::decode_frame(&framed).expect("decode grant");
    assert_eq!(decoded, grant());

    let payload = grant().encode_payload().expect("payload");
    let text = String::from_utf8(payload).expect("utf8");
    assert!(text.contains("\"type\":\"SESSION_GRANT\""));
    assert!(text.contains(&format!(
        "\"session_key\":\"{}\"",
        retrocycles_arena_bridge::capture_attestation::codec::encode_hex(&SESSION_KEY)
    )));
}

#[test]
fn a_grant_with_two_frames_is_refused() {
    let mut doubled = grant().encode_frame().expect("encode grant");
    doubled.extend_from_slice(&grant().encode_frame().expect("encode grant"));
    let error = SessionGrant::decode_frame(&doubled).expect_err("two frames");
    assert_eq!(error.code(), ReasonCode::Frame);
}

#[test]
fn a_grant_that_overflows_the_frame_limit_is_refused() {
    let mut oversized = grant();
    oversized.capture_root = "C".repeat(MAX_CAPTURE_ROOT_BYTES + 1);
    let error = oversized.encode_payload().expect_err("too long");
    assert_eq!(error.code(), ReasonCode::Schema);
}

#[test]
fn shutdown_request_round_trips_and_is_not_a_grant() {
    let framed = handshake::encode_shutdown_request().expect("encode shutdown");
    handshake::decode_shutdown_request(&framed).expect("decode shutdown");
    assert!(SessionGrant::decode_frame(&framed).is_err());

    let grant_frame = grant().encode_frame().expect("grant");
    assert!(handshake::decode_shutdown_request(&grant_frame).is_err());
    let payload = String::from_utf8(frames::decode_frames(&framed).expect("frames")[0].to_vec())
        .expect("utf8");
    assert!(payload.contains(SHUTDOWN_TYPE));
    assert!(!payload.contains(GRANT_TYPE));
}

// ---------------------------------------------------------------------------
// Key protection interface
// ---------------------------------------------------------------------------

#[test]
fn the_no_key_provider_never_produces_a_key() {
    let error = NO_KEY
        .unprotect(
            "test-only-plaintext",
            &SESSION_KEY,
            &KeyBinding::session(SESSION_ID),
        )
        .expect_err("no provider");
    assert_eq!(error.code(), ReasonCode::KeyUnprotectUnavailable);
}

// ---------------------------------------------------------------------------
// The verifier CLI on a v2 capture
// ---------------------------------------------------------------------------

#[test]
fn the_verifier_cli_accepts_a_v2_capture() {
    // The env var exists only when the feature builds the binary; without it the
    // test would assert on a file that was never produced.
    let Some(binary) = option_env!("CARGO_BIN_EXE_c01-capture-verify") else {
        return;
    };

    let dir = TempDir::new();
    let artifacts = write_native_events(dir.path());
    let evidence = build_evidence(artifacts.clone());
    let bytes = evidence::encode_evidence(&evidence).expect("encode v2 evidence");
    write_capture(
        dir.path(),
        Some(&message_log(artifacts)),
        None,
        Some(&bytes),
        &[],
    );

    let output = std::process::Command::new(binary)
        .arg("--capture")
        .arg(dir.path())
        .arg("--allow-test-key-source")
        .output()
        .expect("run c01-capture-verify");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("status: VERIFIED"),
        "the verdict line must name VERIFIED:\n{stdout}"
    );
    assert!(
        stdout.contains("findings: none"),
        "a verified capture has no findings:\n{stdout}"
    );
    assert!(
        stdout.contains("messages: START READY CHILD_FINAL"),
        "all three messages must be checked:\n{stdout}"
    );
}

// ---------------------------------------------------------------------------
// Session- and purpose-bound key envelopes
// ---------------------------------------------------------------------------

use retrocycles_arena_bridge::capture_attestation::ProtoError;

/// A second session, used to show that a bound envelope does not travel.
static OTHER_SESSION: SessionId = [0x9f; 16];

/// Stands in for DPAPI on a host that has none: the "protected" blob is
/// `key_entropy(binding) || key`, so unprotection only succeeds when the verifier
/// recomputes exactly the entropy the launcher used. `CryptUnprotectData` enforces
/// the same separation inside Windows; the `#[cfg(windows)]` tests below check the
/// real provider at runtime.
struct BoundTestUnprotector;

impl KeyUnprotector for BoundTestUnprotector {
    fn unprotect(
        &self,
        scheme: &str,
        blob: &[u8],
        binding: &KeyBinding,
    ) -> Result<[u8; 32], ProtoError> {
        if scheme != SCHEME_DPAPI_SESSION_BOUND {
            return Err(ProtoError::new(
                ReasonCode::KeyUnprotectUnavailable,
                format!("the bound test provider does not implement \"{scheme}\""),
            ));
        }
        let entropy = key_entropy(binding);
        if blob.len() != entropy.len() + 32 || !blob.starts_with(&entropy) {
            return Err(ProtoError::new(
                ReasonCode::KeyUnprotect,
                "envelope does not open under this session and purpose",
            ));
        }
        let mut key = [0u8; 32];
        key.copy_from_slice(&blob[entropy.len()..]);
        Ok(key)
    }

    fn provider(&self) -> &'static str {
        "bound-test"
    }
}

static BOUND_TEST: BoundTestUnprotector = BoundTestUnprotector;

fn bound_blob(key: &[u8; 32], binding: &KeyBinding) -> Vec<u8> {
    let mut blob = key_entropy(binding);
    blob.extend_from_slice(key);
    blob
}

fn session_bound(key: &[u8; 32], session: SessionId) -> KeyEnvelope {
    KeyEnvelope::dpapi_session_bound(bound_blob(key, &KeyBinding::session(session)))
}

fn receipt_bound(key: &[u8; 32], session: SessionId) -> KeyEnvelope {
    KeyEnvelope::dpapi_session_bound(bound_blob(key, &KeyBinding::receipt(session)))
}

/// Writes a capture whose evidence carries the given envelopes and whose log is
/// signed with the real session key, so only key recovery can fail.
fn write_bound_capture(root: &Path, session_envelope: KeyEnvelope, receipt_envelope: KeyEnvelope) {
    let artifacts = write_native_events(root);
    let evidence = launcher::build_receipt(ReceiptInput {
        material: &material(),
        image_path: "C:/fixture/Retrocycles.exe".to_string(),
        session_envelope,
        receipt_envelope,
        facts: facts(artifacts.clone()),
    })
    .expect("build receipt");
    let bytes = evidence::encode_evidence(&evidence).expect("encode v2 evidence");
    write_capture(root, Some(&message_log(artifacts)), None, Some(&bytes), &[]);
}

fn verify_with(
    root: &Path,
    key_unprotector: &dyn KeyUnprotector,
) -> retrocycles_arena_bridge::capture_attestation::verify::Report {
    let config = VerifierConfig {
        key_unprotector,
        record_counters: &DECODERS,
        expect_executable_sha256: None,
        expect_session_id: None,
    };
    verify_capture(root, &config)
}

#[test]
fn a_bound_capture_verifies_only_under_its_own_session_and_purpose() {
    let dir = TempDir::new();
    write_bound_capture(
        dir.path(),
        session_bound(&SESSION_KEY, SESSION_ID),
        receipt_bound(&RECEIPT_KEY, SESSION_ID),
    );

    let report = verify_with(dir.path(), &BOUND_TEST);
    assert_eq!(report.status, Status::Verified, "{}", report.to_human());
    assert_eq!(report.receipt.as_deref(), Some("verified"));
}

#[test]
fn a_session_envelope_from_another_session_is_incomplete() {
    let dir = TempDir::new();
    write_bound_capture(
        dir.path(),
        session_bound(&SESSION_KEY, OTHER_SESSION),
        receipt_bound(&RECEIPT_KEY, OTHER_SESSION),
    );

    let report = verify_with(dir.path(), &BOUND_TEST);
    assert_ne!(report.status, Status::Verified, "{}", report.to_human());
    assert_eq!(report.status, Status::Incomplete, "{}", report.to_human());
    assert!(
        has_code(&report, ReasonCode::KeyUnprotect),
        "a wrong session must fail key recovery:\n{}",
        report.to_human()
    );
}

#[test]
fn a_receipt_envelope_in_the_session_slot_is_incomplete() {
    let dir = TempDir::new();
    write_bound_capture(
        dir.path(),
        receipt_bound(&SESSION_KEY, SESSION_ID),
        receipt_bound(&RECEIPT_KEY, SESSION_ID),
    );

    let report = verify_with(dir.path(), &BOUND_TEST);
    assert_ne!(report.status, Status::Verified, "{}", report.to_human());
    assert!(
        has_code(&report, ReasonCode::KeyUnprotect),
        "a session key envelope opened for the wrong purpose must fail:\n{}",
        report.to_human()
    );
}

#[test]
fn swapped_session_and_receipt_envelopes_are_incomplete() {
    let dir = TempDir::new();
    write_bound_capture(
        dir.path(),
        receipt_bound(&RECEIPT_KEY, SESSION_ID),
        session_bound(&SESSION_KEY, SESSION_ID),
    );

    let report = verify_with(dir.path(), &BOUND_TEST);
    assert_ne!(report.status, Status::Verified, "{}", report.to_human());
    assert!(
        has_code(&report, ReasonCode::KeyUnprotect),
        "swapping the two envelopes must fail both recoveries:\n{}",
        report.to_human()
    );
}

#[test]
fn a_corrupted_session_envelope_is_incomplete() {
    let dir = TempDir::new();
    let mut session = session_bound(&SESSION_KEY, SESSION_ID);
    let mut blob = session.blob().to_vec();
    // Corrupt the binding region, the part a damaged protected blob loses first:
    // the entropy no longer matches, so key recovery fails inside the provider.
    blob[0] ^= 0xff;
    session = KeyEnvelope::dpapi_session_bound(blob);

    write_bound_capture(dir.path(), session, receipt_bound(&RECEIPT_KEY, SESSION_ID));

    let report = verify_with(dir.path(), &BOUND_TEST);
    assert_ne!(report.status, Status::Verified, "{}", report.to_human());
    assert!(
        has_code(&report, ReasonCode::KeyUnprotect),
        "a corrupted envelope must fail key recovery:\n{}",
        report.to_human()
    );
}

#[test]
fn the_test_only_provider_is_not_selected_by_default() {
    let dir = TempDir::new();
    let artifacts = write_native_events(dir.path());
    let evidence = build_evidence(artifacts.clone());
    let bytes = evidence::encode_evidence(&evidence).expect("encode v2 evidence");
    write_capture(
        dir.path(),
        Some(&message_log(artifacts)),
        None,
        Some(&bytes),
        &[],
    );

    let default = verify_with(dir.path(), select_unprotector(false, false));
    assert_ne!(
        default.status,
        Status::Verified,
        "a test-only envelope must never verify without the opt-in:\n{}",
        default.to_human()
    );
    assert!(has_code(&default, ReasonCode::KeyUnprotectUnavailable));

    let opted_in = verify_with(dir.path(), select_unprotector(true, false));
    assert_eq!(
        opted_in.status,
        Status::Verified,
        "--allow-test-key-source selects the plaintext provider:\n{}",
        opted_in.to_human()
    );
}

#[cfg(not(windows))]
#[test]
fn the_portable_default_provider_cannot_open_a_dpapi_envelope() {
    assert_eq!(default_unprotector().provider(), "none");

    let dir = TempDir::new();
    write_bound_capture(
        dir.path(),
        session_bound(&SESSION_KEY, SESSION_ID),
        receipt_bound(&RECEIPT_KEY, SESSION_ID),
    );

    let report = verify_with(dir.path(), default_unprotector());
    assert_eq!(report.status, Status::Incomplete, "{}", report.to_human());
    assert!(
        has_code(&report, ReasonCode::KeyUnprotectUnavailable),
        "a portable build has no DPAPI provider:\n{}",
        report.to_human()
    );
}

#[cfg(windows)]
#[test]
fn the_windows_default_provider_is_dpapi() {
    assert_eq!(default_unprotector().provider(), "windows-dpapi");
}

#[cfg(windows)]
#[test]
fn dpapi_rejects_a_wrong_session_or_purpose() {
    use retrocycles_arena_bridge::capture_attestation::launcher::windows::{
        protect_session, unprotect_bound,
    };

    let envelope = protect_session(&SESSION_KEY, SESSION_ID).expect("protect the key");
    assert_eq!(envelope.scheme(), SCHEME_DPAPI_SESSION_BOUND);

    assert_eq!(
        unprotect_bound(envelope.blob(), &KeyBinding::session(SESSION_ID))
            .expect("open under its own binding"),
        SESSION_KEY
    );
    assert!(
        unprotect_bound(envelope.blob(), &KeyBinding::session(OTHER_SESSION)).is_err(),
        "a wrong session must fail inside DPAPI"
    );
    assert!(
        unprotect_bound(envelope.blob(), &KeyBinding::receipt(SESSION_ID)).is_err(),
        "a wrong purpose must fail inside DPAPI"
    );
}

// ---------------------------------------------------------------------------
// Legacy (unbound) envelope compatibility
// ---------------------------------------------------------------------------

use retrocycles_arena_bridge::capture_attestation::envelope::legacy_entropy;

/// The Phase 2A launcher protected its envelopes with the label as entropy. Empty
/// entropy would open no capture that shipper ever wrote, so the legacy path must
/// carry these exact bytes.
#[test]
fn the_legacy_entropy_is_the_label_the_phase2a_launcher_wrote() {
    let legacy = legacy_entropy();
    assert_eq!(legacy, b"RETROCYCLES-C01-LAUNCHER-KEY-v1");
    assert!(
        !legacy.is_empty(),
        "empty entropy would open no shipped legacy capture"
    );

    let bound = key_entropy(&KeyBinding::session(SESSION_ID));
    assert_ne!(
        legacy,
        bound.as_slice(),
        "a legacy blob must not open as a bound envelope"
    );
}

#[cfg(windows)]
#[test]
fn a_legacy_envelope_opens_only_under_its_published_entropy() {
    use retrocycles_arena_bridge::capture_attestation::envelope::SCHEME_DPAPI_CURRENT_USER;
    use retrocycles_arena_bridge::capture_attestation::launcher::windows::{
        protect_legacy, unprotect_bound, unprotect_legacy,
    };

    let envelope = protect_legacy(&SESSION_KEY).expect("protect as the old launcher did");
    assert_eq!(envelope.scheme(), SCHEME_DPAPI_CURRENT_USER);
    assert!(envelope.is_legacy_unbound());

    assert_eq!(
        unprotect_legacy(envelope.blob()).expect("the label entropy must open it"),
        SESSION_KEY
    );
    assert!(
        unprotect_bound(envelope.blob(), &KeyBinding::session(SESSION_ID)).is_err(),
        "a legacy blob must not open as a session-bound envelope"
    );
}

#[cfg(windows)]
#[test]
fn allowing_legacy_adds_a_scope_instead_of_replacing_the_bound_one() {
    use retrocycles_arena_bridge::capture_attestation::launcher::windows::{
        DpapiUnprotector, protect_session, unprotect_bound,
    };

    let envelope = protect_session(&SESSION_KEY, SESSION_ID).expect("protect the session key");
    let provider = DpapiUnprotector::new().allowing_legacy();
    assert_eq!(provider.provider(), "windows-dpapi+legacy-unbound");
    assert_eq!(
        provider
            .unprotect(
                envelope.scheme(),
                envelope.blob(),
                &KeyBinding::session(SESSION_ID)
            )
            .expect("a bound envelope still opens with legacy allowed"),
        SESSION_KEY
    );
    assert_eq!(
        unprotect_bound(envelope.blob(), &KeyBinding::session(SESSION_ID)).expect("direct open"),
        SESSION_KEY
    );
}

#[cfg(windows)]
#[test]
fn every_flag_combination_names_its_scopes() {
    assert_eq!(select_unprotector(false, false).provider(), "windows-dpapi");
    assert_eq!(
        select_unprotector(false, true).provider(),
        "windows-dpapi+legacy-unbound"
    );
    assert_eq!(
        select_unprotector(true, false).provider(),
        "windows-dpapi+test-only-plaintext"
    );
    assert_eq!(
        select_unprotector(true, true).provider(),
        "windows-dpapi+legacy-unbound+test-only-plaintext"
    );
}

// ---------------------------------------------------------------------------
// Job-object containment (Windows runtime)
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod containment {
    use super::*;
    use retrocycles_arena_bridge::capture_attestation::launcher::windows::{
        Channel, ChildProcess, Job, SpawnRequest,
    };
    use std::time::Duration;

    /// Containment proof: the child dies because the job's last handle closes,
    /// which is exactly what happens when the launcher process exits for any
    /// reason, including a crash. A real `c01-capture-test-child` is spawned
    /// suspended, assigned to the production `Job`, resumed, and left blocked on
    /// the inherited pipe. Nothing else can end it: it would block forever and
    /// this test would time out. Its own clean exit would report `--exit-code`.
    #[test]
    fn kill_on_close_ends_the_child_when_the_launcher_dies() {
        let image = PathBuf::from(env!("CARGO_BIN_EXE_c01-capture-test-child"));
        let job = Job::create().expect("create the kill-on-close job");
        let mut channel = Channel::open().expect("create the inherited pipes");
        let ends = channel.child_ends();
        let arguments = vec![
            "--c01-ipc-in".to_string(),
            format!("{}", ends.ipc_in as usize),
            "--c01-ipc-out".to_string(),
            format!("{}", ends.ipc_out as usize),
            "--exit-code".to_string(),
            "7".to_string(),
        ];
        let inherited = [ends.ipc_in, ends.ipc_out];
        let child = ChildProcess::spawn(SpawnRequest {
            image: &image,
            args: &arguments,
            inherited: &inherited,
        })
        .expect("spawn the test child suspended");
        job.assign(child.process_handle())
            .expect("assign the suspended child to the job");
        channel.close_child_ends();
        child.resume().expect("resume the contained child");

        // Launcher death: the last job handle closes and the kernel must
        // terminate every process in the job.
        drop(job);
        let facts = child
            .exit_facts(Duration::from_secs(30))
            .expect("the child must exit when the job's last handle closes");
        assert_ne!(
            facts.exit_code, 7,
            "the job must kill the child, not let it report its own exit code"
        );
        assert_ne!(
            facts.exit_code, 0,
            "the job must kill the child, not let it exit cleanly"
        );
    }
}
