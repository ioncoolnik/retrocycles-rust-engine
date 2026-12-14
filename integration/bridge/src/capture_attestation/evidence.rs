//! Launcher evidence: the receipt that owns process exit facts.
//!
//! `launcher-evidence-v1.json` is authored by the launcher, not the child. It
//! carries the facts only a parent process can observe: the exit time and exit
//! code read from a held process handle after `CHILD_FINAL` was authenticated, the
//! executable hashes measured before and after the run, the launcher's own
//! artifact inventory, and the key envelope.
//!
//! `launcher-evidence-v2.json` is the authenticated form of the same document.
//! It adds a second key envelope, holding the receipt key that never reaches the
//! child, and `receipt_mac`: an HMAC-SHA256 under [`RECEIPT_DOMAIN`] over the
//! canonical v2 body with only `receipt_mac` omitted. The receipt-key envelope is
//! inside the authenticated body, so neither the facts nor the protection of the
//! receipt key can be changed without the tag failing. Schema v1 documents still
//! decode, unchanged, as evidence without a receipt; a v2 document never verifies
//! as v1.
//!
//! Evidence is trust-rooted in the launcher and host, never in itself: the
//! receipt proves that the holder of the receipt key authored these bytes, and
//! the launcher and host remain the reason that matters.

use crate::capture_attestation::codec::{
    self, Fields, Json, decode_hex, expect_array, expect_i32, expect_str, expect_u32, expect_u64,
    to_canonical,
};
use crate::capture_attestation::envelope::KeyEnvelope;
use crate::capture_attestation::mac::{self, KEY_BYTES, TAG_BYTES};
use crate::capture_attestation::messages::{Artifact, Hash, SessionId, validate_artifact_path};
use crate::capture_attestation::{LIFECYCLE, ProtoError, ReasonCode, fail};

/// Value of the `type` field in an evidence document.
pub const EVIDENCE_TYPE: &str = "LAUNCHER_EVIDENCE";

/// The only trust boundary this protocol version describes.
pub const TRUST_BOUNDARY: &str = "local_windows_development";

/// Evidence schema version written before the receipt existed.
pub const SCHEMA_V1: u32 = 1;

/// Evidence schema version carrying the receipt key envelope and receipt MAC.
pub const SCHEMA_V2: u32 = 2;

/// Domain of the receipt MAC. Fixed per document type so a receipt tag can never
/// verify as a protocol message tag or the reverse.
pub const RECEIPT_DOMAIN: &str = "RETROCYCLES-C01-LAUNCHER-RECEIPT-v1";

/// Lifecycle stages a launcher must narrate for a complete capture. The exit
/// facts in the receipt are only meaningful after `FINAL_AUTHENTICATED`, so that
/// stage is required rather than optional.
pub const REQUIRED_LIFECYCLE: [&str; 6] = [
    "IMAGE_MEASURED",
    "START_SENT",
    "READY_AUTHENTICATED",
    "PROCESS_EXITED",
    "FINAL_AUTHENTICATED",
    "ARTIFACTS_REHASHED",
];

/// The launcher's receipt over the evidence body (schema v2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receipt {
    /// DPAPI current-user envelope of the receipt key. Never the raw key.
    pub key_envelope: KeyEnvelope,
    /// HMAC-SHA256 over [`EVIDENCE_TYPE`] under [`RECEIPT_DOMAIN`], with
    /// `receipt_mac` omitted from the authenticated body.
    pub mac: Option<[u8; TAG_BYTES]>,
}

impl Receipt {
    /// An unsigned receipt; the launcher signs it before encoding.
    pub fn new(key_envelope: KeyEnvelope) -> Self {
        Self {
            key_envelope,
            mac: None,
        }
    }
}

/// Launcher-authored evidence for one capture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evidence {
    pub session_id: SessionId,
    pub challenge: Hash,
    pub launcher_nonce: Hash,
    pub pid: u32,
    pub process_creation_filetime: u64,
    pub image_path: String,
    /// Executable hash measured before launch.
    pub executable_sha256_pre: Hash,
    /// Executable hash measured after exit.
    pub executable_sha256_post: Hash,
    /// Exit time from the held process handle. Never authored by the child.
    pub process_exit_filetime: u64,
    /// Exit code from the held process handle. Never authored by the child.
    pub process_exit_code: i32,
    pub lifecycle: Vec<String>,
    pub artifacts: Vec<Artifact>,
    pub key_envelope: KeyEnvelope,
    /// Schema v2 receipt. `None` in a v1 document.
    pub receipt: Option<Receipt>,
}

impl Evidence {
    /// Schema version this document encodes as: v2 exactly when it carries a
    /// receipt, v1 otherwise.
    pub fn schema_version(&self) -> u32 {
        if self.receipt.is_some() {
            SCHEMA_V2
        } else {
            SCHEMA_V1
        }
    }

    /// Canonical v2 body with `receipt_mac` omitted: exactly the bytes the
    /// receipt tag authenticates. The receipt-key envelope is included.
    pub fn receipt_body(&self) -> Result<Vec<u8>, ProtoError> {
        render(self, SCHEMA_V2, None)
    }

    /// Signs the receipt with the launcher-held receipt key.
    ///
    /// The receipt key must be independent of the session key: it is the only
    /// key the child never receives.
    pub fn sign_receipt(&mut self, receipt_key: &[u8; KEY_BYTES]) -> Result<(), ProtoError> {
        let body = self.receipt_body()?;
        let tag = mac::compute(receipt_key, RECEIPT_DOMAIN, &body);
        let receipt = self.receipt.as_mut().ok_or_else(|| {
            ProtoError::new(
                ReasonCode::EvidenceSchema,
                "launcher evidence: cannot sign a receipt that is not present",
            )
        })?;
        receipt.mac = Some(tag);
        Ok(())
    }

    /// Verifies the receipt tag in constant time. A v1 document has no receipt
    /// and therefore nothing to verify as v2.
    pub fn verify_receipt(&self, receipt_key: &[u8; KEY_BYTES]) -> Result<(), ProtoError> {
        let receipt = self.receipt.as_ref().ok_or_else(|| {
            ProtoError::new(
                ReasonCode::EvidenceSchema,
                "launcher evidence: document carries no receipt",
            )
        })?;
        let tag = receipt.mac.ok_or_else(|| {
            ProtoError::new(
                ReasonCode::EvidenceSchema,
                "launcher evidence: receipt_mac is absent",
            )
        })?;
        let body = self.receipt_body()?;
        // `mac::verify` is the protocol's constant-time comparison; a plain `!=`
        // on the tag bytes would leak the length of the matching prefix.
        let tag_hex: String = tag.iter().map(|byte| format!("{byte:02x}")).collect();
        mac::verify(receipt_key, RECEIPT_DOMAIN, &body, &tag_hex).map_err(|_| {
            ProtoError::new(
                ReasonCode::ReceiptMac,
                format!(
                    "launcher receipt: {RECEIPT_DOMAIN} tag does not match the canonical v2 body"
                ),
            )
        })
    }
}

/// Decodes launcher evidence, schema v1 or v2.
///
/// A v1 document decodes with `receipt: None`. A v2 document must carry the
/// receipt key envelope and a receipt tag, or it is rejected: downgrading a v2
/// document to v1 is never an option.
pub fn decode_evidence(bytes: &[u8]) -> Result<Evidence, ProtoError> {
    let value = codec::parse(bytes).map_err(|error| {
        ProtoError::new(
            ReasonCode::EvidenceSchema,
            format!("launcher evidence: {}", error.detail()),
        )
    })?;
    let reencoded = codec::to_canonical(&value).map_err(|error| {
        ProtoError::new(
            ReasonCode::EvidenceSchema,
            format!("launcher evidence: {}", error.detail()),
        )
    })?;
    if reencoded.as_bytes() != bytes {
        return fail(
            ReasonCode::EvidenceSchema,
            "launcher evidence is not canonical: re-encoding changed the bytes",
        );
    }
    let mut fields = Fields::new(EVIDENCE_TYPE, &value)?;
    let version = expect_u32(fields.take("version")?, "version")?;
    if version != SCHEMA_V1 && version != SCHEMA_V2 {
        return fail(
            ReasonCode::EvidenceSchema,
            format!("launcher evidence: unsupported schema version {version}"),
        );
    }
    let declared = expect_str(fields.take("type")?, "type")?;
    if declared != EVIDENCE_TYPE {
        return fail(
            ReasonCode::EvidenceSchema,
            format!("launcher evidence: type field reads \"{declared}\""),
        );
    }
    let boundary = expect_str(fields.take("trust_boundary")?, "trust_boundary")?;
    if boundary != TRUST_BOUNDARY {
        return fail(
            ReasonCode::EvidenceSchema,
            format!(
                "launcher evidence: unsupported trust boundary \"{boundary}\"; this verifier \
                 models \"{TRUST_BOUNDARY}\""
            ),
        );
    }
    let mut evidence = Evidence {
        session_id: take_hex(&mut fields, "session_id")?,
        challenge: take_hex(&mut fields, "challenge")?,
        launcher_nonce: take_hex(&mut fields, "launcher_nonce")?,
        pid: expect_u32(fields.take("pid")?, "pid")?,
        process_creation_filetime: expect_u64(
            fields.take("process_creation_filetime")?,
            "process_creation_filetime",
        )?,
        image_path: expect_str(fields.take("image_path")?, "image_path")?.to_string(),
        executable_sha256_pre: take_hex(&mut fields, "executable_sha256_pre")?,
        executable_sha256_post: take_hex(&mut fields, "executable_sha256_post")?,
        process_exit_filetime: expect_u64(
            fields.take("process_exit_filetime")?,
            "process_exit_filetime",
        )?,
        process_exit_code: expect_i32(fields.take("process_exit_code")?, "process_exit_code")?,
        lifecycle: decode_lifecycle(fields.take("lifecycle")?)?,
        artifacts: decode_artifacts(fields.take("artifacts")?)?,
        key_envelope: decode_key_envelope(fields.take("key_envelope")?)?,
        receipt: None,
    };
    if version == SCHEMA_V2 {
        let key_envelope = decode_key_envelope(fields.take("receipt_key_envelope")?)?;
        let mac = take_hex(&mut fields, "receipt_mac")?;
        evidence.receipt = Some(Receipt {
            key_envelope,
            mac: Some(mac),
        });
    }
    fields.finish()?;
    Ok(evidence)
}

fn decode_lifecycle(value: &Json) -> Result<Vec<String>, ProtoError> {
    let items = expect_array(value, "lifecycle")?;
    if items.is_empty() {
        return fail(
            ReasonCode::EvidenceSchema,
            "launcher evidence: lifecycle is empty",
        );
    }
    let mut out = Vec::with_capacity(items.len());
    let mut previous: Option<usize> = None;
    for item in items {
        let stage = expect_str(item, "lifecycle entry")?;
        let index = match LIFECYCLE.iter().position(|known| *known == stage) {
            Some(index) => index,
            None => {
                return fail(
                    ReasonCode::LifecycleNarration,
                    format!("launcher evidence: unknown lifecycle stage \"{stage}\""),
                );
            }
        };
        if let Some(previous) = previous
            && index <= previous
        {
            return fail(
                ReasonCode::LifecycleNarration,
                format!(
                    "launcher evidence: lifecycle stage \"{stage}\" is repeated or out of order"
                ),
            );
        }
        previous = Some(index);
        out.push(stage.to_string());
    }
    Ok(out)
}

fn decode_artifacts(value: &Json) -> Result<Vec<Artifact>, ProtoError> {
    let items = expect_array(value, "artifacts")?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let mut fields = Fields::new("evidence artifact", item)?;
        let path = expect_str(fields.take("path")?, "artifact.path")?.to_string();
        let size_bytes = expect_u64(fields.take("size_bytes")?, "artifact.size_bytes")?;
        let sha256 = take_hex(&mut fields, "sha256")?;
        fields.finish()?;
        validate_artifact_path(&path)?;
        out.push(Artifact {
            path,
            size_bytes,
            sha256,
        });
    }
    for pair in out.windows(2) {
        if pair[0].path >= pair[1].path {
            return fail(
                ReasonCode::EvidenceSchema,
                format!(
                    "launcher evidence: artifacts must be sorted by path: \"{}\" then \"{}\"",
                    pair[0].path, pair[1].path
                ),
            );
        }
    }
    Ok(out)
}

fn decode_key_envelope(value: &Json) -> Result<KeyEnvelope, ProtoError> {
    let mut fields = Fields::new("key_envelope", value)?;
    let scheme = expect_str(fields.take("scheme")?, "key_envelope.scheme")?.to_string();
    let blob_hex = expect_str(fields.take("blob_hex")?, "key_envelope.blob_hex")?;
    fields.finish()?;
    let blob = decode_hex_any(blob_hex, "key_envelope.blob_hex")?;
    let envelope = KeyEnvelope::new(scheme, blob);
    envelope.validate()?;
    Ok(envelope)
}

fn decode_hex_any(text: &str, what: &str) -> Result<Vec<u8>, ProtoError> {
    if !text.len().is_multiple_of(2) {
        return fail(
            ReasonCode::EvidenceSchema,
            format!("{what}: hex has an odd number of characters"),
        );
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    for pair in text.as_bytes().chunks(2) {
        out.push((hex_value(pair[0], what)? << 4) | hex_value(pair[1], what)?);
    }
    Ok(out)
}

fn hex_value(byte: u8, what: &str) -> Result<u8, ProtoError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => fail(
            ReasonCode::EvidenceSchema,
            format!("{what}: invalid lowercase hex byte 0x{byte:02x}"),
        ),
    }
}

fn take_hex<const N: usize>(fields: &mut Fields<'_>, key: &str) -> Result<[u8; N], ProtoError> {
    let text = expect_str(fields.take(key)?, key)?;
    let bytes = decode_hex(text, N, key)?;
    let mut out = [0u8; N];
    out.copy_from_slice(&bytes);
    Ok(out)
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

    fn integer(&mut self, key: &str, value: u64) -> Result<(), ProtoError> {
        let value = i64::try_from(value).map_err(|_| {
            ProtoError::new(
                ReasonCode::EvidenceSchema,
                format!("{key}: {value} does not fit in a canonical integer"),
            )
        })?;
        self.entries.push((key.to_string(), Json::Int(value)));
        Ok(())
    }

    fn signed(&mut self, key: &str, value: i32) {
        self.entries
            .push((key.to_string(), Json::Int(i64::from(value))));
    }

    fn string(&mut self, key: &str, value: &str) {
        self.entries
            .push((key.to_string(), Json::Str(value.to_string())));
    }

    fn hex(&mut self, key: &str, bytes: &[u8]) {
        self.string(key, &codec::encode_hex(bytes));
    }

    fn array(&mut self, key: &str, items: Vec<Json>) {
        self.entries.push((key.to_string(), Json::Array(items)));
    }

    fn object(&mut self, key: &str, entries: Vec<(String, Json)>) {
        self.entries.push((key.to_string(), Json::Object(entries)));
    }

    fn finish(self) -> Json {
        Json::Object(self.entries)
    }
}

fn envelope_fields(envelope: &KeyEnvelope) -> Vec<(String, Json)> {
    vec![
        (
            "scheme".to_string(),
            Json::Str(envelope.scheme().to_string()),
        ),
        (
            "blob_hex".to_string(),
            Json::Str(codec::encode_hex(envelope.blob())),
        ),
    ]
}

/// Renders the document for one schema version. `receipt_mac` is written only
/// when `tag` is given, so the same function produces the authenticated body and
/// the signed document from identical facts.
fn render(
    evidence: &Evidence,
    schema: u32,
    tag: Option<&[u8; TAG_BYTES]>,
) -> Result<Vec<u8>, ProtoError> {
    let mut writer = Writer::new();
    writer.integer("version", u64::from(schema))?;
    writer.string("type", EVIDENCE_TYPE);
    writer.string("trust_boundary", TRUST_BOUNDARY);
    writer.hex("session_id", &evidence.session_id);
    writer.hex("challenge", &evidence.challenge);
    writer.hex("launcher_nonce", &evidence.launcher_nonce);
    writer.integer("pid", u64::from(evidence.pid))?;
    writer.integer(
        "process_creation_filetime",
        evidence.process_creation_filetime,
    )?;
    writer.string("image_path", &evidence.image_path);
    writer.hex("executable_sha256_pre", &evidence.executable_sha256_pre);
    writer.hex("executable_sha256_post", &evidence.executable_sha256_post);
    writer.integer("process_exit_filetime", evidence.process_exit_filetime)?;
    writer.signed("process_exit_code", evidence.process_exit_code);
    writer.array(
        "lifecycle",
        evidence
            .lifecycle
            .iter()
            .map(|stage| Json::Str(stage.clone()))
            .collect(),
    );
    let artifacts = evidence
        .artifacts
        .iter()
        .map(|artifact| {
            Json::Object(vec![
                ("path".to_string(), Json::Str(artifact.path.clone())),
                (
                    "size_bytes".to_string(),
                    Json::Int(artifact.size_bytes as i64),
                ),
                (
                    "sha256".to_string(),
                    Json::Str(codec::encode_hex(&artifact.sha256)),
                ),
            ])
        })
        .collect();
    writer.array("artifacts", artifacts);
    writer.object("key_envelope", envelope_fields(&evidence.key_envelope));
    if schema == SCHEMA_V2 {
        let receipt = evidence.receipt.as_ref().ok_or_else(|| {
            ProtoError::new(
                ReasonCode::EvidenceSchema,
                "launcher evidence: schema 2 requires a receipt",
            )
        })?;
        writer.object(
            "receipt_key_envelope",
            envelope_fields(&receipt.key_envelope),
        );
        if let Some(tag) = tag {
            writer.hex("receipt_mac", tag);
        }
    }
    to_canonical(&writer.finish()).map(String::into_bytes)
}

/// Encodes evidence in canonical form, for the launcher and for fixtures.
///
/// A document with a receipt encodes as schema v2 and must be signed first; a
/// document without one encodes as the unchanged schema v1.
pub fn encode_evidence(evidence: &Evidence) -> Result<Vec<u8>, ProtoError> {
    match &evidence.receipt {
        None => render(evidence, SCHEMA_V1, None),
        Some(receipt) => {
            let tag = receipt.mac.ok_or_else(|| {
                ProtoError::new(
                    ReasonCode::EvidenceSchema,
                    "launcher evidence: refusing to encode an unsigned schema 2 receipt",
                )
            })?;
            render(evidence, SCHEMA_V2, Some(&tag))
        }
    }
}
