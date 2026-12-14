//! Inherited anonymous-pipe transport.
//!
//! Two anonymous pipes connect the launcher and exactly one child: one carries
//! the session grant, `START` and the shutdown request, the other carries `READY`
//! and `CHILD_FINAL`. Only the two child ends are inheritable; every other handle
//! the launcher holds stays private, and the process is created with a
//! `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` naming only those two handles.
//!
//! Raw handles therefore travel to the child in argv as decimal values. The
//! session key never does: it travels inside the grant frame on the pipe.

use std::fs::File;
use std::io::{Read, Write};
use std::mem;
use std::os::windows::io::{FromRawHandle, RawHandle};
use std::ptr;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::Pipes::CreatePipe;

use crate::capture_attestation::frames::{LENGTH_PREFIX_BYTES, MAX_FRAME_BYTES};
use crate::capture_attestation::{ProtoError, ReasonCode, fail};

/// The two handles the child must be given.
#[derive(Clone, Copy, Debug)]
pub struct ChildEnds {
    /// Read end of the launcher-to-child pipe.
    pub ipc_in: HANDLE,
    /// Write end of the child-to-launcher pipe.
    pub ipc_out: HANDLE,
}

/// The launcher's ends of both pipes plus framed accessors.
pub struct Channel {
    child: ChildEnds,
    writer: File,
    frames: Receiver<Result<Vec<u8>, String>>,
}

impl Channel {
    /// Creates both pipes. The child ends stay inheritable; the launcher ends are
    /// made non-inheritable immediately.
    pub fn open() -> Result<Self, ProtoError> {
        let attributes = SECURITY_ATTRIBUTES {
            nLength: mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: ptr::null_mut(),
            bInheritHandle: 1,
        };
        let (mut downstream_read, mut downstream_write) = (ptr::null_mut(), ptr::null_mut());
        if unsafe { CreatePipe(&mut downstream_read, &mut downstream_write, &attributes, 0) } == 0 {
            return fail(
                ReasonCode::Io,
                format!("CreatePipe failed: {}", last_error()),
            );
        }
        let (mut upstream_read, mut upstream_write) = (ptr::null_mut(), ptr::null_mut());
        if unsafe { CreatePipe(&mut upstream_read, &mut upstream_write, &attributes, 0) } == 0 {
            unsafe {
                CloseHandle(downstream_read);
                CloseHandle(downstream_write);
            }
            return fail(
                ReasonCode::Io,
                format!("CreatePipe failed: {}", last_error()),
            );
        }
        if unsafe { SetHandleInformation(downstream_write, HANDLE_FLAG_INHERIT, 0) } == 0
            || unsafe { SetHandleInformation(upstream_read, HANDLE_FLAG_INHERIT, 0) } == 0
        {
            unsafe {
                CloseHandle(downstream_read);
                CloseHandle(downstream_write);
                CloseHandle(upstream_read);
                CloseHandle(upstream_write);
            }
            return fail(
                ReasonCode::Io,
                format!("SetHandleInformation failed: {}", last_error()),
            );
        }
        let writer = unsafe { File::from_raw_handle(downstream_write as RawHandle) };
        let reader = unsafe { File::from_raw_handle(upstream_read as RawHandle) };
        Ok(Self {
            child: ChildEnds {
                ipc_in: downstream_read,
                ipc_out: upstream_write,
            },
            writer,
            frames: spawn_reader(reader),
        })
    }

    /// The handles to name in the child's handle list and in its argv.
    pub fn child_ends(&self) -> ChildEnds {
        self.child
    }

    /// Closes the launcher's copies of the child ends once the process exists, so
    /// the child sees end-of-file when the launcher is done writing.
    pub fn close_child_ends(&mut self) {
        unsafe {
            CloseHandle(self.child.ipc_in);
            CloseHandle(self.child.ipc_out);
        }
        self.child.ipc_in = ptr::null_mut();
        self.child.ipc_out = ptr::null_mut();
    }

    /// Writes one length-prefixed frame.
    pub fn send(&mut self, payload: &[u8]) -> Result<(), ProtoError> {
        if payload.is_empty() || payload.len() > MAX_FRAME_BYTES {
            return fail(
                ReasonCode::Frame,
                format!(
                    "outgoing frame is {} bytes; expected 1..={MAX_FRAME_BYTES}",
                    payload.len()
                ),
            );
        }
        let mut frame = Vec::with_capacity(LENGTH_PREFIX_BYTES + payload.len());
        frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        frame.extend_from_slice(payload);
        self.writer.write_all(&frame).map_err(|error| {
            ProtoError::new(
                ReasonCode::Io,
                format!("writing to the child failed: {error}"),
            )
        })?;
        self.writer.flush().map_err(|error| {
            ProtoError::new(
                ReasonCode::Io,
                format!("flushing to the child failed: {error}"),
            )
        })
    }

    /// Waits for one framed message from the child.
    pub fn recv(&mut self, timeout: Duration) -> Result<Vec<u8>, ProtoError> {
        match self.frames.recv_timeout(timeout) {
            Ok(Ok(payload)) => Ok(payload),
            Ok(Err(detail)) => fail(ReasonCode::Io, format!("child pipe: {detail}")),
            Err(RecvTimeoutError::Timeout) => fail(
                ReasonCode::Io,
                format!("child pipe: no message within {} ms", timeout.as_millis()),
            ),
            Err(RecvTimeoutError::Disconnected) => fail(
                ReasonCode::Io,
                "child pipe: the reader stopped before a message arrived",
            ),
        }
    }
}

impl Drop for Channel {
    fn drop(&mut self) {
        if !self.child.ipc_in.is_null() {
            unsafe {
                CloseHandle(self.child.ipc_in);
            }
        }
        if !self.child.ipc_out.is_null() {
            unsafe {
                CloseHandle(self.child.ipc_out);
            }
        }
    }
}

/// Reads frames on a dedicated thread so the launcher can apply its own timeout
/// to a synchronous anonymous pipe.
fn spawn_reader(mut reader: File) -> Receiver<Result<Vec<u8>, String>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        loop {
            let mut prefix = [0u8; LENGTH_PREFIX_BYTES];
            if let Err(error) = reader.read_exact(&mut prefix) {
                let _ = sender.send(Err(format!("cannot read a frame header: {error}")));
                return;
            }
            let length = u32::from_le_bytes(prefix) as usize;
            if length == 0 || length > MAX_FRAME_BYTES {
                let _ = sender.send(Err(format!(
                    "frame length {length} is outside 1..={MAX_FRAME_BYTES}"
                )));
                return;
            }
            let mut payload = vec![0u8; length];
            if let Err(error) = reader.read_exact(&mut payload) {
                let _ = sender.send(Err(format!("cannot read a frame body: {error}")));
                return;
            }
            if sender.send(Ok(payload)).is_err() {
                return;
            }
        }
    });
    receiver
}

fn last_error() -> u32 {
    unsafe { GetLastError() }
}

// Child-side access, used by the deterministic test child. `ChildPipe` is
// re-exported from `windows`.

/// Child-side framed access to the two inherited pipes.
pub struct ChildPipe {
    reader: File,
    writer: File,
}

impl ChildPipe {
    /// Adopts both handles. The launcher passed their numeric values; ownership
    /// transfers to this process, which closes them on drop.
    pub fn adopt(ipc_in: HANDLE, ipc_out: HANDLE) -> Self {
        Self {
            reader: unsafe { File::from_raw_handle(ipc_in as RawHandle) },
            writer: unsafe { File::from_raw_handle(ipc_out as RawHandle) },
        }
    }

    /// Reads one frame, blocking until it arrives or the launcher closes the pipe.
    pub fn recv(&mut self) -> Result<Vec<u8>, ProtoError> {
        let mut prefix = [0u8; LENGTH_PREFIX_BYTES];
        self.reader
            .read_exact(&mut prefix)
            .map_err(|error| ProtoError::new(ReasonCode::Io, format!("child pipe: {error}")))?;
        let length = u32::from_le_bytes(prefix) as usize;
        if length == 0 || length > MAX_FRAME_BYTES {
            return fail(
                ReasonCode::Frame,
                format!("child pipe: frame length {length} is outside 1..={MAX_FRAME_BYTES}"),
            );
        }
        let mut payload = vec![0u8; length];
        self.reader
            .read_exact(&mut payload)
            .map_err(|error| ProtoError::new(ReasonCode::Io, format!("child pipe: {error}")))?;
        Ok(payload)
    }

    /// Writes one frame.
    pub fn send(&mut self, payload: &[u8]) -> Result<(), ProtoError> {
        if payload.is_empty() || payload.len() > MAX_FRAME_BYTES {
            return fail(
                ReasonCode::Frame,
                format!(
                    "child pipe: outgoing frame is {} bytes; expected 1..={MAX_FRAME_BYTES}",
                    payload.len()
                ),
            );
        }
        let mut frame = Vec::with_capacity(LENGTH_PREFIX_BYTES + payload.len());
        frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        frame.extend_from_slice(payload);
        self.writer
            .write_all(&frame)
            .map_err(|error| ProtoError::new(ReasonCode::Io, format!("child pipe: {error}")))?;
        self.writer
            .flush()
            .map_err(|error| ProtoError::new(ReasonCode::Io, format!("child pipe: {error}")))
    }
}
