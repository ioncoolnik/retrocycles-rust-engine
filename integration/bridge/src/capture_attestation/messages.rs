//! START, READY and CHILD_FINAL messages.
//!
//! Each message is one canonical JSON object whose final field is `mac`, the
//! lowercase-hex HMAC-SHA256 tag over the canonical body that precedes it.
//! Decoding parses the object under the canonical rules, removes the tag, and
//! requires the re-encoded body to reproduce the received bytes exactly, so a
//! pasted field, an escaped alternative, or a reordered key cannot survive.
//!
//! `CHILD_FINAL` is authored by the child process while it is still alive. It
//! therefore cannot report its own exit time or exit code: those facts come from
//! the launcher receipt in [`crate::capture_attestation::evidence`].

use crate::capture_attestation::codec::{
    self, Fields, Json, decode_hex, encode_hex, expect_array, expect_bool, expect_str, expect_u32,
    expect_u64,
};
use crate::capture_attestation::mac::{
    self, DOMAIN_CHILD_FINAL, DOMAIN_READY, DOMAIN_START, KEY_BYTES,
};
use crate::capture_attestation::{PROTOCOL_VERSION, ProtoError, RECORDER_IDS, ReasonCode, fail};

/// Longest accepted artifact path, in bytes.
pub const MAX_ARTIFACT_PATH_BYTES: usize = 512;

/// Session identifier length.
pub const SESSION_ID_BYTES: usize = 16;

/// Challenge, SHA-256 and nonce length.
pub const HASH_BYTES: usize = 32;

pub type SessionId = [u8; SESSION_ID_BYTES];
pub type Hash = [u8; HASH_BYTES];

/// The launcher's first message, read by the child at startup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    pub session_id: SessionId,
    pub challenge: Hash,
    pub executable_sha256: Hash,
    pub pid: u32,
    pub process_creation_filetime: u64,
    pub image_path: String,
    pub launcher_nonce: Hash,
}

/// The child's readiness record: every recorder exists and is initialized.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ready {
    pub session_id: SessionId,
    pub challenge: Hash,
    pub pid: u32,
    pub process_creation_filetime: u64,
    pub recorder_set: Vec<String>,
    pub initialized: bool,
    pub recorder_build_id: Hash,
}

/// One recorder's accounting row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accounting {
    pub recorder_id: String,
    pub accepted: u64,
    pub enqueued: u64,
    pub persisted: u64,
    pub explicitly_rejected: u64,
    pub queue_dropped: u64,
    pub worker_dropped: u64,
    pub write_errors: u64,
    pub partial_records: u64,
    pub remaining_queued: u64,
    pub remaining_in_progress: u64,
}

impl Accounting {
    /// `accepted = persisted + explicitly_rejected + queue_dropped + worker_dropped
    /// + write_errors + partial_records + remaining_queued + remaining_in_progress`
    pub fn accepted_is_fully_accounted(&self) -> bool {
        let accounted = self.persisted
            + self.explicitly_rejected
            + self.queue_dropped
            + self.worker_dropped
            + self.write_errors
            + self.partial_records
            + self.remaining_queued
            + self.remaining_in_progress;
        self.accepted == accounted
    }

    /// `enqueued = persisted + worker_dropped + write_errors + remaining_queued`
    pub fn enqueued_is_fully_accounted(&self) -> bool {
        let accounted =
            self.persisted + self.worker_dropped + self.write_errors + self.remaining_queued;
        self.enqueued == accounted
    }

    /// True when any row field reports loss or an outstanding record.
    pub fn reports_loss(&self) -> bool {
        self.explicitly_rejected > 0
            || self.queue_dropped > 0
            || self.worker_dropped > 0
            || self.write_errors > 0
            || self.partial_records > 0
            || self.remaining_queued > 0
            || self.remaining_in_progress > 0
    }
}

/// One persisted artifact as the child reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artifact {
    pub path: String,
    pub size_bytes: u64,
    pub sha256: Hash,
}

/// The child's final message, authored before the process exits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildFinal {
    pub session_id: SessionId,
    pub challenge: Hash,
    pub pid: u32,
    pub process_creation_filetime: u64,
    pub capture_start_filetime: u64,
    pub capture_end_filetime: u64,
    pub recorder_set: Vec<String>,
    pub accounting: Vec<Accounting>,
    pub shutdown_complete: bool,
    pub artifacts: Vec<Artifact>,
}

/// A protocol message body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    Start(Start),
    Ready(Ready),
    ChildFinal(ChildFinal),
}

impl Body {
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Start(_) => "START",
            Self::Ready(_) => "READY",
            Self::ChildFinal(_) => "CHILD_FINAL",
        }
    }

    pub fn domain(&self) -> &'static str {
        match self {
            Self::Start(_) => DOMAIN_START,
            Self::Ready(_) => DOMAIN_READY,
            Self::ChildFinal(_) => DOMAIN_CHILD_FINAL,
        }
    }

    pub fn session_id(&self) -> SessionId {
        match self {
            Self::Start(start) => start.session_id,
            Self::Ready(ready) => ready.session_id,
            Self::ChildFinal(final_message) => final_message.session_id,
        }
    }

    pub fn challenge(&self) -> Hash {
        match self {
            Self::Start(start) => start.challenge,
            Self::Ready(ready) => ready.challenge,
            Self::ChildFinal(final_message) => final_message.challenge,
        }
    }

    pub fn pid(&self) -> u32 {
        match self {
            Self::Start(start) => start.pid,
            Self::Ready(ready) => ready.pid,
            Self::ChildFinal(final_message) => final_message.pid,
        }
    }

    pub fn process_creation_filetime(&self) -> u64 {
        match self {
            Self::Start(start) => start.process_creation_filetime,
            Self::Ready(ready) => ready.process_creation_filetime,
            Self::ChildFinal(final_message) => final_message.process_creation_filetime,
        }
    }

    /// Encodes the canonical body without the `mac` field.
    pub fn encode_body(&self) -> Result<String, ProtoError> {
        let value = match self {
            Self::Start(start) => encode_start(start)?,
            Self::Ready(ready) => encode_ready(ready)?,
            Self::ChildFinal(final_message) => encode_child_final(final_message)?,
        };
        codec::to_canonical(&value)
    }
}

/// A decoded message: body, tag and the exact canonical body bytes that were signed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoded {
    pub body: Body,
    pub mac: String,
    pub body_bytes: String,
}

/// Decodes one message frame payload.
pub fn decode_message(bytes: &[u8]) -> Result<Decoded, ProtoError> {
    let value = codec::parse(bytes)?;
    let entries = match &value {
        Json::Object(entries) => entries,
        _ => return fail(ReasonCode::Schema, "message must be a JSON object"),
    };
    let (mac_key, mac_value) = match entries.last() {
        Some(entry) => entry,
        None => return fail(ReasonCode::Schema, "message object is empty"),
    };
    if mac_key != "mac" {
        return fail(
            ReasonCode::Schema,
            format!("message must end with the \"mac\" field, found \"{mac_key}\""),
        );
    }
    let mac_text = expect_str(mac_value, "mac")?;
    decode_hex(mac_text, mac::TAG_BYTES, "mac")?;

    let body_value = Json::Object(entries[..entries.len() - 1].to_vec());
    let reencoded = codec::to_canonical(&value)?;
    if reencoded.as_bytes() != bytes {
        return fail(
            ReasonCode::Schema,
            "message is not canonical: re-encoding changed the bytes",
        );
    }
    let body_bytes = codec::to_canonical(&body_value)?;
    let body = decode_body(&body_value)?;
    Ok(Decoded {
        body,
        mac: mac_text.to_string(),
        body_bytes,
    })
}

fn decode_body(value: &Json) -> Result<Body, ProtoError> {
    let entries = match value {
        Json::Object(entries) => entries,
        _ => return fail(ReasonCode::Schema, "message body must be a JSON object"),
    };
    if entries.len() < 2 {
        return fail(ReasonCode::Schema, "message body is too short");
    }
    if entries[0].0 != "version" || entries[1].0 != "type" {
        return fail(
            ReasonCode::Schema,
            "message must begin with \"version\" then \"type\"",
        );
    }
    let declared = expect_str(&entries[1].1, "type")?;
    match declared {
        "START" => Ok(Body::Start(decode_start(entries)?)),
        "READY" => Ok(Body::Ready(decode_ready(entries)?)),
        "CHILD_FINAL" => Ok(Body::ChildFinal(decode_child_final(entries)?)),
        other => fail(
            ReasonCode::Schema,
            format!("unknown message type \"{other}\""),
        ),
    }
}

fn decode_start(entries: &[(String, Json)]) -> Result<Start, ProtoError> {
    let value = Json::Object(entries.to_vec());
    let mut fields = Fields::new("START", &value)?;
    check_header(&mut fields, "START")?;
    let start = Start {
        session_id: take_hex(&mut fields, "session_id")?,
        challenge: take_hex(&mut fields, "challenge")?,
        executable_sha256: take_hex(&mut fields, "executable_sha256")?,
        pid: expect_u32(fields.take("pid")?, "START.pid")?,
        process_creation_filetime: expect_u64(
            fields.take("process_creation_filetime")?,
            "START.process_creation_filetime",
        )?,
        image_path: expect_str(fields.take("image_path")?, "START.image_path")?.to_string(),
        launcher_nonce: take_hex(&mut fields, "launcher_nonce")?,
    };
    fields.finish()?;
    validate_image_path(&start.image_path)?;
    Ok(start)
}

fn decode_ready(entries: &[(String, Json)]) -> Result<Ready, ProtoError> {
    let value = Json::Object(entries.to_vec());
    let mut fields = Fields::new("READY", &value)?;
    check_header(&mut fields, "READY")?;
    let ready = Ready {
        session_id: take_hex(&mut fields, "session_id")?,
        challenge: take_hex(&mut fields, "challenge")?,
        pid: expect_u32(fields.take("pid")?, "READY.pid")?,
        process_creation_filetime: expect_u64(
            fields.take("process_creation_filetime")?,
            "READY.process_creation_filetime",
        )?,
        recorder_set: decode_recorder_set(fields.take("recorder_set")?)?,
        initialized: expect_bool(fields.take("initialized")?, "READY.initialized")?,
        recorder_build_id: take_hex(&mut fields, "recorder_build_id")?,
    };
    fields.finish()?;
    Ok(ready)
}

fn decode_child_final(entries: &[(String, Json)]) -> Result<ChildFinal, ProtoError> {
    let value = Json::Object(entries.to_vec());
    let mut fields = Fields::new("CHILD_FINAL", &value)?;
    check_header(&mut fields, "CHILD_FINAL")?;
    let session_id = take_hex(&mut fields, "session_id")?;
    let challenge = take_hex(&mut fields, "challenge")?;
    let pid = expect_u32(fields.take("pid")?, "CHILD_FINAL.pid")?;
    let process_creation_filetime = expect_u64(
        fields.take("process_creation_filetime")?,
        "CHILD_FINAL.process_creation_filetime",
    )?;
    let capture_start_filetime = expect_u64(
        fields.take("capture_start_filetime")?,
        "CHILD_FINAL.capture_start_filetime",
    )?;
    let capture_end_filetime = expect_u64(
        fields.take("capture_end_filetime")?,
        "CHILD_FINAL.capture_end_filetime",
    )?;
    let recorder_set = decode_recorder_set(fields.take("recorder_set")?)?;
    let accounting = decode_accounting(fields.take("accounting")?, &recorder_set)?;
    let shutdown_complete = expect_bool(
        fields.take("shutdown_complete")?,
        "CHILD_FINAL.shutdown_complete",
    )?;
    let artifacts = decode_artifacts(fields.take("artifacts")?, &recorder_set)?;
    fields.finish()?;
    if capture_start_filetime > capture_end_filetime {
        return fail(
            ReasonCode::TimestampOrder,
            format!(
                "CHILD_FINAL: capture_start_filetime {capture_start_filetime} is after \
                 capture_end_filetime {capture_end_filetime}"
            ),
        );
    }
    Ok(ChildFinal {
        session_id,
        challenge,
        pid,
        process_creation_filetime,
        capture_start_filetime,
        capture_end_filetime,
        recorder_set,
        accounting,
        shutdown_complete,
        artifacts,
    })
}

fn check_header(fields: &mut Fields<'_>, expected: &str) -> Result<(), ProtoError> {
    let version = expect_u32(fields.take("version")?, "version")?;
    if version != PROTOCOL_VERSION {
        return fail(
            ReasonCode::Schema,
            format!("{expected}: unsupported protocol version {version}"),
        );
    }
    let declared = expect_str(fields.take("type")?, "type")?;
    if declared != expected {
        return fail(
            ReasonCode::Schema,
            format!("{expected}: type field reads \"{declared}\""),
        );
    }
    Ok(())
}

fn take_hex<const N: usize>(fields: &mut Fields<'_>, key: &str) -> Result<[u8; N], ProtoError> {
    let text = expect_str(fields.take(key)?, key)?;
    let bytes = decode_hex(text, N, key)?;
    let mut out = [0u8; N];
    out.copy_from_slice(&bytes);
    Ok(out)
}

fn decode_recorder_set(value: &Json) -> Result<Vec<String>, ProtoError> {
    let items = expect_array(value, "recorder_set")?;
    if items.len() != RECORDER_IDS.len() {
        return fail(
            ReasonCode::RecorderSet,
            format!(
                "recorder_set has {} entries; the protocol requires exactly {}",
                items.len(),
                RECORDER_IDS.len()
            ),
        );
    }
    let mut out = Vec::with_capacity(items.len());
    for (item, expected) in items.iter().zip(RECORDER_IDS.iter()) {
        let found = expect_str(item, "recorder_set entry")?;
        if found != *expected {
            return fail(
                ReasonCode::RecorderSet,
                format!("recorder_set: expected \"{expected}\" in sorted order, found \"{found}\""),
            );
        }
        out.push(found.to_string());
    }
    Ok(out)
}

fn decode_accounting(value: &Json, recorder_set: &[String]) -> Result<Vec<Accounting>, ProtoError> {
    let items = expect_array(value, "accounting")?;
    if items.len() != recorder_set.len() {
        return fail(
            ReasonCode::Schema,
            format!(
                "accounting has {} rows; recorder_set names {} recorders",
                items.len(),
                recorder_set.len()
            ),
        );
    }
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(decode_accounting_row(item)?);
    }
    for (row, expected) in out.iter().zip(recorder_set.iter()) {
        if &row.recorder_id != expected {
            return fail(
                ReasonCode::Schema,
                format!(
                    "accounting rows must be sorted by recorder ID: expected \"{expected}\", found \"{}\"",
                    row.recorder_id
                ),
            );
        }
    }
    Ok(out)
}

fn decode_accounting_row(value: &Json) -> Result<Accounting, ProtoError> {
    let mut fields = Fields::new("accounting row", value)?;
    let recorder_id =
        expect_str(fields.take("recorder_id")?, "accounting.recorder_id")?.to_string();
    if !RECORDER_IDS.contains(&recorder_id.as_str()) {
        return fail(
            ReasonCode::RecorderSet,
            format!("accounting.recorder_id: unknown recorder \"{recorder_id}\""),
        );
    }
    let row = Accounting {
        recorder_id,
        accepted: expect_u64(fields.take("accepted")?, "accounting.accepted")?,
        enqueued: expect_u64(fields.take("enqueued")?, "accounting.enqueued")?,
        persisted: expect_u64(fields.take("persisted")?, "accounting.persisted")?,
        explicitly_rejected: expect_u64(
            fields.take("explicitly_rejected")?,
            "accounting.explicitly_rejected",
        )?,
        queue_dropped: expect_u64(fields.take("queue_dropped")?, "accounting.queue_dropped")?,
        worker_dropped: expect_u64(fields.take("worker_dropped")?, "accounting.worker_dropped")?,
        write_errors: expect_u64(fields.take("write_errors")?, "accounting.write_errors")?,
        partial_records: expect_u64(
            fields.take("partial_records")?,
            "accounting.partial_records",
        )?,
        remaining_queued: expect_u64(
            fields.take("remaining_queued")?,
            "accounting.remaining_queued",
        )?,
        remaining_in_progress: expect_u64(
            fields.take("remaining_in_progress")?,
            "accounting.remaining_in_progress",
        )?,
    };
    fields.finish()?;
    Ok(row)
}

fn decode_artifacts(value: &Json, recorder_set: &[String]) -> Result<Vec<Artifact>, ProtoError> {
    let items = expect_array(value, "artifacts")?;
    if items.is_empty() {
        return fail(ReasonCode::Schema, "artifacts: the inventory is empty");
    }
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let artifact = decode_artifact(item)?;
        out.push(artifact);
    }
    for pair in out.windows(2) {
        if pair[0].path >= pair[1].path {
            return fail(
                ReasonCode::Schema,
                format!(
                    "artifacts must be sorted by path with no duplicates: \"{}\" then \"{}\"",
                    pair[0].path, pair[1].path
                ),
            );
        }
    }
    for artifact in &out {
        let owner = artifact.path.split('/').next().unwrap_or_default();
        if !recorder_set.iter().any(|id| id == owner) {
            return fail(
                ReasonCode::RecorderSet,
                format!(
                    "artifact \"{}\" is not under a recorder directory from recorder_set",
                    artifact.path
                ),
            );
        }
    }
    Ok(out)
}

fn decode_artifact(value: &Json) -> Result<Artifact, ProtoError> {
    let mut fields = Fields::new("artifact", value)?;
    let path = expect_str(fields.take("path")?, "artifact.path")?.to_string();
    let size_bytes = expect_u64(fields.take("size_bytes")?, "artifact.size_bytes")?;
    let sha256 = take_hex(&mut fields, "sha256")?;
    fields.finish()?;
    validate_artifact_path(&path)?;
    Ok(Artifact {
        path,
        size_bytes,
        sha256,
    })
}

/// Requires a normalized relative path: forward slashes, no drive or root, no
/// empty, `.` or `..` segments, printable ASCII, at most 512 bytes.
pub fn validate_artifact_path(path: &str) -> Result<(), ProtoError> {
    if path.is_empty() {
        return fail(ReasonCode::Schema, "artifact.path: empty path");
    }
    if path.len() > MAX_ARTIFACT_PATH_BYTES {
        return fail(
            ReasonCode::ArtifactPathEscape,
            format!("artifact.path: {path:?} is longer than {MAX_ARTIFACT_PATH_BYTES} bytes"),
        );
    }
    if path.starts_with('/') || path.starts_with('\\') {
        return fail(
            ReasonCode::ArtifactPathEscape,
            format!("artifact.path: {path:?} must be relative"),
        );
    }
    if path.contains('\\') || path.contains(':') {
        return fail(
            ReasonCode::ArtifactPathEscape,
            format!("artifact.path: {path:?} must use forward slashes and no drive letter"),
        );
    }
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return fail(
                ReasonCode::ArtifactPathEscape,
                format!("artifact.path: {path:?} is not normalized"),
            );
        }
    }
    if path.ends_with('/') {
        return fail(
            ReasonCode::ArtifactPathEscape,
            format!("artifact.path: {path:?} ends with a separator"),
        );
    }
    Ok(())
}

fn validate_image_path(path: &str) -> Result<(), ProtoError> {
    if path.is_empty() {
        return fail(ReasonCode::Schema, "START.image_path: empty path");
    }
    if path.contains('\\') {
        return fail(
            ReasonCode::Schema,
            "START.image_path: must use forward slashes",
        );
    }
    Ok(())
}

struct Writer {
    entries: Vec<(String, Json)>,
}

impl Writer {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    fn string(&mut self, key: &str, value: &str) {
        self.entries
            .push((key.to_string(), Json::Str(value.to_string())));
    }

    fn hex(&mut self, key: &str, bytes: &[u8]) {
        self.string(key, &encode_hex(bytes));
    }

    fn integer(&mut self, key: &str, value: u64) -> Result<(), ProtoError> {
        let value = i64::try_from(value).map_err(|_| {
            ProtoError::new(
                ReasonCode::Schema,
                format!("{key}: {value} does not fit in a canonical integer"),
            )
        })?;
        self.entries.push((key.to_string(), Json::Int(value)));
        Ok(())
    }

    fn boolean(&mut self, key: &str, value: bool) {
        self.entries.push((key.to_string(), Json::Bool(value)));
    }

    fn array(&mut self, key: &str, items: Vec<Json>) {
        self.entries.push((key.to_string(), Json::Array(items)));
    }

    fn finish(self) -> Json {
        Json::Object(self.entries)
    }
}

fn encode_start(start: &Start) -> Result<Json, ProtoError> {
    let mut writer = Writer::new();
    writer.integer("version", PROTOCOL_VERSION as u64)?;
    writer.string("type", "START");
    writer.hex("session_id", &start.session_id);
    writer.hex("challenge", &start.challenge);
    writer.hex("executable_sha256", &start.executable_sha256);
    writer.integer("pid", start.pid as u64)?;
    writer.integer("process_creation_filetime", start.process_creation_filetime)?;
    writer.string("image_path", &start.image_path);
    writer.hex("launcher_nonce", &start.launcher_nonce);
    Ok(writer.finish())
}

fn encode_ready(ready: &Ready) -> Result<Json, ProtoError> {
    let mut writer = Writer::new();
    writer.integer("version", PROTOCOL_VERSION as u64)?;
    writer.string("type", "READY");
    writer.hex("session_id", &ready.session_id);
    writer.hex("challenge", &ready.challenge);
    writer.integer("pid", ready.pid as u64)?;
    writer.integer("process_creation_filetime", ready.process_creation_filetime)?;
    writer.array("recorder_set", recorder_set_json(&ready.recorder_set));
    writer.boolean("initialized", ready.initialized);
    writer.hex("recorder_build_id", &ready.recorder_build_id);
    Ok(writer.finish())
}

fn encode_child_final(final_message: &ChildFinal) -> Result<Json, ProtoError> {
    let mut writer = Writer::new();
    writer.integer("version", PROTOCOL_VERSION as u64)?;
    writer.string("type", "CHILD_FINAL");
    writer.hex("session_id", &final_message.session_id);
    writer.hex("challenge", &final_message.challenge);
    writer.integer("pid", final_message.pid as u64)?;
    writer.integer(
        "process_creation_filetime",
        final_message.process_creation_filetime,
    )?;
    writer.integer(
        "capture_start_filetime",
        final_message.capture_start_filetime,
    )?;
    writer.integer("capture_end_filetime", final_message.capture_end_filetime)?;
    writer.array(
        "recorder_set",
        recorder_set_json(&final_message.recorder_set),
    );
    let mut rows = Vec::with_capacity(final_message.accounting.len());
    for row in &final_message.accounting {
        let mut writer = Writer::new();
        writer.string("recorder_id", &row.recorder_id);
        writer.integer("accepted", row.accepted)?;
        writer.integer("enqueued", row.enqueued)?;
        writer.integer("persisted", row.persisted)?;
        writer.integer("explicitly_rejected", row.explicitly_rejected)?;
        writer.integer("queue_dropped", row.queue_dropped)?;
        writer.integer("worker_dropped", row.worker_dropped)?;
        writer.integer("write_errors", row.write_errors)?;
        writer.integer("partial_records", row.partial_records)?;
        writer.integer("remaining_queued", row.remaining_queued)?;
        writer.integer("remaining_in_progress", row.remaining_in_progress)?;
        rows.push(writer.finish());
    }
    writer.array("accounting", rows);
    writer.boolean("shutdown_complete", final_message.shutdown_complete);
    let mut artifacts = Vec::with_capacity(final_message.artifacts.len());
    for artifact in &final_message.artifacts {
        let mut writer = Writer::new();
        writer.string("path", &artifact.path);
        writer.integer("size_bytes", artifact.size_bytes)?;
        writer.hex("sha256", &artifact.sha256);
        artifacts.push(writer.finish());
    }
    writer.array("artifacts", artifacts);
    Ok(writer.finish())
}

fn recorder_set_json(recorder_set: &[String]) -> Vec<Json> {
    recorder_set
        .iter()
        .map(|id| Json::Str(id.clone()))
        .collect()
}

/// Encodes a body and its tag as one canonical message.
pub fn sign_body(key: &[u8; KEY_BYTES], body: &Body) -> Result<Vec<u8>, ProtoError> {
    let canonical = body.encode_body()?;
    let tag = mac::compute_hex(key, body.domain(), canonical.as_bytes());
    let mut message = canonical;
    message.pop();
    message.push_str(",\"mac\":\"");
    message.push_str(&tag);
    message.push_str("\"}");
    Ok(message.into_bytes())
}
