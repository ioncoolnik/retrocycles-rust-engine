//! Deterministic Windows test child for the C01 launcher.
//!
//! This is not the game recorder and not the Phase 2B recorder handshake. It is a
//! protocol-conforming child that exists so the launcher, the inherited pipe, job
//! containment, process exit facts and the v2 receipt can be exercised on a
//! Windows host before the native recorder is wired in.
//!
//! It behaves deterministically: given a grant and a `START`, it emits exactly one
//! `READY` and one `CHILD_FINAL`, declares no artifacts (the legitimate
//! zero-record case), reports zero accounting for every recorder, and exits with
//! `--exit-code`.
//!
//! Usage:
//!
//! ```text
//! c01-capture-test-child --c01-ipc-in <handle> --c01-ipc-out <handle>
//!                        [--exit-code <n>] [--build-label <text>]
//! ```
//!
//! Exit codes: the value of `--exit-code` (default 0); `1` protocol failure; `3`
//! not a Windows build.

use std::process::ExitCode;

#[cfg(windows)]
fn main() -> ExitCode {
    windows_main()
}

#[cfg(not(windows))]
fn main() -> ExitCode {
    eprintln!("c01-capture-test-child: this child is Windows-only.");
    ExitCode::from(3)
}

#[cfg(windows)]
fn windows_main() -> ExitCode {
    use retrocycles_arena_bridge::capture_attestation::RECORDER_IDS;
    use retrocycles_arena_bridge::capture_attestation::handshake::SessionGrant;
    use retrocycles_arena_bridge::capture_attestation::handshake::decode_shutdown_request;
    use retrocycles_arena_bridge::capture_attestation::launcher;
    use retrocycles_arena_bridge::capture_attestation::launcher::windows::ChildPipe;
    use retrocycles_arena_bridge::capture_attestation::mac;
    use retrocycles_arena_bridge::capture_attestation::messages::{
        self, Accounting, Artifact, Body, ChildFinal, Ready,
    };
    use retrocycles_arena_bridge::native_event_stream::{
        self, ATTRIBUTION_DIRECT, KIND_ACTION, NativeEventInput, NativeEventRecorder, RELATION_NONE,
    };
    use sha2::{Digest, Sha256};

    let mut ipc_in = None;
    let mut ipc_out = None;
    let mut exit_code: i32 = 0;
    let mut build_label = "RETROCYCLES-C01-TEST-CHILD-BUILD-v1".to_string();
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--c01-ipc-in" => match args.next().and_then(|value| value.parse::<usize>().ok()) {
                Some(value) => ipc_in = Some(value as *mut core::ffi::c_void),
                None => return fail("--c01-ipc-in needs a handle value"),
            },
            "--c01-ipc-out" => match args.next().and_then(|value| value.parse::<usize>().ok()) {
                Some(value) => ipc_out = Some(value as *mut core::ffi::c_void),
                None => return fail("--c01-ipc-out needs a handle value"),
            },
            "--exit-code" => match args.next().and_then(|value| value.parse::<i32>().ok()) {
                Some(value) => exit_code = value,
                None => return fail("--exit-code needs a number"),
            },
            "--build-label" => match args.next() {
                Some(value) => build_label = value,
                None => return fail("--build-label needs a value"),
            },
            other => return fail(&format!("unknown argument \"{other}\"")),
        }
    }
    let (Some(ipc_in), Some(ipc_out)) = (ipc_in, ipc_out) else {
        return fail("--c01-ipc-in and --c01-ipc-out are required");
    };
    let mut pipe = ChildPipe::adopt(ipc_in, ipc_out);

    let grant = match pipe
        .recv()
        .and_then(|payload| SessionGrant::decode_payload(&payload))
    {
        Ok(grant) => grant,
        Err(error) => return fail(&format!("{}: {}", error.code().as_str(), error.detail())),
    };
    let start = match pipe
        .recv()
        .and_then(|payload| messages::decode_message(&payload))
    {
        Ok(decoded) => decoded,
        Err(error) => return fail(&format!("{}: {}", error.code().as_str(), error.detail())),
    };
    if let Err(error) = mac::verify(
        &grant.session_key,
        start.body.domain(),
        start.body_bytes.as_bytes(),
        &start.mac,
    ) {
        return fail(&format!("{}: {}", error.code().as_str(), error.detail()));
    }
    let Body::Start(start_body) = start.body else {
        return fail("expected START as the first authenticated message");
    };
    if start_body.session_id != grant.session_id {
        return fail("START session id does not match the grant");
    }

    let mut build = Sha256::new();
    build.update(build_label.as_bytes());
    let recorder_build_id: [u8; 32] = build.finalize().into();

    let ready = Body::Ready(Ready {
        session_id: start_body.session_id,
        challenge: start_body.challenge,
        pid: start_body.pid,
        process_creation_filetime: start_body.process_creation_filetime,
        recorder_set: RECORDER_IDS.iter().map(|id| (*id).to_string()).collect(),
        initialized: true,
        recorder_build_id,
    });
    let signed = match messages::sign_body(&grant.session_key, &ready) {
        Ok(signed) => signed,
        Err(error) => return fail(&format!("{}: {}", error.code().as_str(), error.detail())),
    };
    if let Err(error) = pipe.send(&signed) {
        return fail(&format!("{}: {}", error.code().as_str(), error.detail()));
    }

    let shutdown = match pipe.recv() {
        Ok(payload) => payload,
        Err(error) => return fail(&format!("{}: {}", error.code().as_str(), error.detail())),
    };
    if let Err(error) = decode_shutdown_request(&shutdown) {
        return fail(&format!("{}: {}", error.code().as_str(), error.detail()));
    }

    let capture_start = filetime_now();
    // One real native event, written through the same recorder the game uses, so
    // the artifact decodes with the verifier's built-in readers instead of being
    // an opaque blob. The bytes are deterministic for a given session.
    let mut events = match NativeEventRecorder::start(
        std::path::PathBuf::from(&grant.capture_root).join("native_events"),
        grant.session_id,
    ) {
        Ok(events) => events,
        Err(error) => return fail(&format!("cannot start the native event recorder: {error}")),
    };
    events.emit(NativeEventInput {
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
    let stats = events.finish();
    let artifact_path = format!("native_events/{}", native_event_stream::FILE_NAME);
    let artifact_file = std::path::PathBuf::from(&grant.capture_root).join(&artifact_path);
    let size_bytes = match std::fs::metadata(&artifact_file) {
        Ok(metadata) => metadata.len(),
        Err(error) => return fail(&format!("cannot stat the artifact: {error}")),
    };
    let sha256 = match launcher::hash_file(&artifact_file) {
        Ok(hash) => hash,
        Err(error) => return fail(&format!("cannot hash the artifact: {}", error.detail())),
    };
    let artifacts = vec![Artifact {
        path: artifact_path,
        size_bytes,
        sha256,
    }];
    let capture_end = filetime_now();

    let accounting: Vec<Accounting> = RECORDER_IDS
        .iter()
        .map(|id| {
            let is_events = *id == "native_events";
            Accounting {
                recorder_id: (*id).to_string(),
                accepted: if is_events { stats.accepted } else { 0 },
                enqueued: if is_events { stats.accepted } else { 0 },
                persisted: if is_events { stats.persisted } else { 0 },
                explicitly_rejected: 0,
                queue_dropped: 0,
                worker_dropped: if is_events { stats.dropped } else { 0 },
                write_errors: if is_events { stats.write_errors } else { 0 },
                partial_records: 0,
                remaining_queued: 0,
                remaining_in_progress: 0,
            }
        })
        .collect();
    let final_message = Body::ChildFinal(ChildFinal {
        session_id: start_body.session_id,
        challenge: start_body.challenge,
        pid: start_body.pid,
        process_creation_filetime: start_body.process_creation_filetime,
        capture_start_filetime: capture_start,
        capture_end_filetime: capture_end,
        recorder_set: RECORDER_IDS.iter().map(|id| (*id).to_string()).collect(),
        accounting,
        shutdown_complete: true,
        artifacts,
    });
    let signed = match messages::sign_body(&grant.session_key, &final_message) {
        Ok(signed) => signed,
        Err(error) => return fail(&format!("{}: {}", error.code().as_str(), error.detail())),
    };
    if let Err(error) = pipe.send(&signed) {
        return fail(&format!("{}: {}", error.code().as_str(), error.detail()));
    }
    ExitCode::from(exit_code as u8)
}

#[cfg(windows)]
fn fail(detail: &str) -> ExitCode {
    eprintln!("c01-capture-test-child: {detail}");
    ExitCode::from(1)
}

#[cfg(windows)]
fn filetime_now() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    const EPOCH_DIFFERENCE_SECONDS: u64 = 11_644_473_600;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    (now.as_secs() + EPOCH_DIFFERENCE_SECONDS) * 10_000_000 + u64::from(now.subsec_nanos()) / 100
}
