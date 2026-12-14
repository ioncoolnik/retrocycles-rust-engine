//! C ABI for the Phase 2B native recorder session.
//!
//! The game process is the protocol child. It links this crate as a static
//! library and drives the recorder session through these five entry points:
//! `c01_recorder_session_begin`, `c01_recorder_session_poll`,
//! `c01_recorder_session_wait_for_shutdown`, `c01_recorder_session_finish` and
//! `c01_recorder_session_free`. The transport is inverted: instead of holding
//! pipe handles, the caller registers a `recv` callback (blocking) and a `send`
//! callback, so the same ABI works on the Windows inherited pipes and on any
//! future transport. Callbacks return `0` on success and non-zero to abort the
//! session with an I/O error.
//!
//! Nothing here changes the wire format: the bytes are the same signed
//! documents the launcher and the deterministic test child exchange, verified by
//! the same frozen tests.

use std::ffi::c_int;
use std::sync::Mutex;

use crate::capture_attestation::recorder_session::{
    ChildLink, Poll, RecorderIdentity, RecorderSession, SessionFacts,
};
use crate::capture_attestation::{ProtoError, ReasonCode};

pub const C01_RECORDER_OK: i32 = 0;
pub const C01_RECORDER_PROTOCOL_ERROR: i32 = 1;
pub const C01_RECORDER_IO_ERROR: i32 = 2;
pub const C01_RECORDER_NOT_RUNNING: i32 = 3;

// The alias names mirror the C header's typedefs, so they keep C snake case.
#[allow(non_camel_case_types)]
pub type c01_recv_cb = unsafe extern "C" fn(
    user: *mut core::ffi::c_void,
    out: *mut u8,
    cap: u32,
    out_len: *mut u32,
) -> c_int;
#[allow(non_camel_case_types)]
pub type c01_send_cb =
    unsafe extern "C" fn(user: *mut core::ffi::c_void, bytes: *const u8, len: u32) -> c_int;

struct CallbackLink {
    recv: c01_recv_cb,
    send: c01_send_cb,
    user: *mut core::ffi::c_void,
}

// The launcher owns the process lifetime; the callbacks live exactly as long as
// the session that was built from them.
unsafe impl Send for CallbackLink {}

impl CallbackLink {
    fn error(&self) -> ProtoError {
        ProtoError::new(ReasonCode::Io, "recorder link callback failed")
    }
}

impl ChildLink for CallbackLink {
    fn send(&mut self, payload: &[u8]) -> Result<(), ProtoError> {
        if payload.len() > u32::MAX as usize {
            return Err(self.error());
        }
        let len = payload.len();
        // SAFETY: the caller-supplied callback owns its user pointer and reads
        // exactly `len` bytes from `bytes`.
        let rc = unsafe { (self.send)(self.user, payload.as_ptr(), len as u32) };
        if rc == 0 { Ok(()) } else { Err(self.error()) }
    }

    fn recv(&mut self) -> Result<Vec<u8>, ProtoError> {
        let mut buffer = vec![0u8; 1 << 20];
        loop {
            let mut out_len: u32 = 0;
            // SAFETY: the caller-supplied callback owns its user pointer and
            // writes at most `buffer.len()` bytes into it.
            let rc = unsafe {
                (self.recv)(
                    self.user,
                    buffer.as_mut_ptr(),
                    buffer.len() as u32,
                    &mut out_len,
                )
            };
            if rc != 0 {
                return Err(self.error());
            }
            if out_len as usize > buffer.len() {
                return Err(self.error());
            }
            if out_len as usize == buffer.len() {
                // The frame did not fit; grow and ask again.
                let grown = buffer.len() * 2;
                buffer.resize(grown, 0);
                continue;
            }
            buffer.truncate(out_len as usize);
            return Ok(buffer);
        }
    }

    fn try_recv(&mut self) -> Result<Option<Vec<u8>>, ProtoError> {
        let mut buffer = vec![0u8; 1 << 20];
        let mut out_len: u32 = 0;
        // SAFETY: same contract as `recv`; rc 1 means the pipe has nothing
        // to read yet, which is exactly `None`.
        let rc = unsafe {
            (self.recv)(
                self.user,
                buffer.as_mut_ptr(),
                buffer.len() as u32,
                &mut out_len,
            )
        };
        match rc {
            0 => {
                if out_len as usize > buffer.len() {
                    return Err(self.error());
                }
                buffer.truncate(out_len as usize);
                Ok(Some(buffer))
            }
            1 => Ok(None),
            _ => Err(self.error()),
        }
    }
}

/// An opaque session handle.
pub struct RecorderSessionHandle {
    inner: Mutex<Option<RecorderSession<CallbackLink>>>,
}

/// Identity the native game fills from its own process facts.
#[repr(C)]
pub struct C01RecorderIdentity {
    pub pid: u32,
    pub process_creation_filetime: u64,
    pub recorder_build_id: *const u8,
    pub recorder_set: *const *const core::ffi::c_char,
    pub recorder_set_len: u32,
}

fn build_identity(raw: &C01RecorderIdentity) -> Result<RecorderIdentity, ProtoError> {
    if raw.recorder_build_id.is_null() || raw.recorder_set.is_null() {
        return Err(ProtoError::new(
            ReasonCode::Schema,
            "identity pointers are null",
        ));
    }
    // SAFETY: the caller supplies a readable 32-byte build id for the duration
    // of the call.
    let build = unsafe { *(raw.recorder_build_id as *const [u8; 32]) };
    let mut recorder_set = Vec::new();
    for index in 0..raw.recorder_set_len as usize {
        // SAFETY: the caller supplies a null-terminated UTF-8 string per entry.
        let c_string = unsafe { core::ffi::CStr::from_ptr(*raw.recorder_set.add(index)) };
        recorder_set.push(c_string.to_string_lossy().into_owned());
    }
    Ok(RecorderIdentity {
        pid: raw.pid,
        process_creation_filetime: raw.process_creation_filetime,
        recorder_build_id: build,
        recorder_set,
    })
}

/// Reads one frame from the pipe and returns its length, or 0 on EOF.
///
/// # Safety
/// The callbacks and the identity must outlive the session; `out` must be
/// writable for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn c01_recorder_session_begin(
    identity: *const C01RecorderIdentity,
    recv: c01_recv_cb,
    send: c01_send_cb,
    user: *mut core::ffi::c_void,
    session_start_filetime: *mut u64,
) -> *mut RecorderSessionHandle {
    if identity.is_null() || recv as usize == 0 || send as usize == 0 {
        return core::ptr::null_mut();
    }
    // SAFETY: the caller supplies readable identity data.
    let raw = unsafe { &*identity };
    let built = match build_identity(raw) {
        Ok(built) => built,
        Err(_) => return core::ptr::null_mut(),
    };
    let link = CallbackLink { recv, send, user };
    match RecorderSession::begin(link, built) {
        Ok(session) => {
            if !session_start_filetime.is_null() {
                // SAFETY: the caller supplies writable output.
                unsafe { *session_start_filetime = 0 };
            }
            Box::into_raw(Box::new(RecorderSessionHandle {
                inner: Mutex::new(Some(session)),
            }))
        }
        Err(_) => core::ptr::null_mut(),
    }
}

/// Returns `C01_RECORDER_OK` and writes `POLL_RUNNING`/`POLL_SHUTDOWN`.
///
/// # Safety
/// `handle` must come from `c01_recorder_session_begin` and `state` must be
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn c01_recorder_session_poll(
    handle: *mut RecorderSessionHandle,
    state: *mut i32,
) -> i32 {
    const POLL_RUNNING: i32 = 0;
    const POLL_SHUTDOWN: i32 = 1;
    if handle.is_null() || state.is_null() {
        return C01_RECORDER_IO_ERROR;
    }
    // SAFETY: the caller owns the handle and writable output.
    let guard = unsafe { &*handle }.inner.lock();
    let mut slot = match guard {
        Ok(slot) => slot,
        Err(_) => return C01_RECORDER_IO_ERROR,
    };
    let Some(session) = slot.as_mut() else {
        return C01_RECORDER_NOT_RUNNING;
    };
    match session.poll() {
        Ok(Poll::Running) => {
            // SAFETY: the caller supplies writable output.
            unsafe { *state = POLL_RUNNING };
            C01_RECORDER_OK
        }
        Ok(Poll::Shutdown) => {
            // SAFETY: the caller supplies writable output.
            unsafe { *state = POLL_SHUTDOWN };
            C01_RECORDER_OK
        }
        Err(_) => C01_RECORDER_PROTOCOL_ERROR,
    }
}

/// Blocks until the launcher's shutdown request arrives.
///
/// # Safety
/// `handle` must come from `c01_recorder_session_begin`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn c01_recorder_session_wait_for_shutdown(
    handle: *mut RecorderSessionHandle,
) -> i32 {
    if handle.is_null() {
        return C01_RECORDER_IO_ERROR;
    }
    let guard = unsafe { &*handle }.inner.lock();
    let mut slot = match guard {
        Ok(slot) => slot,
        Err(_) => return C01_RECORDER_IO_ERROR,
    };
    let Some(session) = slot.as_mut() else {
        return C01_RECORDER_NOT_RUNNING;
    };
    match session.wait_for_shutdown() {
        Ok(()) => C01_RECORDER_OK,
        Err(_) => C01_RECORDER_PROTOCOL_ERROR,
    }
}

/// Accounting row the native game fills from its own recorder statistics.
#[repr(C)]
pub struct C01Accounting {
    pub recorder_id: *const core::ffi::c_char,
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

/// Artifact fact the native game fills from its own persisted files.
#[repr(C)]
pub struct C01Artifact {
    pub path: *const core::ffi::c_char,
    pub size_bytes: u64,
    pub sha256: *const u8,
}

/// # Safety
/// All pointers must be valid and `handle` must come from
/// `c01_recorder_session_begin`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn c01_recorder_session_finish(
    handle: *mut RecorderSessionHandle,
    capture_start_filetime: u64,
    capture_end_filetime: u64,
    accounting: *const C01Accounting,
    accounting_len: u32,
    artifacts: *const C01Artifact,
    artifacts_len: u32,
) -> i32 {
    if handle.is_null() {
        return C01_RECORDER_IO_ERROR;
    }
    let guard = unsafe { &*handle }.inner.lock();
    let mut slot = match guard {
        Ok(slot) => slot,
        Err(_) => return C01_RECORDER_IO_ERROR,
    };
    let Some(session) = slot.take() else {
        return C01_RECORDER_NOT_RUNNING;
    };
    let to_string = |ptr: *const core::ffi::c_char| -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        // SAFETY: the caller supplies a null-terminated UTF-8 string.
        Some(
            unsafe { core::ffi::CStr::from_ptr(ptr) }
                .to_string_lossy()
                .into_owned(),
        )
    };
    let mut rows = Vec::new();
    for index in 0..accounting_len as usize {
        // SAFETY: the caller supplies readable arrays of the stated length.
        let raw = unsafe { &*accounting.add(index) };
        let Some(recorder_id) = to_string(raw.recorder_id) else {
            return C01_RECORDER_IO_ERROR;
        };
        rows.push(crate::capture_attestation::messages::Accounting {
            recorder_id,
            accepted: raw.accepted,
            enqueued: raw.enqueued,
            persisted: raw.persisted,
            explicitly_rejected: raw.explicitly_rejected,
            queue_dropped: raw.queue_dropped,
            worker_dropped: raw.worker_dropped,
            write_errors: raw.write_errors,
            partial_records: raw.partial_records,
            remaining_queued: raw.remaining_queued,
            remaining_in_progress: raw.remaining_in_progress,
        });
    }
    let mut artifact_rows = Vec::new();
    for index in 0..artifacts_len as usize {
        // SAFETY: the caller supplies readable arrays of the stated length and
        // a readable 32-byte hash per artifact.
        let raw = unsafe { &*artifacts.add(index) };
        let Some(path) = to_string(raw.path) else {
            return C01_RECORDER_IO_ERROR;
        };
        if raw.sha256.is_null() {
            return C01_RECORDER_IO_ERROR;
        }
        let sha256 = unsafe { *(raw.sha256 as *const [u8; 32]) };
        artifact_rows.push(crate::capture_attestation::messages::Artifact {
            path,
            size_bytes: raw.size_bytes,
            sha256,
        });
    }
    match session.finish(SessionFacts {
        capture_start_filetime,
        capture_end_filetime,
        accounting: rows,
        artifacts: artifact_rows,
    }) {
        Ok(()) => C01_RECORDER_OK,
        Err(_) => C01_RECORDER_PROTOCOL_ERROR,
    }
}

/// # Safety
/// `handle` must come from `c01_recorder_session_begin` and be freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn c01_recorder_session_free(handle: *mut RecorderSessionHandle) {
    if handle.is_null() {
        return;
    }
    // SAFETY: the caller owns exactly one handle from `begin`.
    drop(unsafe { Box::from_raw(handle) });
}

/// The link's send callback is a plain function pointer, so the FFI stays
/// usable from C and from C++.
#[allow(dead_code)]
fn _type_check_send_ptr(f: c01_send_cb) -> c_int {
    f as usize as c_int
}
