//! Integration tests for the C01 capture attestation protocol v1.
//!
//! The frozen vectors are literal constants generated independently with
//! Python's `hmac` and `hashlib`. No expected value in this file is computed with
//! the code under test.
//!
//! Two fixture families exist here:
//!
//! * Frozen-vector fixtures use placeholder artifact bytes and inject record
//!   counts through the `RecordCounter` interface. They exercise the
//!   verifier's control flow without depending on any record format.
//! * The real fixture (`real_capture`) encodes its artifacts with the actual
//!   stream recorders and verifies through the built-in decoders, end to end,
//!   including from the command line.

use std::fs;
use std::path::Path;

use retrocycles_arena_bridge::capture_attestation::codec::{
    decode_hex, encode_hex, parse as parse_json, to_canonical,
};
use retrocycles_arena_bridge::capture_attestation::decoders::{
    BuiltInDecoders, StreamDecode, decode_stream,
};
use retrocycles_arena_bridge::capture_attestation::envelope::{
    KeyEnvelope, KeyUnprotector, NoKeyUnprotector, TestOnlyPlaintextUnprotector,
};
use retrocycles_arena_bridge::capture_attestation::evidence::{self, Evidence};
use retrocycles_arena_bridge::capture_attestation::frames;
use retrocycles_arena_bridge::capture_attestation::mac;
use retrocycles_arena_bridge::capture_attestation::messages::{
    self, Accounting, Artifact, Body, ChildFinal, Ready, SessionId, Start,
};
use retrocycles_arena_bridge::capture_attestation::verify::{
    NoRecordCounters, RecordCounter, Report, Status, VerifierConfig, verify_capture,
};
use retrocycles_arena_bridge::capture_attestation::{
    EVIDENCE_FILE_NAME, MESSAGE_LOG_FILE_NAME, ProtoError, RECORDER_IDS, ReasonCode,
};
use retrocycles_arena_bridge::native_event_stream::{
    self as native_stream, KIND_ACTION, NativeEventInput,
};
use retrocycles_arena_bridge::observation::{
    ARENA_OBSERVATION_ABI_VERSION, ArenaBounds, ArenaCoord, ArenaGameState, ArenaObservation,
    ArenaPlayerState, ArenaWallSegment,
};
use retrocycles_arena_bridge::outcome_record::{OutcomeChunkHeader, OutcomeEvent};
use retrocycles_arena_bridge::route_sequence::OwnedRecord;
use retrocycles_arena_bridge::transition_link_record::{
    TransitionLinkChunkHeader, TransitionLinkRecord,
};
use retrocycles_arena_bridge::transition_record::{TransitionChunkHeader, TransitionRecord};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

// ---------------------------------------------------------------------------
// Frozen vectors. Generated independently; do not recompute them here.
// ---------------------------------------------------------------------------

const KEY_HEX: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
const SESSION_HEX: &str = "000102030405060708090a0b0c0d0e0f";
const CHALLENGE_HEX: &str = "0000000000000000000000000000000000000000000000000000000000000001";

const START_BODY: &str = r#"{"version":1,"type":"START","session_id":"000102030405060708090a0b0c0d0e0f","challenge":"0000000000000000000000000000000000000000000000000000000000000001","executable_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","pid":42,"process_creation_filetime":133485408000000000,"image_path":"C:/candidate/Retrocycles.exe","launcher_nonce":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}"#;
const START_MAC: &str = "5e753ddebfa1942b96ee77ed9872ad0d2c1dc35096fca816ddaf1711db255afc";
const START_BODY_SHA256: &str = "7f27b617cd95902024bf7e5dcf60cae7d472f3f0633addd4e138d53fb3366680";

const READY_BODY: &str = r#"{"version":1,"type":"READY","session_id":"000102030405060708090a0b0c0d0e0f","challenge":"0000000000000000000000000000000000000000000000000000000000000001","pid":42,"process_creation_filetime":133485408000000000,"recorder_set":["native_events","observations","outcomes","transition_links","transitions"],"initialized":true,"recorder_build_id":"cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"}"#;
const READY_MAC: &str = "cd4d41ec4c9fe862500b6ccd963fdc69f343b3deaf30de12627efeb84e74ff5b";
const READY_BODY_SHA256: &str = "3062151ab335e4262e2db3a37abcd9b48ede73f32e5e7b0256775529d303d81a";

const CHILD_FINAL_BODY: &str = r#"{"version":1,"type":"CHILD_FINAL","session_id":"000102030405060708090a0b0c0d0e0f","challenge":"0000000000000000000000000000000000000000000000000000000000000001","pid":42,"process_creation_filetime":133485408000000000,"capture_start_filetime":133485408100000000,"capture_end_filetime":133485413100000000,"recorder_set":["native_events","observations","outcomes","transition_links","transitions"],"accounting":[{"recorder_id":"native_events","accepted":10,"enqueued":10,"persisted":10,"explicitly_rejected":0,"queue_dropped":0,"worker_dropped":0,"write_errors":0,"partial_records":0,"remaining_queued":0,"remaining_in_progress":0},{"recorder_id":"observations","accepted":240,"enqueued":240,"persisted":240,"explicitly_rejected":0,"queue_dropped":0,"worker_dropped":0,"write_errors":0,"partial_records":0,"remaining_queued":0,"remaining_in_progress":0},{"recorder_id":"outcomes","accepted":0,"enqueued":0,"persisted":0,"explicitly_rejected":0,"queue_dropped":0,"worker_dropped":0,"write_errors":0,"partial_records":0,"remaining_queued":0,"remaining_in_progress":0},{"recorder_id":"transition_links","accepted":0,"enqueued":0,"persisted":0,"explicitly_rejected":0,"queue_dropped":0,"worker_dropped":0,"write_errors":0,"partial_records":0,"remaining_queued":0,"remaining_in_progress":0},{"recorder_id":"transitions","accepted":0,"enqueued":0,"persisted":0,"explicitly_rejected":0,"queue_dropped":0,"worker_dropped":0,"write_errors":0,"partial_records":0,"remaining_queued":0,"remaining_in_progress":0}],"shutdown_complete":true,"artifacts":[{"path":"native_events/vector-events-0001.arc","size_bytes":30,"sha256":"c25eff00e8bb249634b7aed00a39a7e604b161c21b45b5242ba8dd5381344598"},{"path":"observations/vector-observations-0001.ard","size_bytes":29,"sha256":"c97e5170d710f0ea48ea5a66c81beda48b583bfb8a01afac35e1af57f72cd6eb"}]}"#;
const CHILD_FINAL_MAC: &str = "956a55f866c8d9fa000b55c013e9ff00e904ad929473e0a2bfa6fcce8eb4d8d5";
const CHILD_FINAL_BODY_SHA256: &str =
    "751384896fc925eb35b90073db26ccc643e44977ebe3cabedb9d4fd0739530e2";

const ARTIFACT_EVENTS_PATH: &str = "native_events/vector-events-0001.arc";
const ARTIFACT_EVENTS_BYTES: &[u8] = b"vector-artifact-native-events\n";
const ARTIFACT_EVENTS_SHA256: &str =
    "c25eff00e8bb249634b7aed00a39a7e604b161c21b45b5242ba8dd5381344598";
const ARTIFACT_OBSERVATIONS_PATH: &str = "observations/vector-observations-0001.ard";
const ARTIFACT_OBSERVATIONS_BYTES: &[u8] = b"vector-artifact-observations\n";
const ARTIFACT_OBSERVATIONS_SHA256: &str =
    "c97e5170d710f0ea48ea5a66c81beda48b583bfb8a01afac35e1af57f72cd6eb";

const EVENTS_RECORDS: u64 = 10;
const OBSERVATIONS_RECORDS: u64 = 240;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn key() -> [u8; 32] {
    hex_bytes(KEY_HEX)
}

fn hex_bytes<const N: usize>(text: &str) -> [u8; N] {
    let bytes = decode_hex(text, N, "test hex").expect("valid test hex");
    let mut out = [0u8; N];
    out.copy_from_slice(&bytes);
    out
}

fn repeated(value: u8) -> [u8; 32] {
    [value; 32]
}

fn full_message(body: &str, mac: &str) -> Vec<u8> {
    let mut message = body.to_string();
    assert!(message.ends_with('}'), "frozen body must end with a brace");
    message.pop();
    message.push_str(",\"mac\":\"");
    message.push_str(mac);
    message.push_str("\"}");
    message.into_bytes()
}

fn flip_hex(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    let first = chars.next().expect("non-empty hex");
    out.push(if first == '0' { '1' } else { '0' });
    out.extend(chars);
    out
}

fn frozen_start() -> Start {
    Start {
        session_id: hex_bytes(SESSION_HEX),
        challenge: hex_bytes(CHALLENGE_HEX),
        executable_sha256: repeated(0xaa),
        pid: 42,
        process_creation_filetime: 133_485_408_000_000_000,
        image_path: "C:/candidate/Retrocycles.exe".to_string(),
        launcher_nonce: repeated(0xbb),
    }
}

fn frozen_ready() -> Ready {
    Ready {
        session_id: hex_bytes(SESSION_HEX),
        challenge: hex_bytes(CHALLENGE_HEX),
        pid: 42,
        process_creation_filetime: 133_485_408_000_000_000,
        recorder_set: recorder_set(),
        initialized: true,
        recorder_build_id: repeated(0xcc),
    }
}

fn recorder_set() -> Vec<String> {
    [
        "native_events",
        "observations",
        "outcomes",
        "transition_links",
        "transitions",
    ]
    .iter()
    .map(|id| (*id).to_string())
    .collect()
}

fn accounting_row(id: &str, count: u64) -> Accounting {
    Accounting {
        recorder_id: id.to_string(),
        accepted: count,
        enqueued: count,
        persisted: count,
        explicitly_rejected: 0,
        queue_dropped: 0,
        worker_dropped: 0,
        write_errors: 0,
        partial_records: 0,
        remaining_queued: 0,
        remaining_in_progress: 0,
    }
}

fn frozen_artifacts() -> Vec<Artifact> {
    vec![
        Artifact {
            path: ARTIFACT_EVENTS_PATH.to_string(),
            size_bytes: ARTIFACT_EVENTS_BYTES.len() as u64,
            sha256: hex_bytes(ARTIFACT_EVENTS_SHA256),
        },
        Artifact {
            path: ARTIFACT_OBSERVATIONS_PATH.to_string(),
            size_bytes: ARTIFACT_OBSERVATIONS_BYTES.len() as u64,
            sha256: hex_bytes(ARTIFACT_OBSERVATIONS_SHA256),
        },
    ]
}

fn frozen_child_final() -> ChildFinal {
    ChildFinal {
        session_id: hex_bytes(SESSION_HEX),
        challenge: hex_bytes(CHALLENGE_HEX),
        pid: 42,
        process_creation_filetime: 133_485_408_000_000_000,
        capture_start_filetime: 133_485_408_100_000_000,
        capture_end_filetime: 133_485_413_100_000_000,
        recorder_set: recorder_set(),
        accounting: vec![
            accounting_row("native_events", EVENTS_RECORDS),
            accounting_row("observations", OBSERVATIONS_RECORDS),
            accounting_row("outcomes", 0),
            accounting_row("transition_links", 0),
            accounting_row("transitions", 0),
        ],
        shutdown_complete: true,
        artifacts: frozen_artifacts(),
    }
}

fn frozen_lifecycle() -> Vec<String> {
    [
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
    ]
    .iter()
    .map(|stage| (*stage).to_string())
    .collect()
}

fn frozen_evidence() -> Evidence {
    Evidence {
        session_id: hex_bytes(SESSION_HEX),
        challenge: hex_bytes(CHALLENGE_HEX),
        launcher_nonce: repeated(0xbb),
        pid: 42,
        process_creation_filetime: 133_485_408_000_000_000,
        image_path: "C:/candidate/Retrocycles.exe".to_string(),
        executable_sha256_pre: repeated(0xaa),
        executable_sha256_post: repeated(0xaa),
        process_exit_filetime: 133_485_413_200_000_000,
        process_exit_code: 0,
        lifecycle: frozen_lifecycle(),
        artifacts: frozen_artifacts(),
        key_envelope: KeyEnvelope::test_only_plaintext(&key()),
        receipt: None,
    }
}

/// A capture directory as the launcher would leave it.
struct Capture {
    messages: Vec<Vec<u8>>,
    raw_log: Option<Vec<u8>>,
    evidence: Option<Evidence>,
    evidence_bytes: Option<Vec<u8>>,
    artifacts: Vec<(String, Vec<u8>)>,
    write_log: bool,
}

impl Capture {
    fn verified() -> Self {
        Self {
            messages: vec![
                full_message(START_BODY, START_MAC),
                full_message(READY_BODY, READY_MAC),
                full_message(CHILD_FINAL_BODY, CHILD_FINAL_MAC),
            ],
            raw_log: None,
            evidence: Some(frozen_evidence()),
            evidence_bytes: None,
            artifacts: vec![
                (
                    ARTIFACT_EVENTS_PATH.to_string(),
                    ARTIFACT_EVENTS_BYTES.to_vec(),
                ),
                (
                    ARTIFACT_OBSERVATIONS_PATH.to_string(),
                    ARTIFACT_OBSERVATIONS_BYTES.to_vec(),
                ),
            ],
            write_log: true,
        }
    }

    fn replace_message(mut self, index: usize, body: &Body) -> Self {
        self.messages[index] = messages::sign_body(&key(), body).expect("sign message");
        self
    }

    fn write_to(&self, dir: &Path) {
        if self.write_log {
            let log = match &self.raw_log {
                Some(bytes) => bytes.clone(),
                None => {
                    let mut log = Vec::new();
                    for message in &self.messages {
                        log.extend_from_slice(&frames::encode_frame(message).expect("frame"));
                    }
                    log
                }
            };
            fs::write(dir.join(MESSAGE_LOG_FILE_NAME), log).expect("write message log");
        }
        if let Some(bytes) = &self.evidence_bytes {
            fs::write(dir.join(EVIDENCE_FILE_NAME), bytes).expect("write evidence");
        } else if let Some(evidence) = &self.evidence {
            let bytes = evidence::encode_evidence(evidence).expect("encode evidence");
            fs::write(dir.join(EVIDENCE_FILE_NAME), bytes).expect("write evidence");
        }
        for (path, bytes) in &self.artifacts {
            let full = dir.join(path);
            fs::create_dir_all(full.parent().expect("artifact parent")).expect("create dir");
            fs::write(full, bytes).expect("write artifact");
        }
    }
}

struct FixtureCounters;

impl RecordCounter for FixtureCounters {
    fn count_records(
        &self,
        path: &str,
        _bytes: &[u8],
        _session_id: &SessionId,
    ) -> Option<Result<u64, ProtoError>> {
        match path {
            ARTIFACT_EVENTS_PATH => Some(Ok(EVENTS_RECORDS)),
            ARTIFACT_OBSERVATIONS_PATH => Some(Ok(OBSERVATIONS_RECORDS)),
            _ => None,
        }
    }
}

struct ShortCounters;

impl RecordCounter for ShortCounters {
    fn count_records(
        &self,
        path: &str,
        _bytes: &[u8],
        _session_id: &SessionId,
    ) -> Option<Result<u64, ProtoError>> {
        match path {
            ARTIFACT_EVENTS_PATH => Some(Ok(EVENTS_RECORDS - 1)),
            ARTIFACT_OBSERVATIONS_PATH => Some(Ok(OBSERVATIONS_RECORDS)),
            _ => None,
        }
    }
}

struct RejectingCounters;

impl RecordCounter for RejectingCounters {
    fn count_records(
        &self,
        _path: &str,
        _bytes: &[u8],
        _session_id: &SessionId,
    ) -> Option<Result<u64, ProtoError>> {
        Some(Err(ProtoError::new(
            ReasonCode::Schema,
            "truncated record header".to_string(),
        )))
    }
}

static TEST_KEY: TestOnlyPlaintextUnprotector = TestOnlyPlaintextUnprotector;
static NO_KEY: NoKeyUnprotector = NoKeyUnprotector;
static FIXTURE_COUNTERS: FixtureCounters = FixtureCounters;
static SHORT_COUNTERS: ShortCounters = ShortCounters;
static REJECTING_COUNTERS: RejectingCounters = RejectingCounters;
static NO_COUNTERS: NoRecordCounters = NoRecordCounters;

fn verify_variant(
    capture: &Capture,
    key_unprotector: &dyn KeyUnprotector,
    counters: &dyn RecordCounter,
    expect_executable_sha256: Option<[u8; 32]>,
    expect_session_id: Option<[u8; 16]>,
) -> Report {
    let dir = TempDir::new().expect("temp dir");
    capture.write_to(dir.path());
    let config = VerifierConfig {
        key_unprotector,
        record_counters: counters,
        expect_executable_sha256,
        expect_session_id,
    };
    verify_capture(dir.path(), &config)
}

fn verify_ok(capture: &Capture) -> Report {
    verify_variant(capture, &TEST_KEY, &FIXTURE_COUNTERS, None, None)
}

fn has_code(report: &Report, code: ReasonCode) -> bool {
    report.findings.iter().any(|finding| finding.code == code)
}

fn assert_rejected(report: &Report, code: ReasonCode) {
    assert_eq!(report.status, Status::Rejected, "{}", report.to_human());
    assert!(
        has_code(report, code),
        "expected {} in\n{}",
        code.as_str(),
        report.to_human()
    );
}

fn assert_incomplete(report: &Report, code: ReasonCode) {
    assert_eq!(report.status, Status::Incomplete, "{}", report.to_human());
    assert!(
        has_code(report, code),
        "expected {} in\n{}",
        code.as_str(),
        report.to_human()
    );
}

// ---------------------------------------------------------------------------
// Frozen vectors
// ---------------------------------------------------------------------------

#[test]
fn start_vector_reproduces_frozen_literals() {
    let body = Body::Start(frozen_start());
    assert_eq!(START_BODY.len(), 426);
    assert_eq!(body.encode_body().expect("encode"), START_BODY);
    assert_eq!(
        mac::compute_hex(&key(), body.domain(), START_BODY.as_bytes()),
        START_MAC
    );

    let signed = messages::sign_body(&key(), &body).expect("sign");
    assert_eq!(signed, full_message(START_BODY, START_MAC));

    let decoded = messages::decode_message(&signed).expect("decode");
    assert_eq!(decoded.body, body);
    assert_eq!(decoded.mac, START_MAC);
    assert_eq!(decoded.body_bytes, START_BODY);
}

#[test]
fn ready_vector_reproduces_frozen_literals() {
    let body = Body::Ready(frozen_ready());
    assert_eq!(READY_BODY.len(), 409);
    assert_eq!(body.encode_body().expect("encode"), READY_BODY);
    assert_eq!(
        mac::compute_hex(&key(), body.domain(), READY_BODY.as_bytes()),
        READY_MAC
    );

    let signed = messages::sign_body(&key(), &body).expect("sign");
    assert_eq!(signed, full_message(READY_BODY, READY_MAC));

    let decoded = messages::decode_message(&signed).expect("decode");
    assert_eq!(decoded.body, body);
    assert_eq!(decoded.mac, READY_MAC);
    assert_eq!(decoded.body_bytes, READY_BODY);
}

#[test]
fn child_final_vector_reproduces_frozen_literals() {
    let body = Body::ChildFinal(frozen_child_final());
    assert_eq!(CHILD_FINAL_BODY.len(), 1823);
    assert_eq!(body.encode_body().expect("encode"), CHILD_FINAL_BODY);
    assert_eq!(
        mac::compute_hex(&key(), body.domain(), CHILD_FINAL_BODY.as_bytes()),
        CHILD_FINAL_MAC
    );

    let signed = messages::sign_body(&key(), &body).expect("sign");
    assert_eq!(signed, full_message(CHILD_FINAL_BODY, CHILD_FINAL_MAC));

    let decoded = messages::decode_message(&signed).expect("decode");
    assert_eq!(decoded.body, body);
    assert_eq!(decoded.mac, CHILD_FINAL_MAC);
    assert_eq!(decoded.body_bytes, CHILD_FINAL_BODY);
}

/// The frozen body digests are documented in the specification. Verified here
/// with `sha2::Sha256` exactly as the launcher measures artifacts.
#[test]
fn frozen_bodies_have_the_documented_digests() {
    use sha2::{Digest, Sha256};
    let digests = [
        (START_BODY, START_BODY_SHA256),
        (READY_BODY, READY_BODY_SHA256),
        (CHILD_FINAL_BODY, CHILD_FINAL_BODY_SHA256),
    ];
    for (body, expected) in digests {
        let mut hasher = Sha256::new();
        hasher.update(body.as_bytes());
        assert_eq!(encode_hex(&hasher.finalize()), expected);
    }
}

#[test]
fn a_tag_for_one_message_type_never_verifies_for_another() {
    let error = mac::verify(&key(), mac::DOMAIN_READY, START_BODY.as_bytes(), START_MAC)
        .expect_err("START tag must not verify under the READY domain");
    assert_eq!(error.code(), ReasonCode::Mac);

    let error = mac::verify(&key(), mac::DOMAIN_START, START_BODY.as_bytes(), READY_MAC)
        .expect_err("a READY tag must not verify as START");
    assert_eq!(error.code(), ReasonCode::Mac);
}

// ---------------------------------------------------------------------------
// End to end
// ---------------------------------------------------------------------------

#[test]
fn verified_capture_is_verified() {
    let report = verify_ok(&Capture::verified());
    assert_eq!(report.status, Status::Verified, "{}", report.to_human());
    assert!(report.findings.is_empty(), "{}", report.to_human());
    assert_eq!(report.exit_code(), 0);
    assert_eq!(report.message_types, vec!["START", "READY", "CHILD_FINAL"]);
    assert_eq!(report.session_id.as_deref(), Some(SESSION_HEX));
    assert_eq!(report.key_scheme.as_deref(), Some("test-only-plaintext"));
    assert_eq!(
        report.records_decoded,
        Some(EVENTS_RECORDS + OBSERVATIONS_RECORDS)
    );
    assert_eq!(report.artifacts.len(), 2);
    assert_eq!(report.artifacts[0].records, Some(EVENTS_RECORDS));
}

#[test]
fn report_json_is_canonical_and_carries_the_status() {
    let report = verify_ok(&Capture::verified());
    let json = report.to_json();
    let parsed = parse_json(json.as_bytes()).expect("report json parses");
    assert_eq!(to_canonical(&parsed).expect("re-encode"), json);
    assert!(json.contains("\"status\":\"VERIFIED\""));
    assert!(json.contains("\"findings\":[]"));
}

#[test]
fn rejected_and_incomplete_reports_use_distinct_exit_codes() {
    let mut capture = Capture::verified();
    capture.messages[0] = full_message(START_BODY, &flip_hex(START_MAC));
    let report = verify_ok(&capture);
    assert_eq!(report.exit_code(), 1);

    let report = verify_variant(&Capture::verified(), &NO_KEY, &FIXTURE_COUNTERS, None, None);
    assert_eq!(report.exit_code(), 3);
}

// ---------------------------------------------------------------------------
// Framing
// ---------------------------------------------------------------------------

#[test]
fn frame_round_trip_and_limits() {
    let payload = b"payload";
    let encoded = frames::encode_frame(payload).expect("encode");
    let decoded = frames::decode_frames(&encoded).expect("decode");
    assert_eq!(decoded, vec![&payload[..]]);

    assert!(frames::encode_frame(b"").is_err());
    let oversized = vec![0u8; frames::MAX_FRAME_BYTES + 1];
    assert!(frames::encode_frame(&oversized).is_err());
}

#[test]
fn truncated_log_is_rejected_as_a_frame_error() {
    let mut capture = Capture::verified();
    let mut log = Vec::new();
    for message in &capture.messages {
        log.extend_from_slice(&frames::encode_frame(message).expect("frame"));
    }
    log.truncate(log.len() - 5);
    capture.raw_log = Some(log);
    assert_rejected(&verify_ok(&capture), ReasonCode::Frame);
}

#[test]
fn oversized_zero_length_and_trailing_bytes_are_frame_errors() {
    for log in [
        {
            let mut log = ((frames::MAX_FRAME_BYTES + 1) as u32)
                .to_le_bytes()
                .to_vec();
            log.extend_from_slice(b"body");
            log
        },
        vec![0u8, 0, 0, 0],
        {
            let mut log = Vec::new();
            log.extend_from_slice(
                &frames::encode_frame(full_message(START_BODY, START_MAC).as_slice())
                    .expect("frame"),
            );
            log.push(0x01);
            log
        },
    ] {
        let mut capture = Capture::verified();
        capture.raw_log = Some(log);
        assert_rejected(&verify_ok(&capture), ReasonCode::Frame);
    }
}

// ---------------------------------------------------------------------------
// Message order and count
// ---------------------------------------------------------------------------

#[test]
fn out_of_order_messages_are_rejected() {
    let mut capture = Capture::verified();
    capture.messages.swap(0, 1);
    assert_rejected(&verify_ok(&capture), ReasonCode::MessageOrder);
}

#[test]
fn a_duplicated_message_is_rejected() {
    let mut capture = Capture::verified();
    capture
        .messages
        .insert(1, full_message(START_BODY, START_MAC));
    assert_rejected(&verify_ok(&capture), ReasonCode::MessageOrder);
}

// ---------------------------------------------------------------------------
// Canonical form
// ---------------------------------------------------------------------------

#[test]
fn non_canonical_bytes_are_rejected() {
    let space = START_BODY.replacen('{', "{ ", 1);
    let mut capture = Capture::verified();
    capture.messages[0] = full_message(&space, START_MAC);
    assert_rejected(&verify_ok(&capture), ReasonCode::Schema);
}

#[test]
fn an_extra_field_is_rejected() {
    let body = READY_BODY.replace(
        "\"initialized\":true",
        "\"initialized\":true,\"bogus\":true",
    );
    let mut capture = Capture::verified();
    capture.messages[1] = full_message(&body, READY_MAC);
    assert_rejected(&verify_ok(&capture), ReasonCode::Schema);
}

#[test]
fn an_out_of_order_field_is_rejected() {
    let body = READY_BODY
        .replace("\"pid\":42,", "")
        .replace("\"initialized\":true", "\"pid\":42,\"initialized\":true");
    let mut capture = Capture::verified();
    capture.messages[1] = full_message(&body, READY_MAC);
    assert_rejected(&verify_ok(&capture), ReasonCode::Schema);
}

#[test]
fn uppercase_hex_float_null_and_duplicate_keys_are_rejected() {
    let cases = [
        full_message(START_BODY, &START_MAC.to_uppercase()),
        full_message(
            &START_BODY.replacen("\"pid\":42", "\"pid\":42.0", 1),
            START_MAC,
        ),
        full_message(
            &CHILD_FINAL_BODY.replacen(
                "\"shutdown_complete\":true",
                "\"shutdown_complete\":null",
                1,
            ),
            CHILD_FINAL_MAC,
        ),
        full_message(
            &START_BODY.replacen("\"pid\":42", "\"pid\":42,\"pid\":43", 1),
            START_MAC,
        ),
    ];
    for message in cases {
        let mut capture = Capture::verified();
        capture.messages[0] = message;
        assert_rejected(&verify_ok(&capture), ReasonCode::Schema);
    }
}

#[test]
fn an_unsupported_protocol_version_is_rejected() {
    let body = READY_BODY.replacen("\"version\":1", "\"version\":2", 1);
    let mut capture = Capture::verified();
    capture.messages[1] = full_message(&body, READY_MAC);
    assert_rejected(&verify_ok(&capture), ReasonCode::Schema);
}

// ---------------------------------------------------------------------------
// Authentication and identity
// ---------------------------------------------------------------------------

#[test]
fn a_tampered_tag_is_rejected() {
    let mut capture = Capture::verified();
    capture.messages[2] = full_message(CHILD_FINAL_BODY, &flip_hex(CHILD_FINAL_MAC));
    assert_rejected(&verify_ok(&capture), ReasonCode::Mac);
}

#[test]
fn a_tag_signed_with_another_key_is_rejected() {
    let mut capture = Capture::verified();
    let mut other_key = key();
    other_key[0] ^= 0xff;
    capture.messages[1] =
        messages::sign_body(&other_key, &Body::Ready(frozen_ready())).expect("sign");
    assert_rejected(&verify_ok(&capture), ReasonCode::Mac);
}

#[test]
fn identity_mismatches_are_rejected() {
    let pid = Body::Ready(Ready {
        pid: 43,
        ..frozen_ready()
    });
    let session = Body::Start(Start {
        session_id: [9u8; 16],
        ..frozen_start()
    });
    let challenge = Body::Ready(Ready {
        challenge: [7u8; 32],
        ..frozen_ready()
    });
    let creation = Body::Ready(Ready {
        process_creation_filetime: 133_485_408_000_000_001,
        ..frozen_ready()
    });
    for (body, index, code) in [
        (pid, 1, ReasonCode::PidMismatch),
        (session, 0, ReasonCode::SessionMismatch),
        (challenge, 1, ReasonCode::ChallengeMismatch),
        (creation, 1, ReasonCode::ProcessCreationMismatch),
    ] {
        let capture = Capture::verified().replace_message(index, &body);
        assert_rejected(&verify_ok(&capture), code);
    }
}

#[test]
fn an_unexpected_session_or_executable_is_rejected() {
    let report = verify_variant(
        &Capture::verified(),
        &TEST_KEY,
        &FIXTURE_COUNTERS,
        None,
        Some([3u8; 16]),
    );
    assert_rejected(&report, ReasonCode::SessionMismatch);

    let report = verify_variant(
        &Capture::verified(),
        &TEST_KEY,
        &FIXTURE_COUNTERS,
        Some([4u8; 32]),
        None,
    );
    assert_rejected(&report, ReasonCode::ExecutableMismatch);
}

#[test]
fn ready_must_report_every_recorder_initialized() {
    let capture = Capture::verified().replace_message(
        1,
        &Body::Ready(Ready {
            initialized: false,
            ..frozen_ready()
        }),
    );
    assert_rejected(&verify_ok(&capture), ReasonCode::RecorderNotInitialized);

    let reordered = vec![
        "observations".to_string(),
        "native_events".to_string(),
        "outcomes".to_string(),
        "transition_links".to_string(),
        "transitions".to_string(),
    ];
    let capture = Capture::verified().replace_message(
        1,
        &Body::Ready(Ready {
            recorder_set: reordered,
            ..frozen_ready()
        }),
    );
    assert_rejected(&verify_ok(&capture), ReasonCode::RecorderSet);
}

// ---------------------------------------------------------------------------
// Accounting
// ---------------------------------------------------------------------------

#[test]
fn an_accounting_equation_violation_is_rejected() {
    let mut final_message = frozen_child_final();
    final_message.accounting[0].accepted = EVENTS_RECORDS + 1;
    let capture = Capture::verified().replace_message(2, &Body::ChildFinal(final_message));
    let report = verify_ok(&capture);
    assert_rejected(&report, ReasonCode::AccountingEquation);
}

#[test]
fn accounting_losses_make_the_capture_incomplete_not_verified() {
    let mut final_message = frozen_child_final();
    final_message.accounting[0].worker_dropped = 1;
    final_message.accounting[0].persisted = EVENTS_RECORDS - 1;
    final_message.accounting[0].accepted = EVENTS_RECORDS;
    final_message.accounting[0].enqueued = EVENTS_RECORDS;
    let capture = Capture::verified().replace_message(2, &Body::ChildFinal(final_message));
    let report = verify_variant(&capture, &TEST_KEY, &NO_COUNTERS, None, None);
    assert_incomplete(&report, ReasonCode::AccountingLosses);
}

#[test]
fn an_unfinished_shutdown_is_incomplete() {
    let mut final_message = frozen_child_final();
    final_message.shutdown_complete = false;
    let capture = Capture::verified().replace_message(2, &Body::ChildFinal(final_message));
    assert_incomplete(&verify_ok(&capture), ReasonCode::ShutdownIncomplete);
}

#[test]
fn a_capture_window_before_process_creation_is_rejected() {
    let mut final_message = frozen_child_final();
    final_message.capture_start_filetime = 133_485_407_000_000_000;
    let capture = Capture::verified().replace_message(2, &Body::ChildFinal(final_message));
    assert_rejected(&verify_ok(&capture), ReasonCode::TimestampOrder);
}

// ---------------------------------------------------------------------------
// Artifacts
// ---------------------------------------------------------------------------

#[test]
fn an_artifact_hash_mismatch_is_rejected() {
    let mut capture = Capture::verified();
    capture.artifacts[0].1 = b"vector-artifact-native-EVENTS\n".to_vec();
    let report = verify_ok(&capture);
    assert_rejected(&report, ReasonCode::ArtifactHash);
}

#[test]
fn an_artifact_size_mismatch_is_rejected() {
    let mut capture = Capture::verified();
    capture.artifacts[0].1 = b"vector-artifact-native-events\nextra".to_vec();
    assert_rejected(&verify_ok(&capture), ReasonCode::ArtifactSize);
}

#[test]
fn a_missing_artifact_is_rejected() {
    let mut capture = Capture::verified();
    capture.artifacts.remove(0);
    assert_rejected(&verify_ok(&capture), ReasonCode::ArtifactMissing);
}

#[test]
fn an_escaping_artifact_path_is_rejected() {
    let mut final_message = frozen_child_final();
    final_message.artifacts[0].path = "../escape.arc".to_string();
    let capture = Capture::verified().replace_message(2, &Body::ChildFinal(final_message));
    assert_rejected(&verify_ok(&capture), ReasonCode::ArtifactPathEscape);
}

// ---------------------------------------------------------------------------
// Launcher receipt
// ---------------------------------------------------------------------------

#[test]
fn evidence_and_final_inventory_must_agree() {
    let mut evidence = frozen_evidence();
    evidence.artifacts[0].size_bytes += 1;
    let capture = Capture {
        evidence: Some(evidence),
        ..Capture::verified()
    };
    assert_rejected(&verify_ok(&capture), ReasonCode::EvidenceMismatch);
}

#[test]
fn an_exit_time_before_the_window_end_is_rejected() {
    let evidence = Evidence {
        process_exit_filetime: 133_485_413_000_000_000,
        ..frozen_evidence()
    };
    let capture = Capture {
        evidence: Some(evidence),
        ..Capture::verified()
    };
    assert_rejected(&verify_ok(&capture), ReasonCode::ReceiptMismatch);
}

#[test]
fn an_executable_that_changed_during_the_run_is_rejected() {
    let evidence = Evidence {
        executable_sha256_post: repeated(0xdd),
        ..frozen_evidence()
    };
    let capture = Capture {
        evidence: Some(evidence),
        ..Capture::verified()
    };
    assert_rejected(&verify_ok(&capture), ReasonCode::ExecutableMismatch);
}

#[test]
fn evidence_identity_must_match_start() {
    for evidence in [
        Evidence {
            pid: 43,
            ..frozen_evidence()
        },
        Evidence {
            launcher_nonce: repeated(0xee),
            ..frozen_evidence()
        },
        Evidence {
            image_path: "C:/candidate/Other.exe".to_string(),
            ..frozen_evidence()
        },
    ] {
        let capture = Capture {
            evidence: Some(evidence),
            ..Capture::verified()
        };
        let report = verify_ok(&capture);
        assert_eq!(report.status, Status::Rejected, "{}", report.to_human());
    }
}

#[test]
fn a_missing_or_incomplete_lifecycle_is_reported() {
    let mut evidence = frozen_evidence();
    evidence
        .lifecycle
        .retain(|stage| stage.as_str() != "FINAL_AUTHENTICATED");
    let capture = Capture {
        evidence: Some(evidence),
        ..Capture::verified()
    };
    assert_incomplete(&verify_ok(&capture), ReasonCode::LifecycleNarration);

    let mut evidence = frozen_evidence();
    evidence.lifecycle.push("TELEPORTED".to_string());
    let capture = Capture {
        evidence: Some(evidence),
        ..Capture::verified()
    };
    assert_rejected(&verify_ok(&capture), ReasonCode::LifecycleNarration);
}

#[test]
fn missing_or_non_canonical_evidence_is_reported() {
    let capture = Capture {
        evidence: None,
        ..Capture::verified()
    };
    assert_incomplete(&verify_ok(&capture), ReasonCode::EvidenceMissing);

    let mut bytes = evidence::encode_evidence(&frozen_evidence()).expect("encode");
    let text = String::from_utf8(bytes.clone()).expect("utf-8");
    bytes = text.replacen('{', "{ ", 1).into_bytes();
    let capture = Capture {
        evidence_bytes: Some(bytes),
        ..Capture::verified()
    };
    assert_rejected(&verify_ok(&capture), ReasonCode::EvidenceSchema);
}

#[test]
fn an_unknown_trust_boundary_is_rejected() {
    let text = String::from_utf8(evidence::encode_evidence(&frozen_evidence()).expect("encode"))
        .expect("utf-8");
    let bytes = text
        .replace("local_windows_development", "remote_hardware_attestation")
        .into_bytes();
    let capture = Capture {
        evidence_bytes: Some(bytes),
        ..Capture::verified()
    };
    assert_rejected(&verify_ok(&capture), ReasonCode::EvidenceSchema);
}

// ---------------------------------------------------------------------------
// Key handling and record counts
// ---------------------------------------------------------------------------

#[test]
fn a_portable_build_without_a_key_provider_is_incomplete() {
    let report = verify_variant(&Capture::verified(), &NO_KEY, &FIXTURE_COUNTERS, None, None);
    assert_incomplete(&report, ReasonCode::KeyUnprotectUnavailable);
}

#[test]
fn a_dpapi_envelope_without_a_windows_provider_is_incomplete() {
    let evidence = Evidence {
        key_envelope: KeyEnvelope::dpapi_current_user(vec![0xde, 0xad, 0xbe, 0xef]),
        ..frozen_evidence()
    };
    let capture = Capture {
        evidence: Some(evidence),
        ..Capture::verified()
    };
    let report = verify_variant(&capture, &TEST_KEY, &FIXTURE_COUNTERS, None, None);
    assert_incomplete(&report, ReasonCode::KeyUnprotectUnavailable);
}

#[test]
fn without_a_record_decoder_the_capture_is_incomplete() {
    let report = verify_variant(&Capture::verified(), &TEST_KEY, &NO_COUNTERS, None, None);
    assert_incomplete(&report, ReasonCode::PersistedCountUnverified);
    assert_eq!(report.records_decoded, None);
}

#[test]
fn decoded_counts_must_equal_the_accounting_row() {
    let report = verify_variant(&Capture::verified(), &TEST_KEY, &SHORT_COUNTERS, None, None);
    assert_rejected(&report, ReasonCode::PersistedCountMismatch);
}

#[test]
fn an_artifact_that_does_not_decode_is_rejected() {
    let report = verify_variant(
        &Capture::verified(),
        &TEST_KEY,
        &REJECTING_COUNTERS,
        None,
        None,
    );
    assert_rejected(&report, ReasonCode::Schema);
}

#[test]
fn a_missing_message_log_is_incomplete() {
    let capture = Capture {
        write_log: false,
        ..Capture::verified()
    };
    assert_incomplete(&verify_ok(&capture), ReasonCode::Io);
}

// ---------------------------------------------------------------------------
// Real fixture: artifacts encoded by the actual stream recorders
// ---------------------------------------------------------------------------

const REAL_SESSION_HEX: &str = "42010101010101010101010101010142";

fn real_observation(tick: u64, generation: u64) -> OwnedRecord {
    let round = generation as u32; // a new generation must also open a new round
    let corners = [(0., 0.), (64., 0.), (64., 64.), (0., 64.)];
    let walls: Vec<ArenaWallSegment> = (0..4)
        .map(|i| ArenaWallSegment {
            start: ArenaCoord {
                x: corners[i].0,
                y: corners[i].1,
            },
            end: ArenaCoord {
                x: corners[(i + 1) % 4].0,
                y: corners[(i + 1) % 4].1,
            },
            height: 1.,
            obstacle: 1,
            owner_id: 0,
            team_id: 0,
            creation_tick: 0,
            segment_id: i as u64 + 1,
        })
        .collect();
    let mut players = [ArenaPlayerState {
        player_id: 7,
        team_id: 1,
        position: ArenaCoord { x: 24., y: 24. },
        direction: ArenaCoord { x: 1., y: 0. },
        speed: 10.,
        face_index: 0,
        flags: 0xb,
        round_number: round,
        last_turn_tick: 0,
        reserved: [0, 0, 0],
    }];
    let players = &mut players[..];
    let observation = ArenaObservation {
        abi_version: ARENA_OBSERVATION_ABI_VERSION,
        generation,
        capture_tick: tick,
        bounds: ArenaBounds {
            min: ArenaCoord { x: 0., y: 0. },
            max: ArenaCoord { x: 64., y: 64. },
        },
        game_state: ArenaGameState {
            round_number: round,
            round_tick: tick,
            game_mode: 0,
            alive_players: players.len() as u32,
            total_players: players.len() as u32,
            arena_area: 4096.,
            reserved: [0; 4],
        },
        walls: walls.as_ptr(),
        wall_count: walls.len(),
        players: players.as_ptr(),
        player_count: players.len(),
        reserved: [0, 0, 0, 0],
    };
    // Safe: the pointers above point at locals that outlive the call.
    unsafe { OwnedRecord::from_observation(&observation) }.expect("valid observation")
}

/// Builds real artifacts with the stream encoders: two native events bound to
/// the session, two observations (a format with no session field), and one
/// record each for outcomes, transition_links and transitions. Returns the
/// artifacts as `(path, bytes)` plus the decoded record count per recorder.
/// One encoded stream artifact plus its recorder's decoded record count.
type RealArtifacts = (Vec<(String, Vec<u8>)>, Vec<(&'static str, u64)>);

fn real_artifacts(session: SessionId) -> RealArtifacts {
    let events_dir = TempDir::new().expect("temp dir for encoders");
    let mut recorder =
        native_stream::NativeEventRecorder::start(events_dir.path().to_path_buf(), session)
            .expect("start native event recorder");
    for (tick, generation, source_tick) in [(11_u64, 2_u64, 9_u64), (31, 3, 29)] {
        recorder.emit(NativeEventInput {
            kind: KIND_ACTION,
            generation,
            round: 3,
            player_id: 4,
            callback_tick: tick,
            source_observation_tick: source_tick,
            source_observation_generation: generation,
            value: -1,
            action_source: 2,
            attribution_state: native_stream::ATTRIBUTION_DIRECT,
            ..NativeEventInput::default()
        });
    }
    recorder.finish();
    let events = fs::read(events_dir.path().join(native_stream::FILE_NAME))
        .expect("read native event stream");

    let mut observations = Vec::new();
    retrocycles_arena_bridge::route_sequence::write_sequence(
        &mut observations,
        &[real_observation(100, 1), real_observation(200, 2)],
    )
    .expect("write observation sequence");

    let outcome_chunk = retrocycles_arena_bridge::outcome_record::encode_chunk(
        &OutcomeChunkHeader::new(1, 300, 300, false),
        &[OutcomeEvent {
            session_id: session,
            ..OutcomeEvent::default()
        }],
    )
    .expect("encode outcome chunk");
    let transition_chunk = retrocycles_arena_bridge::transition_record::encode_chunk(
        &TransitionChunkHeader::new(1, 400, 400, false),
        &[TransitionRecord {
            session_id: session,
            ..TransitionRecord::default()
        }],
    )
    .expect("encode transition chunk");
    let link_chunk = retrocycles_arena_bridge::transition_link_record::encode_chunk(
        &TransitionLinkChunkHeader::new(1, 500, 500, false),
        &[TransitionLinkRecord {
            session_id: session,
            ..TransitionLinkRecord::default()
        }],
    )
    .expect("encode transition link chunk");

    (
        vec![
            (
                format!("native_events/{}", native_stream::FILE_NAME),
                events,
            ),
            ("observations/chunk-0000.arnrou01".to_string(), observations),
            ("outcomes/chunk-0000.outcomv01".to_string(), outcome_chunk),
            (
                "transition_links/chunk-0000.transl01".to_string(),
                link_chunk,
            ),
            (
                "transitions/chunk-0000.trnsv01".to_string(),
                transition_chunk,
            ),
        ],
        vec![
            ("native_events", 2),
            ("observations", 2),
            ("outcomes", 1),
            ("transition_links", 1),
            ("transitions", 1),
        ],
    )
}

/// A capture whose artifacts come from the real recorders and whose messages
/// are signed with the test key. `claimed_session` lets a test diverge the
/// authenticated session from the one the artifacts were encoded under.
fn real_capture(claimed_session: SessionId) -> Capture {
    let (artifacts, counts) = real_artifacts(hex_bytes(REAL_SESSION_HEX));
    let hashed: Vec<Artifact> = artifacts
        .iter()
        .map(|(path, bytes)| Artifact {
            path: path.clone(),
            size_bytes: bytes.len() as u64,
            sha256: {
                let mut hasher = Sha256::new();
                hasher.update(bytes);
                hasher.finalize().into()
            },
        })
        .collect();
    let accounting = RECORDER_IDS
        .iter()
        .map(|id| {
            accounting_row(
                id,
                counts
                    .iter()
                    .find(|(recorder, _)| *recorder == *id)
                    .map(|(_, count)| *count)
                    .unwrap_or(0),
            )
        })
        .collect();

    let start = Start {
        session_id: claimed_session,
        ..frozen_start()
    };
    let ready = Ready {
        session_id: claimed_session,
        ..frozen_ready()
    };
    let child_final = ChildFinal {
        session_id: claimed_session,
        accounting,
        artifacts: hashed.clone(),
        ..frozen_child_final()
    };
    let evidence = Evidence {
        session_id: claimed_session,
        artifacts: hashed,
        ..frozen_evidence()
    };
    Capture {
        messages: vec![
            messages::sign_body(&key(), &Body::Start(start)).expect("sign start"),
            messages::sign_body(&key(), &Body::Ready(ready)).expect("sign ready"),
            messages::sign_body(&key(), &Body::ChildFinal(child_final)).expect("sign child final"),
        ],
        evidence: Some(evidence),
        artifacts,
        ..Capture::verified()
    }
}

#[test]
fn the_built_in_decoders_accept_real_encoder_output() {
    let session = hex_bytes(REAL_SESSION_HEX);
    let (artifacts, _) = real_artifacts(session);
    for (path, bytes) in &artifacts {
        let decoded = decode_stream(path, bytes, &session).expect(path);
        let expected_bound = !path.starts_with("observations/");
        assert_eq!(
            matches!(decoded, StreamDecode::Bound(_)),
            expected_bound,
            "{path}"
        );
    }
}

#[test]
fn the_built_in_decoders_reject_a_foreign_session_per_record() {
    let session = hex_bytes(REAL_SESSION_HEX);
    let other = hex_bytes("43020202020202020202020202020243");
    let (artifacts, _) = real_artifacts(session);
    for (path, bytes) in &artifacts {
        if path.starts_with("observations/") {
            continue; // no session field: documented limitation
        }
        let error = decode_stream(path, bytes, &other).expect_err(path);
        assert_eq!(error.code(), ReasonCode::SessionMismatch, "{path}");
    }
}

#[test]
fn a_real_capture_verifies_end_to_end() {
    let report = verify_variant(
        &real_capture(hex_bytes(REAL_SESSION_HEX)),
        &TEST_KEY,
        &BuiltInDecoders,
        None,
        None,
    );
    assert_eq!(report.status, Status::Verified, "{}", report.to_human());
    assert_eq!(report.records_decoded, Some(7));
}

#[test]
fn a_real_capture_with_a_divergent_session_is_rejected() {
    let encoded_session: SessionId = hex_bytes(REAL_SESSION_HEX);
    let claimed: SessionId = hex_bytes("44030303030303030303030303030344");
    let report = verify_variant(
        &real_capture(claimed),
        &TEST_KEY,
        &BuiltInDecoders,
        None,
        None,
    );
    assert_eq!(report.status, Status::Rejected, "{}", report.to_human());
    assert!(
        report
            .findings
            .iter()
            .any(|finding| finding.code == ReasonCode::SessionMismatch
                && finding.detail.contains(&encode_hex(&encoded_session))),
        "{}",
        report.to_human()
    );
}

/// A stream that the child reports as persisted with no artifact on disk is a
/// contradiction: rejected, not excused. The missing-file check fires before
/// the count comparison, so the reason is E_ARTIFACT_MISSING, and the finding
/// names the stream.
#[test]
fn a_persisted_stream_without_an_artifact_is_rejected() {
    let mut capture = real_capture(hex_bytes(REAL_SESSION_HEX));
    capture
        .artifacts
        .retain(|(path, _)| !path.starts_with("observations/"));
    let report = verify_variant(&capture, &TEST_KEY, &BuiltInDecoders, None, None);
    assert_rejected(&report, ReasonCode::ArtifactMissing);
    assert!(report.to_human().contains("observations"));
}

/// A recorder that legitimately persisted nothing may ship no artifact: the
/// same real fixture, but with only native events and observations recorded
/// and zero rows for the other three recorders, stays VERIFIED.
#[test]
fn a_zero_record_stream_without_an_artifact_stays_verified() {
    let session = hex_bytes(REAL_SESSION_HEX);
    let (all_artifacts, _) = real_artifacts(session);
    let (artifacts, _): RealArtifacts = {
        let mut kept = Vec::new();
        for (path, bytes) in all_artifacts {
            if path.starts_with("native_events/") || path.starts_with("observations/") {
                kept.push((path, bytes));
            }
        }
        (kept, vec![])
    };
    let hashed: Vec<Artifact> = artifacts
        .iter()
        .map(|(path, bytes)| Artifact {
            path: path.clone(),
            size_bytes: bytes.len() as u64,
            sha256: {
                let mut hasher = Sha256::new();
                hasher.update(bytes);
                hasher.finalize().into()
            },
        })
        .collect();
    let accounting = RECORDER_IDS
        .iter()
        .map(|id: &&str| {
            accounting_row(
                id,
                match *id {
                    "native_events" => 2_u64,
                    "observations" => 2_u64,
                    _ => 0_u64,
                },
            )
        })
        .collect();
    let child_final = ChildFinal {
        session_id: session,
        accounting,
        artifacts: hashed.clone(),
        ..frozen_child_final()
    };
    let evidence = Evidence {
        session_id: session,
        artifacts: hashed,
        ..frozen_evidence()
    };
    let capture = Capture {
        messages: vec![
            messages::sign_body(
                &key(),
                &Body::Start(Start {
                    session_id: session,
                    ..frozen_start()
                }),
            )
            .expect("sign start"),
            messages::sign_body(
                &key(),
                &Body::Ready(Ready {
                    session_id: session,
                    ..frozen_ready()
                }),
            )
            .expect("sign ready"),
            messages::sign_body(&key(), &Body::ChildFinal(child_final)).expect("sign child final"),
        ],
        evidence: Some(evidence),
        artifacts,
        ..Capture::verified()
    };
    let report = verify_variant(&capture, &TEST_KEY, &BuiltInDecoders, None, None);
    assert_eq!(report.status, Status::Verified, "{}", report.to_human());
    assert_eq!(report.records_decoded, Some(4));
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[cfg(feature = "c01-capture-verify")]
mod cli {
    use std::process::Command;

    use super::*;

    const BIN: &str = env!("CARGO_BIN_EXE_c01-capture-verify");

    fn run(args: &[&str]) -> std::process::Output {
        Command::new(BIN)
            .args(args)
            .output()
            .expect("run c01-capture-verify")
    }

    #[test]
    fn help_and_version_exit_zero() {
        for flag in ["--help", "-h", "--version", "-V"] {
            let output = run(&[flag]);
            assert_eq!(output.status.code(), Some(0), "{flag}");
            assert!(!output.stdout.is_empty(), "{flag}");
        }
        let help = String::from_utf8(run(&["--help"]).stdout).expect("utf-8");
        assert!(help.contains("EXIT CODES"));
        assert!(help.contains("--capture <DIR>"));
        assert!(help.contains("EXAMPLES"));
    }

    #[test]
    fn usage_errors_exit_two() {
        for args in [
            vec![],
            vec!["--capture"],
            vec!["--capture", ".", "--bogus"],
            vec!["--capture", ".", "--expect-executable-sha256", "zz"],
            vec!["--capture", ".", "--expect-session-id", "00"],
            vec!["stray"],
        ] {
            let output = run(&args);
            assert_eq!(output.status.code(), Some(2), "{args:?}");
            assert!(
                output.stdout.is_empty(),
                "usage errors must not print a verdict"
            );
        }
    }

    /// The frozen-vector fixture's artifact bytes are placeholders, so with the
    /// real decoders wired the CLI must reject them as schema violations rather
    /// than claim any count. (The previously reported INCOMPLETE exit for this
    /// fixture is superseded: the CLI now ships the built-in decoders.)
    #[test]
    fn the_placeholder_fixture_is_schema_rejected_by_the_cli() {
        let dir = TempDir::new().expect("temp dir");
        Capture::verified().write_to(dir.path());
        let output = run(&[
            "--capture",
            dir.path().to_str().expect("utf-8 path"),
            "--allow-test-key-source",
            "--json",
        ]);
        let stdout = String::from_utf8(output.stdout.clone()).expect("utf-8");
        assert_eq!(output.status.code(), Some(1), "{stdout}");
        assert!(stdout.contains("\"status\":\"REJECTED\""));
        assert!(stdout.contains("E_SCHEMA"));
        assert_eq!(stdout.trim_end().lines().count(), 1, "json is one line");
    }

    /// The real fixture, built with the actual stream recorders, verifies end
    /// to end from the command line and reports every decoded record.
    #[test]
    fn a_real_capture_exits_zero_with_json() {
        let dir = TempDir::new().expect("temp dir");
        real_capture(hex_bytes(REAL_SESSION_HEX)).write_to(dir.path());
        let output = run(&[
            "--capture",
            dir.path().to_str().expect("utf-8 path"),
            "--allow-test-key-source",
            "--json",
        ]);
        let stdout = String::from_utf8(output.stdout.clone()).expect("utf-8");
        assert_eq!(output.status.code(), Some(0), "{stdout}");
        assert!(stdout.contains("\"status\":\"VERIFIED\""));
        assert!(stdout.contains("\"records_decoded\":7"));
        assert_eq!(stdout.trim_end().lines().count(), 1, "json is one line");
    }

    #[test]
    fn rejected_capture_exits_one() {
        let dir = TempDir::new().expect("temp dir");
        let mut capture = Capture::verified();
        capture.messages[0] = full_message(START_BODY, &flip_hex(START_MAC));
        capture.write_to(dir.path());
        let output = run(&[
            "--capture",
            dir.path().to_str().expect("utf-8 path"),
            "--allow-test-key-source",
        ]);
        let stdout = String::from_utf8(output.stdout).expect("utf-8");
        assert_eq!(output.status.code(), Some(1), "{stdout}");
        assert!(stdout.starts_with("status: REJECTED"));
        assert!(stdout.contains("E_MAC"));
    }

    #[test]
    fn a_dpapi_capture_without_the_windows_provider_exits_three() {
        let dir = TempDir::new().expect("temp dir");
        let evidence = Evidence {
            key_envelope: KeyEnvelope::dpapi_current_user(vec![1, 2, 3, 4]),
            ..frozen_evidence()
        };
        let capture = Capture {
            evidence: Some(evidence),
            ..Capture::verified()
        };
        capture.write_to(dir.path());
        let output = run(&[
            "--capture",
            dir.path().to_str().expect("utf-8 path"),
            "--json",
        ]);
        let stdout = String::from_utf8(output.stdout).expect("utf-8");
        // The placeholder artifacts are schema-rejected by the built-in
        // decoders, and a rejection dominates the exit code. The assertion
        // that matters is unchanged: the DPAPI envelope still reports its
        // own INCOMPLETE finding instead of being silently skipped.
        assert_eq!(output.status.code(), Some(1), "{stdout}");
        assert!(stdout.contains("E_KEY_UNPROTECT_UNAVAILABLE"));
        assert!(stdout.contains("E_SCHEMA"));
    }

    #[test]
    fn the_cli_never_writes_into_the_capture() {
        let dir = TempDir::new().expect("temp dir");
        Capture::verified().write_to(dir.path());
        let before = fs::read_dir(dir.path()).expect("read dir").count();
        let output = run(&[
            "--capture",
            dir.path().to_str().expect("utf-8 path"),
            "--allow-test-key-source",
        ]);
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(fs::read_dir(dir.path()).expect("read dir").count(), before);
    }
}
