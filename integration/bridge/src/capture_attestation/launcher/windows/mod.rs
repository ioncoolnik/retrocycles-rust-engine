//! Windows launcher implementation.
//!
//! Order of operations, which the acceptance criteria depend on:
//!
//! 1. resolve the image and measure it before anything runs;
//! 2. draw session material (session key and receipt key) from `BCryptGenRandom`;
//! 3. create the kill-on-close job object and both inherited pipes;
//! 4. create the child `CREATE_SUSPENDED` with a two-handle inheritance list;
//! 5. assign the suspended child to the job — on failure terminate it while it is
//!    still suspended, so it never executes outside containment;
//! 6. resume, send the grant and `START`, log `START`;
//! 7. authenticate `READY`, request shutdown, authenticate `CHILD_FINAL`;
//! 8. wait on the retained process handle for the exit facts;
//! 9. re-measure the image and the declared artifacts independently;
//! 10. protect both keys with DPAPI, sign the v2 receipt and write
//!     `launcher-evidence-v2.json`.
//!
//! Every artifact in the log is written by the launcher from the bytes it actually
//! exchanged, so a capture produced here verifies with the Phase 1 verifier as
//! long as the child followed the protocol.

mod dpapi;
mod ipc;
mod job;
mod process;
mod random;

pub use dpapi::{
    DpapiUnprotector, LegacyDpapiUnprotector, WindowsTestKeyUnprotector, protect_receipt,
    protect_session, unprotect_bound, unprotect_legacy,
};
pub use ipc::ChildPipe;

use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, GetFileAttributesW, INVALID_FILE_ATTRIBUTES,
};

use crate::capture_attestation::evidence::encode_evidence;
use crate::capture_attestation::frames::encode_frame;
use crate::capture_attestation::handshake::{self, SessionGrant};
use crate::capture_attestation::launcher::{self, LauncherFacts, ReceiptInput, SessionMaterial};
use crate::capture_attestation::mac;
use crate::capture_attestation::messages::{self, Body, ChildFinal, Hash, Ready, Start};
use crate::capture_attestation::{
    EVIDENCE_FILE_NAME_V2, MESSAGE_LOG_FILE_NAME, ProtoError, RECORDER_IDS, ReasonCode, fail,
};

use self::ipc::Channel;
use self::job::Job;
use self::process::{ChildProcess, SpawnRequest};
use self::random::BcryptRandom;

/// How the launcher is asked to run.
#[derive(Clone, Debug)]
pub struct LauncherOptions {
    /// Executable to launch. Must be absolute.
    pub image: PathBuf,
    /// Capture directory. Created if absent; must be empty if present.
    pub capture_root: PathBuf,
    /// Extra arguments after the two IPC arguments.
    pub child_args: Vec<String>,
    /// How long to wait for each child message.
    pub message_timeout: Duration,
    /// How long to wait for the child to exit after `CHILD_FINAL`.
    pub exit_timeout: Duration,
    /// Refuse to launch if the image does not hash to this value.
    pub expected_image_sha256: Option<Hash>,
}

/// What the launcher did.
#[derive(Clone, Debug)]
pub struct LauncherOutcome {
    pub evidence_path: PathBuf,
    pub evidence_sha256: Hash,
    pub pid: u32,
    pub exit_code: i32,
}

/// Runs one capture. Returns `Err` without writing evidence when the protocol
/// could not be completed; the message log and any artifacts stay on disk.
pub fn run(options: &LauncherOptions) -> Result<LauncherOutcome, ProtoError> {
    let image = prepare_image(&options.image)?;
    let capture_root = prepare_capture_root(&options.capture_root)?;
    let mut random = BcryptRandom;
    let material = launcher::generate_material(&mut random)?;
    let image_pre = launcher::hash_file(&image)?;
    if let Some(expected) = options.expected_image_sha256
        && expected != image_pre
    {
        return fail(
            ReasonCode::ExecutableMismatch,
            format!(
                "{}: hash {} is not the expected {}",
                image.display(),
                crate::capture_attestation::codec::encode_hex(&image_pre),
                crate::capture_attestation::codec::encode_hex(&expected)
            ),
        );
    }

    let job = Job::create()?;
    let mut channel = Channel::open()?;
    let ends = channel.child_ends();
    let mut arguments = vec![
        "--c01-ipc-in".to_string(),
        handle_text(ends.ipc_in),
        "--c01-ipc-out".to_string(),
        handle_text(ends.ipc_out),
    ];
    arguments.extend(options.child_args.iter().cloned());
    let inherited = [ends.ipc_in, ends.ipc_out];
    let child = ChildProcess::spawn(SpawnRequest {
        image: &image,
        args: &arguments,
        inherited: &inherited,
    })?;
    if let Err(error) = job.assign(child.process_handle()) {
        // The child is still suspended: it is terminated before it can run a
        // single instruction outside the job.
        child.terminate(1);
        return Err(error);
    }
    channel.close_child_ends();
    child.resume()?;

    let creation_filetime = child.creation_filetime()?;
    let image_path = image.to_string_lossy().to_string();
    let start = Body::Start(Start {
        session_id: material.session_id,
        challenge: material.challenge,
        executable_sha256: image_pre,
        pid: child.pid(),
        process_creation_filetime: creation_filetime,
        image_path: image_path.clone(),
        launcher_nonce: material.launcher_nonce,
    });
    let mut log = Vec::new();
    let grant = SessionGrant {
        session_id: material.session_id,
        capture_root: capture_root.to_string_lossy().to_string(),
        session_key: material.session_key,
    };
    channel.send(&grant.encode_payload()?)?;
    let start_message = messages::sign_body(&material.session_key, &start)?;
    channel.send(&start_message)?;
    log.extend_from_slice(&encode_frame(&start_message)?);

    let ready = receive(&mut channel, options.message_timeout, &material, "READY")?;
    let Body::Ready(ready_body) = &ready.body else {
        return fail(
            ReasonCode::MessageOrder,
            format!("expected READY, received {}", ready.body.type_name()),
        );
    };
    check_ready(ready_body)?;
    log.extend_from_slice(&encode_frame(&ready.signed)?);

    channel.send(&handshake::encode_shutdown_request()?)?;

    let final_message = receive(
        &mut channel,
        options.message_timeout,
        &material,
        "CHILD_FINAL",
    )?;
    let Body::ChildFinal(final_body) = &final_message.body else {
        return fail(
            ReasonCode::MessageOrder,
            format!(
                "expected CHILD_FINAL, received {}",
                final_message.body.type_name()
            ),
        );
    };
    check_child_final(final_body)?;
    log.extend_from_slice(&encode_frame(&final_message.signed)?);

    fs::write(capture_root.join(MESSAGE_LOG_FILE_NAME), &log).map_err(|error| {
        ProtoError::new(
            ReasonCode::Io,
            format!("cannot write the message log: {error}"),
        )
    })?;

    let exit = match child.exit_facts(options.exit_timeout) {
        Ok(exit) => exit,
        Err(error) => {
            job.terminate(1);
            return Err(error);
        }
    };
    let image_post = launcher::hash_file(&image)?;
    let declared: Vec<String> = final_body
        .artifacts
        .iter()
        .map(|artifact| artifact.path.clone())
        .collect();
    let artifacts = launcher::measure_artifacts(&capture_root, &declared)?;

    let session_envelope = dpapi::protect_session(&material.session_key, material.session_id)?;
    let receipt_envelope = dpapi::protect_receipt(&material.receipt_key, material.session_id)?;
    let evidence = launcher::build_receipt(ReceiptInput {
        material: &material,
        image_path,
        session_envelope,
        receipt_envelope,
        facts: LauncherFacts {
            pid: child.pid(),
            process_creation_filetime: creation_filetime,
            process_exit_filetime: exit.exit_filetime,
            process_exit_code: exit.exit_code,
            executable_sha256_pre: image_pre,
            executable_sha256_post: image_post,
            artifacts,
        },
    })?;
    let bytes = encode_evidence(&evidence)?;
    let evidence_path = write_atomically(&capture_root, EVIDENCE_FILE_NAME_V2, &bytes)?;
    let evidence_sha256 = launcher::hash_file(&evidence_path)?;
    Ok(LauncherOutcome {
        evidence_path,
        evidence_sha256,
        pid: child.pid(),
        exit_code: exit.exit_code,
    })
}

struct Authenticated {
    body: Body,
    signed: Vec<u8>,
}

fn receive(
    channel: &mut Channel,
    timeout: Duration,
    material: &SessionMaterial,
    expected: &str,
) -> Result<Authenticated, ProtoError> {
    let payload = channel.recv(timeout)?;
    let decoded = messages::decode_message(&payload)?;
    mac::verify(
        &material.session_key,
        decoded.body.domain(),
        decoded.body_bytes.as_bytes(),
        &decoded.mac,
    )?;
    if decoded.body.type_name() != expected {
        return fail(
            ReasonCode::MessageOrder,
            format!("expected {expected}, received {}", decoded.body.type_name()),
        );
    }
    if decoded.body.session_id() != material.session_id {
        return fail(
            ReasonCode::SessionMismatch,
            format!("{expected}: session id does not match the grant"),
        );
    }
    if decoded.body.challenge() != material.challenge {
        return fail(
            ReasonCode::ChallengeMismatch,
            format!("{expected}: challenge does not match the grant"),
        );
    }
    Ok(Authenticated {
        body: decoded.body,
        signed: payload,
    })
}

fn check_ready(ready: &Ready) -> Result<(), ProtoError> {
    if !ready.initialized {
        return fail(
            ReasonCode::RecorderNotInitialized,
            "READY reports a recorder that is not initialized",
        );
    }
    if ready.recorder_set != RECORDER_IDS {
        return fail(
            ReasonCode::RecorderSet,
            format!(
                "READY reports recorder set [{}]; expected [{}]",
                ready.recorder_set.join(", "),
                RECORDER_IDS.join(", ")
            ),
        );
    }
    Ok(())
}

fn check_child_final(final_message: &ChildFinal) -> Result<(), ProtoError> {
    if !final_message.shutdown_complete {
        return fail(
            ReasonCode::ShutdownIncomplete,
            "CHILD_FINAL does not report a completed shutdown",
        );
    }
    Ok(())
}

fn prepare_image(image: &Path) -> Result<PathBuf, ProtoError> {
    if !image.is_absolute() {
        return fail(
            ReasonCode::Io,
            format!("{}: the image path must be absolute", image.display()),
        );
    }
    fs::canonicalize(image).map_err(|error| {
        ProtoError::new(
            ReasonCode::Io,
            format!("{}: cannot resolve the image: {error}", image.display()),
        )
    })
}

/// Prepares an empty capture directory and refuses reparse points.
fn prepare_capture_root(root: &Path) -> Result<PathBuf, ProtoError> {
    if root.exists() {
        let attributes = unsafe { GetFileAttributesW(wide(root).as_ptr()) };
        if attributes == INVALID_FILE_ATTRIBUTES {
            return fail(
                ReasonCode::Io,
                format!("{}: cannot read attributes", root.display()),
            );
        }
        if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return fail(
                ReasonCode::ArtifactPathEscape,
                format!("{}: the capture root is a reparse point", root.display()),
            );
        }
        let entries = fs::read_dir(root)
            .map_err(|error| {
                ProtoError::new(
                    ReasonCode::Io,
                    format!("{}: cannot list: {error}", root.display()),
                )
            })?
            .count();
        if entries > 0 {
            return fail(
                ReasonCode::Io,
                format!("{}: the capture root is not empty", root.display()),
            );
        }
        return fs::canonicalize(root).map_err(|error| {
            ProtoError::new(
                ReasonCode::Io,
                format!("{}: cannot resolve: {error}", root.display()),
            )
        });
    }
    fs::create_dir_all(root).map_err(|error| {
        ProtoError::new(
            ReasonCode::Io,
            format!("{}: cannot create: {error}", root.display()),
        )
    })?;
    fs::canonicalize(root).map_err(|error| {
        ProtoError::new(
            ReasonCode::Io,
            format!("{}: cannot resolve: {error}", root.display()),
        )
    })
}

/// Writes `bytes` to a temporary name and renames it into place, so a crash never
/// leaves a half-written evidence file that the verifier would read.
fn write_atomically(root: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, ProtoError> {
    let staged = root.join(format!("{name}.tmp"));
    let final_path = root.join(name);
    fs::write(&staged, bytes).map_err(|error| {
        ProtoError::new(
            ReasonCode::Io,
            format!("{}: cannot write: {error}", staged.display()),
        )
    })?;
    fs::rename(&staged, &final_path).map_err(|error| {
        ProtoError::new(
            ReasonCode::Io,
            format!(
                "{}: cannot rename into place: {error}",
                final_path.display()
            ),
        )
    })?;
    Ok(final_path)
}

fn handle_text(handle: windows_sys::Win32::Foundation::HANDLE) -> String {
    format!("{}", handle as usize)
}

fn wide(path: &Path) -> Vec<u16> {
    let mut units: Vec<u16> = path.as_os_str().encode_wide().collect();
    units.push(0);
    units
}
