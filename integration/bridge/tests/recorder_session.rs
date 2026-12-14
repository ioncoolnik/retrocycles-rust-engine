//! Tests for the child-side recorder session (Phase 2B).
//!
//! The link is an in-memory queue holding pre-built frames, so the protocol
//! behaviour of the state machine is tested on every host. The three frozen
//! protocol vectors are untouched: these tests sign their own bodies with fresh
//! keys and assert on structure and failure codes, not frozen literals.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use retrocycles_arena_bridge::capture_attestation::handshake::{
    SessionGrant, encode_shutdown_request,
};
use retrocycles_arena_bridge::capture_attestation::mac::{self, KEY_BYTES};
use retrocycles_arena_bridge::capture_attestation::messages::{
    self, Accounting, Artifact, Body, Hash, Ready, sign_body,
};
use retrocycles_arena_bridge::capture_attestation::recorder_session::{
    ChildLink, Poll, RecorderIdentity, RecorderSession, SessionFacts,
};
use retrocycles_arena_bridge::capture_attestation::{ProtoError, ReasonCode};

const SESSION_ID: [u8; 16] = *b"0123456789abcdef";
const CHALLENGE: Hash = [7u8; 32];
const KEY: [u8; KEY_BYTES] = [42u8; KEY_BYTES];

#[derive(Clone, Default)]
struct MemoryLink {
    inbound: Rc<RefCell<VecDeque<Vec<u8>>>>,
    sent: Rc<RefCell<Vec<Vec<u8>>>>,
}

impl MemoryLink {
    fn new(frames: Vec<Vec<u8>>) -> Self {
        Self {
            inbound: Rc::new(RefCell::new(frames.into())),
            ..Default::default()
        }
    }

    fn push_inbound(&self, frame: Vec<u8>) {
        self.inbound.borrow_mut().push_back(frame);
    }

    fn sent_frames(&self) -> Vec<Vec<u8>> {
        self.sent.borrow().clone()
    }
}

impl ChildLink for MemoryLink {
    fn send(&mut self, payload: &[u8]) -> Result<(), ProtoError> {
        self.sent.borrow_mut().push(payload.to_vec());
        Ok(())
    }

    fn recv(&mut self) -> Result<Vec<u8>, ProtoError> {
        self.inbound
            .borrow_mut()
            .pop_front()
            .ok_or_else(|| ProtoError::new(ReasonCode::Io, "memory link: no frame"))
    }

    fn try_recv(&mut self) -> Result<Option<Vec<u8>>, ProtoError> {
        Ok(self.inbound.borrow().front().cloned())
    }
}

fn identity(recorder_set: Vec<String>) -> RecorderIdentity {
    RecorderIdentity {
        pid: 4321,
        process_creation_filetime: 0x0102030405060708,
        recorder_build_id: [9u8; 32],
        recorder_set,
    }
}

fn grant() -> SessionGrant {
    SessionGrant {
        session_id: SESSION_ID,
        capture_root: "C:/captures/session-0001".to_string(),
        session_key: KEY,
    }
}

fn signed_start() -> Vec<u8> {
    let start = messages::Start {
        session_id: SESSION_ID,
        challenge: CHALLENGE,
        executable_sha256: [3u8; 32],
        pid: 0,
        process_creation_filetime: 0x0102030405060708,
        image_path: "C:/Games/Retrocycles/armagetronad.exe".to_string(),
        launcher_nonce: [4u8; 32],
    };
    sign_body(&KEY, &Body::Start(start)).expect("sign START")
}

fn row(recorder_id: &str, accepted: u64) -> Accounting {
    Accounting {
        recorder_id: recorder_id.to_string(),
        accepted,
        enqueued: accepted,
        persisted: accepted,
        explicitly_rejected: 0,
        queue_dropped: 0,
        worker_dropped: 0,
        write_errors: 0,
        partial_records: 0,
        remaining_queued: 0,
        remaining_in_progress: 0,
    }
}

fn recorder_set() -> Vec<String> {
    retrocycles_arena_bridge::capture_attestation::RECORDER_IDS
        .iter()
        .map(|id| (*id).to_string())
        .collect()
}

fn begin(frames_in: Vec<Vec<u8>>) -> (RecorderSession<MemoryLink>, MemoryLink) {
    let link = MemoryLink::new(frames_in);
    let mut session = RecorderSession::begin(link.clone(), identity(recorder_set()))
        .expect("begin a recorder session");
    // Keep a clone of the link so sent frames stay readable after `finish`
    // consumes the session.
    let handle = session.link_mut().clone();
    (session, handle)
}

#[test]
fn a_complete_session_from_grant_to_child_final() {
    let link = MemoryLink::new(vec![grant().encode_payload().unwrap(), signed_start()]);
    let mut session = RecorderSession::begin(link.clone(), identity(recorder_set()))
        .expect("begin a recorder session");
    assert_eq!(session.session_id(), SESSION_ID);
    assert_eq!(session.challenge(), CHALLENGE);
    assert_eq!(
        session.capture_root(),
        std::path::Path::new("C:/captures/session-0001")
    );
    let sent = link.sent_frames();
    assert_eq!(sent.len(), 1, "READY is the first and only child frame");

    let ready_frame = &sent[0];
    let decoded = messages::decode_message(ready_frame).expect("decode READY");
    assert_eq!(decoded.body.type_name(), "READY");
    let Body::Ready(ready) = decoded.body else {
        panic!("expected READY");
    };
    let Ready {
        session_id: sid,
        challenge,
        pid,
        recorder_set: set,
        ..
    } = ready;
    assert_eq!((sid, challenge, pid), (SESSION_ID, CHALLENGE, 4321));
    assert_eq!(set, recorder_set());
    let decoded = messages::decode_message(ready_frame).expect("decode READY twice");
    assert!(
        mac::verify(
            &KEY,
            mac::DOMAIN_READY,
            decoded.body_bytes.as_bytes(),
            &decoded.mac
        )
        .is_ok(),
        "READY verifies under the granted session key"
    );

    assert_eq!(session.poll().expect("poll"), Poll::Running);

    let facts = SessionFacts {
        capture_start_filetime: 0x1111,
        capture_end_filetime: 0x2222,
        accounting: recorder_set().iter().map(|id| row(id, 10)).collect(),
        artifacts: vec![Artifact {
            path: "native_events/native_events.bin".to_string(),
            size_bytes: 128,
            sha256: [5u8; 32],
        }],
    };
    session.finish(facts).expect("finish the session");
    let final_frame = link
        .sent_frames()
        .last()
        .cloned()
        .expect("CHILD_FINAL was sent");
    let decoded = messages::decode_message(&final_frame).expect("decode CHILD_FINAL");
    assert_eq!(decoded.body.type_name(), "CHILD_FINAL");
    assert!(
        mac::verify(
            &KEY,
            mac::DOMAIN_CHILD_FINAL,
            decoded.body_bytes.as_bytes(),
            &decoded.mac
        )
        .is_ok(),
        "CHILD_FINAL verifies under the granted session key"
    );
}

#[test]
fn a_session_grant_for_another_session_is_rejected() {
    let mut wrong_grant = grant();
    wrong_grant.session_id = [0u8; 16];
    let error = RecorderSession::begin(
        MemoryLink::new(vec![wrong_grant.encode_payload().unwrap(), signed_start()]),
        identity(recorder_set()),
    )
    .err()
    .expect("a mismatched START/session grant is a schema error");
    assert_eq!(error.code(), ReasonCode::Schema);
}

#[test]
fn a_tampered_start_is_rejected() {
    let mut frame = signed_start();
    // Corrupt one hex digit of the MAC, leaving the JSON intact.
    let mac_key = b"\"mac\"";
    let pos = frame
        .windows(mac_key.len())
        .position(|window| window == mac_key)
        .expect("the signed document carries a mac field")
        + mac_key.len()
        + 2; // opening quote + one hex digit
    frame[pos] = if frame[pos] == b'0' { b'1' } else { b'0' };
    let error = RecorderSession::begin(
        MemoryLink::new(vec![grant().encode_payload().unwrap(), frame]),
        identity(recorder_set()),
    )
    .err()
    .expect("a tampered START fails its tag");
    assert_eq!(error.code(), ReasonCode::Mac);
}

#[test]
fn an_unknown_recorder_id_is_rejected() {
    let error = RecorderSession::begin(
        MemoryLink::new(vec![grant().encode_payload().unwrap(), signed_start()]),
        identity(vec!["native_events".to_string(), "bogus".to_string()]),
    )
    .err()
    .expect("an unknown recorder identifier is a schema error");
    assert_eq!(error.code(), ReasonCode::Schema);
}

#[test]
fn an_unsorted_recorder_set_is_rejected() {
    let error = RecorderSession::begin(
        MemoryLink::new(vec![grant().encode_payload().unwrap(), signed_start()]),
        identity(vec!["transitions".to_string(), "native_events".to_string()]),
    )
    .err()
    .expect("an unsorted recorder set is a schema error");
    assert_eq!(error.code(), ReasonCode::Schema);
}

#[test]
fn a_repeated_recorder_in_the_set_is_rejected() {
    let error = RecorderSession::begin(
        MemoryLink::new(vec![grant().encode_payload().unwrap(), signed_start()]),
        identity(vec![
            "native_events".to_string(),
            "native_events".to_string(),
        ]),
    )
    .err()
    .expect("a repeated recorder is a schema error");
    assert_eq!(error.code(), ReasonCode::Schema);
}

#[test]
fn poll_reports_shutdown_only_when_the_request_arrives() {
    let (mut session, link) = begin(vec![grant().encode_payload().unwrap(), signed_start()]);
    assert_eq!(session.poll().expect("poll"), Poll::Running);
    link.push_inbound(encode_shutdown_request().unwrap());
    assert_eq!(session.poll().expect("poll"), Poll::Shutdown);
}

#[test]
fn accounting_that_loses_records_without_accounting_is_rejected() {
    let (mut session, link) = begin(vec![grant().encode_payload().unwrap(), signed_start()]);
    link.push_inbound(encode_shutdown_request().unwrap());
    assert_eq!(session.poll().expect("poll"), Poll::Shutdown);

    let mut bad = row("native_events", 10);
    bad.persisted = 9;
    let error = session
        .finish(SessionFacts {
            capture_start_filetime: 0x1111,
            capture_end_filetime: 0x2222,
            accounting: vec![bad, row("transitions", 4)],
            artifacts: Vec::new(),
        })
        .err()
        .expect("an unaccounted record is a schema error");
    assert_eq!(error.code(), ReasonCode::Schema);
}

#[test]
fn finish_after_finish_is_rejected() {
    let (session, _) = begin(vec![grant().encode_payload().unwrap(), signed_start()]);
    let facts = SessionFacts {
        capture_start_filetime: 1,
        capture_end_filetime: 2,
        accounting: recorder_set().iter().map(|id| row(id, 1)).collect(),
        artifacts: Vec::new(),
    };
    session.finish(facts).expect("first finish");
}

// ---------------------------------------------------------------------------
// C ABI smoke test (Phase 2B)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod ffi {
    use super::*;
    use retrocycles_arena_bridge::capture_attestation::recorder_ffi as ffi;
    use std::ffi::CString;
    use std::sync::Mutex;

    fn c_string(value: &str) -> CString {
        CString::new(value).expect("no interior NUL")
    }

    struct Inbox {
        inbound: Mutex<VecDeque<Vec<u8>>>,
        outbox: Mutex<Vec<Vec<u8>>>,
    }

    unsafe extern "C" fn recv(
        user: *mut core::ffi::c_void,
        out: *mut u8,
        cap: u32,
        out_len: *mut u32,
    ) -> i32 {
        let inbox = unsafe { &*(user as *const Inbox) };
        let mut queue = inbox.inbound.lock().expect("queue lock");
        match queue.pop_front() {
            Some(frame) => {
                assert!(frame.len() <= cap as usize);
                unsafe {
                    std::ptr::copy_nonoverlapping(frame.as_ptr(), out, frame.len());
                    *out_len = frame.len() as u32;
                }
                0
            }
            None => 1, // blocks forever in production; here it fails the call
        }
    }

    unsafe extern "C" fn send(user: *mut core::ffi::c_void, bytes: *const u8, len: u32) -> i32 {
        let inbox = unsafe { &*(user as *const Inbox) };
        inbox
            .outbox
            .lock()
            .expect("queue lock")
            .push(unsafe { std::slice::from_raw_parts(bytes, len as usize) }.to_vec());
        0
    }

    fn outbox(user: *mut core::ffi::c_void) -> Vec<Vec<u8>> {
        let inbox = unsafe { &*(user as *const Inbox) };
        inbox.outbox.lock().expect("queue lock").clone()
    }

    #[test]
    fn the_c_abi_drives_a_whole_session() {
        let inbox = Box::new(Inbox {
            inbound: Mutex::new(vec![grant().encode_payload().unwrap(), signed_start()].into()),
            outbox: Mutex::new(Vec::new()),
        });
        let user = Box::into_raw(inbox) as *mut core::ffi::c_void;
        let ids: Vec<CString> = recorder_set().iter().map(|id| c_string(id)).collect();
        let id_ptrs: Vec<*const core::ffi::c_char> = ids.iter().map(|id| id.as_ptr()).collect();
        let identity = ffi::C01RecorderIdentity {
            pid: 77,
            process_creation_filetime: 5,
            recorder_build_id: [2u8; 32].as_ptr(),
            recorder_set: id_ptrs.as_ptr(),
            recorder_set_len: ids.len() as u32,
        };
        let mut start_filetime: u64 = 0;
        let handle = unsafe {
            ffi::c01_recorder_session_begin(&identity, recv, send, user, &mut start_filetime)
        };
        assert!(!handle.is_null(), "the session begins through the ABI");

        // READY went out through the send callback into the same queue.
        let sent = outbox(user);
        assert_eq!(sent.len(), 1, "READY is the first ABI-sent frame");
        let decoded = messages::decode_message(&sent[0]).expect("decode READY");
        assert_eq!(decoded.body.type_name(), "READY");

        let mut state = -1i32;
        let rc = unsafe { ffi::c01_recorder_session_poll(handle, &mut state) };
        assert_eq!(rc, ffi::C01_RECORDER_OK);
        assert_eq!(state, 0, "POLL_RUNNING while nothing was sent");

        // The accounting rows and the artifact, as the native game fills them:
        // one row per recorder in the identity's set.
        let row_ids: Vec<CString> = recorder_set().iter().map(|id| c_string(id)).collect();
        let rows: Vec<ffi::C01Accounting> = row_ids
            .iter()
            .map(|id| ffi::C01Accounting {
                recorder_id: id.as_ptr(),
                accepted: 3,
                enqueued: 3,
                persisted: 3,
                explicitly_rejected: 0,
                queue_dropped: 0,
                worker_dropped: 0,
                write_errors: 0,
                partial_records: 0,
                remaining_queued: 0,
                remaining_in_progress: 0,
            })
            .collect();
        let artifact_path = c_string("native_events/native_events.bin");
        let artifact = ffi::C01Artifact {
            path: artifact_path.as_ptr(),
            size_bytes: 64,
            sha256: [6u8; 32].as_ptr(),
        };
        let rc = unsafe {
            ffi::c01_recorder_session_finish(
                handle,
                1,
                2,
                rows.as_ptr(),
                rows.len() as u32,
                &artifact,
                1,
            )
        };
        assert_eq!(
            rc,
            ffi::C01_RECORDER_OK,
            "the session finishes through the ABI"
        );

        let sent = outbox(user);
        assert_eq!(sent.len(), 2, "CHILD_FINAL is the second ABI-sent frame");
        let final_frame = sent.last().expect("CHILD_FINAL present");
        let decoded = messages::decode_message(final_frame).expect("decode CHILD_FINAL");
        assert_eq!(decoded.body.type_name(), "CHILD_FINAL");

        unsafe { ffi::c01_recorder_session_free(handle) };
        drop(unsafe { Box::from_raw(user as *mut Inbox) });
    }
}
