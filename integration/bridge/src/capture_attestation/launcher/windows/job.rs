//! Job-object containment.
//!
//! The child is created suspended, assigned to this job, and only then resumed.
//! The job limits are `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` and nothing else: when
//! the launcher exits, its last job handle closes and every process still in the
//! job is terminated. Breakaway is not enabled, so no child or grandchild can
//! leave the job and outlive the capture.

use std::ffi::c_void;
use std::mem;
use std::ptr;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};

use crate::capture_attestation::{ProtoError, ReasonCode, fail};

/// A kill-on-close job object.
pub struct Job {
    handle: HANDLE,
}

impl Job {
    /// Creates the job and sets kill-on-job-close.
    pub fn create() -> Result<Self, ProtoError> {
        let handle = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if handle.is_null() {
            return fail(
                ReasonCode::Io,
                format!("CreateJobObjectW failed: {}", last_error()),
            );
        }
        let job = Self { handle };
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = unsafe {
            SetInformationJobObject(
                job.handle,
                JobObjectExtendedLimitInformation,
                &info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION as *const c_void,
                mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            return fail(
                ReasonCode::Io,
                format!("SetInformationJobObject failed: {}", last_error()),
            );
        }
        Ok(job)
    }

    /// Assigns an already-created (suspended) process to the job.
    ///
    /// A failure here is fatal for the capture: the caller terminates the child
    /// while it is still suspended, so it never executes outside containment.
    pub fn assign(&self, process: HANDLE) -> Result<(), ProtoError> {
        let ok = unsafe { AssignProcessToJobObject(self.handle, process) };
        if ok == 0 {
            return fail(
                ReasonCode::Io,
                format!("AssignProcessToJobObject failed: {}", last_error()),
            );
        }
        Ok(())
    }

    /// Terminates every process in the job.
    pub fn terminate(&self, exit_code: u32) {
        unsafe {
            TerminateJobObject(self.handle, exit_code);
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.handle);
        }
    }
}

fn last_error() -> u32 {
    unsafe { GetLastError() }
}
