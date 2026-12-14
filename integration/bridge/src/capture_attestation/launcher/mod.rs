//! Launcher orchestration and portable receipt assembly.
//!
//! The launcher is the trust root of a capture. It creates the session material,
//! measures the executable, creates the child inside a job object, holds the
//! process handle, and — after the child exited — writes the authenticated
//! receipt that owns the exit facts.
//!
//! This module holds the parts that are portable and therefore testable off
//! Windows: session material generation through an injected [`RandomSource`],
//! independent artifact measurement, and receipt assembly. The Windows process,
//! pipe, job-object and DPAPI code lives in [`windows`] behind `cfg(windows)`.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::capture_attestation::codec::encode_hex;
use crate::capture_attestation::envelope::KeyEnvelope;
use crate::capture_attestation::evidence::{Evidence, REQUIRED_LIFECYCLE, Receipt};
use crate::capture_attestation::mac::KEY_BYTES;
use crate::capture_attestation::messages::{Artifact, Hash, SessionId, validate_artifact_path};
use crate::capture_attestation::{ProtoError, ReasonCode, fail};

#[cfg(windows)]
pub mod windows;

/// Lifecycle narration the launcher can vouch for, in protocol order.
///
/// `CAPTURING` is deliberately absent: only the child knows when capture began,
/// and it narrates that stage itself in `CHILD_FINAL`.
pub const LAUNCHER_LIFECYCLE: [&str; 9] = [
    "CREATED",
    "IMAGE_MEASURED",
    "PROCESS_CREATED",
    "START_SENT",
    "READY_AUTHENTICATED",
    "FLUSH_REQUESTED",
    "PROCESS_EXITED",
    "FINAL_AUTHENTICATED",
    "ARTIFACTS_REHASHED",
];

/// Source of session material. The Windows launcher passes `BCryptGenRandom`;
/// tests inject a fixed source.
pub trait RandomSource {
    fn fill(&mut self, dst: &mut [u8]) -> Result<(), ProtoError>;
}

/// Everything one capture session needs, generated before process creation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionMaterial {
    pub session_id: SessionId,
    pub challenge: Hash,
    pub launcher_nonce: Hash,
    /// Key for START, READY and CHILD_FINAL. Handed to the child once.
    pub session_key: [u8; KEY_BYTES],
    /// Receipt key. Never leaves the launcher process.
    pub receipt_key: [u8; KEY_BYTES],
}

/// Draws fresh session material from `random`.
pub fn generate_material(random: &mut dyn RandomSource) -> Result<SessionMaterial, ProtoError> {
    let mut session_id = [0u8; 16];
    let mut challenge = [0u8; 32];
    let mut launcher_nonce = [0u8; 32];
    let mut session_key = [0u8; KEY_BYTES];
    let mut receipt_key = [0u8; KEY_BYTES];
    random.fill(&mut session_id)?;
    random.fill(&mut challenge)?;
    random.fill(&mut launcher_nonce)?;
    random.fill(&mut session_key)?;
    random.fill(&mut receipt_key)?;
    // A receipt signed with the session key would prove nothing the child could
    // not forge, so an accidental collision is a hard error.
    if session_key == receipt_key {
        return fail(
            ReasonCode::EvidenceSchema,
            "session material: receipt key equals the session key",
        );
    }
    Ok(SessionMaterial {
        session_id,
        challenge,
        launcher_nonce,
        session_key,
        receipt_key,
    })
}

/// Hashes a file with SHA-256.
pub fn hash_file(path: &Path) -> Result<Hash, ProtoError> {
    let mut file = fs::File::open(path).map_err(|error| {
        ProtoError::new(
            ReasonCode::ArtifactMissing,
            format!("{}: cannot open: {error}", path.display()),
        )
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 8192];
    loop {
        let read = file.read(&mut buffer).map_err(|error| {
            ProtoError::new(
                ReasonCode::ArtifactMissing,
                format!("{}: cannot read: {error}", path.display()),
            )
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().into())
}

/// Measures the artifacts a child declared, independently of the child.
///
/// Paths are validated with the protocol's rules and must resolve inside
/// `capture_root`. The result is sorted by path, as the evidence schema requires.
pub fn measure_artifacts(
    capture_root: &Path,
    declared: &[String],
) -> Result<Vec<Artifact>, ProtoError> {
    let root = fs::canonicalize(capture_root).map_err(|error| {
        ProtoError::new(
            ReasonCode::ArtifactMissing,
            format!(
                "{}: cannot resolve the capture root: {error}",
                capture_root.display()
            ),
        )
    })?;
    let mut measured = Vec::with_capacity(declared.len());
    for relative in declared {
        validate_artifact_path(relative)?;
        let path = resolve_inside(&root, relative)?;
        let metadata = fs::metadata(&path).map_err(|error| {
            ProtoError::new(
                ReasonCode::ArtifactMissing,
                format!("{relative}: cannot stat: {error}"),
            )
        })?;
        measured.push(Artifact {
            path: relative.clone(),
            size_bytes: metadata.len(),
            sha256: hash_file(&path)?,
        });
    }
    measured.sort_by(|left, right| left.path.cmp(&right.path));
    for pair in measured.windows(2) {
        if pair[0].path == pair[1].path {
            return fail(
                ReasonCode::EvidenceSchema,
                format!("artifact \"{}\" was declared twice", pair[0].path),
            );
        }
    }
    Ok(measured)
}

fn resolve_inside(root: &Path, relative: &str) -> Result<PathBuf, ProtoError> {
    let mut path = root.to_path_buf();
    for segment in relative.split('/') {
        path.push(segment);
    }
    let canonical = fs::canonicalize(&path).map_err(|error| {
        ProtoError::new(
            ReasonCode::ArtifactMissing,
            format!("{relative}: cannot resolve: {error}"),
        )
    })?;
    if !canonical.starts_with(root) {
        return fail(
            ReasonCode::ArtifactPathEscape,
            format!("{relative}: resolves outside the capture root"),
        );
    }
    Ok(canonical)
}

/// Facts the launcher observed from the held process handle and its own
/// filesystem measurements.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LauncherFacts {
    pub pid: u32,
    pub process_creation_filetime: u64,
    pub process_exit_filetime: u64,
    pub process_exit_code: i32,
    pub executable_sha256_pre: Hash,
    pub executable_sha256_post: Hash,
    /// Independently measured artifacts, sorted by path.
    pub artifacts: Vec<Artifact>,
}

/// Inputs for one receipt: the session it binds, the envelopes that protect its
/// keys, and the facts the launcher observed.
pub struct ReceiptInput<'a> {
    pub material: &'a SessionMaterial,
    pub image_path: String,
    pub session_envelope: KeyEnvelope,
    pub receipt_envelope: KeyEnvelope,
    pub facts: LauncherFacts,
}

/// Assembles and signs the schema v2 receipt.
///
/// Refusals happen before anything is written: a receipt key equal to the session
/// key, an incomplete lifecycle narration, or a pre/post executable hash mismatch
/// leaves the capture without evidence, which the verifier reports as
/// `INCOMPLETE` rather than a false `VERIFIED`.
/// Converts a native absolute path into the protocol's forward-slash form, for
/// `START.image_path`, the evidence `image_path` and the grant `capture_root`.
///
/// `fs::canonicalize` on Windows returns the verbatim form (`\\?\C:\...`), whose
/// backslashes the protocol rejects, so the serialized form is derived here:
/// the `\\?\` prefix is dropped (the UNC form `\\?\UNC\server\share` becomes
/// `//server/share`) and every backslash becomes a slash. The result is still a
/// valid native Windows path — `CreateProcessW`, `CreateFileW` and `PathBuf`
/// accept forward slashes — but it is only meant for serialization; the native
/// `PathBuf` keeps its canonical form for process creation and filesystem
/// access. On POSIX the conversion is an identity copy, which keeps the helper
/// testable off Windows; a POSIX file name containing a backslash is out of
/// scope because only the Windows launcher serializes absolute paths.
pub fn protocol_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    let stripped = match text.strip_prefix(r"\\?\") {
        Some(rest) => match rest.strip_prefix(r"UNC\") {
            Some(unc) => format!("//{unc}"),
            None => rest.to_string(),
        },
        None => text.as_ref().to_string(),
    };
    stripped.replace('\\', "/")
}

/// Quotes one argument for a Windows command line exactly as the child CRT
/// parses it (`CommandLineToArgvW` rules).
///
/// Without this, a value containing a space or a quote becomes several arguments
/// once the child parses its command line, so an attacker who controls one value
/// (a build label, a path) can append flags to the child's own command line.
pub fn quote_windows_argument(argument: &str) -> String {
    if !argument.is_empty()
        && !argument
            .chars()
            .any(|c| c == ' ' || c == '\t' || c == '"' || c == '\n' || c == '\u{b}')
    {
        return argument.to_string();
    }
    let mut quoted = String::with_capacity(argument.len() + 2);
    quoted.push('"');
    let mut backslashes = 0usize;
    for c in argument.chars() {
        match c {
            '\\' => {
                backslashes += 1;
                quoted.push('\\');
            }
            '"' => {
                // Every backslash before a quote is doubled, and the quote is escaped.
                for _ in 0..backslashes {
                    quoted.push('\\');
                }
                backslashes = 0;
                quoted.push_str("\\\"");
            }
            other => {
                backslashes = 0;
                quoted.push(other);
            }
        }
    }
    // Double the trailing backslashes so they do not escape the closing quote.
    for _ in 0..backslashes {
        quoted.push('\\');
    }
    quoted.push('"');
    quoted
}

pub fn build_receipt(input: ReceiptInput<'_>) -> Result<Evidence, ProtoError> {
    let facts = input.facts;
    if facts.executable_sha256_pre != facts.executable_sha256_post {
        return fail(
            ReasonCode::ExecutableMismatch,
            format!(
                "launcher receipt: executable hash changed during the run: {} then {}",
                encode_hex(&facts.executable_sha256_pre),
                encode_hex(&facts.executable_sha256_post)
            ),
        );
    }
    let mut sorted = facts.artifacts.clone();
    sorted.sort_by(|left, right| left.path.cmp(&right.path));
    if sorted != facts.artifacts {
        return fail(
            ReasonCode::EvidenceSchema,
            "launcher receipt: artifacts must be sorted by path",
        );
    }
    let lifecycle: Vec<String> = LAUNCHER_LIFECYCLE
        .iter()
        .map(|stage| (*stage).to_string())
        .collect();
    for required in REQUIRED_LIFECYCLE {
        if !lifecycle.iter().any(|stage| stage == required) {
            return fail(
                ReasonCode::LifecycleNarration,
                format!("launcher receipt: lifecycle is missing \"{required}\""),
            );
        }
    }
    let mut evidence = Evidence {
        session_id: input.material.session_id,
        challenge: input.material.challenge,
        launcher_nonce: input.material.launcher_nonce,
        pid: facts.pid,
        process_creation_filetime: facts.process_creation_filetime,
        image_path: input.image_path,
        executable_sha256_pre: facts.executable_sha256_pre,
        executable_sha256_post: facts.executable_sha256_post,
        process_exit_filetime: facts.process_exit_filetime,
        process_exit_code: facts.process_exit_code,
        lifecycle,
        artifacts: facts.artifacts,
        key_envelope: input.session_envelope,
        receipt: Some(Receipt::new(input.receipt_envelope)),
    };
    evidence.sign_receipt(&input.material.receipt_key)?;
    Ok(evidence)
}
