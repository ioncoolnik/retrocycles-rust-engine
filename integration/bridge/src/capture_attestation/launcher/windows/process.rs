//! Suspended child creation with a restricted inherited handle list.
//!
//! The child is always created `CREATE_SUSPENDED`, with
//! `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` naming exactly the two pipe ends. The
//! launcher assigns it to the job object while it is still suspended and only
//! then calls `ResumeThread`, so a failure to contain the process terminates it
//! before a single instruction of it runs outside the job.

use std::ffi::c_void;
use std::mem;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, FILETIME, GetLastError, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, GetProcessTimes,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION, ResumeThread, STARTUPINFOEXW,
    STARTUPINFOW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
};

use crate::capture_attestation::launcher::quote_windows_argument;
use crate::capture_attestation::{ProtoError, ReasonCode, fail};

/// Exit facts the launcher reads from the held process handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExitFacts {
    pub exit_code: i32,
    pub exit_filetime: u64,
}

/// A child process the launcher owns.
pub struct ChildProcess {
    process: HANDLE,
    thread: HANDLE,
    pid: u32,
}

/// What to launch.
pub struct SpawnRequest<'a> {
    /// Absolute path of the executable.
    pub image: &'a Path,
    /// Arguments after argv\[0\].
    pub args: &'a [String],
    /// Handles to inherit, and the only handles inherited.
    pub inherited: &'a [HANDLE],
}

impl ChildProcess {
    /// Creates the child suspended.
    pub fn spawn(request: SpawnRequest<'_>) -> Result<Self, ProtoError> {
        let image = wide(
            request
                .image
                .as_os_str()
                .encode_wide()
                .collect::<Vec<u16>>(),
        );
        let mut command_line: Vec<u16> = Vec::new();
        for (index, part) in std::iter::once(request.image.to_string_lossy().to_string())
            .chain(request.args.iter().cloned())
            .enumerate()
        {
            if index > 0 {
                command_line.push(b' ' as u16);
            }
            // Every argument is quoted by the child CRT's rules; an unquoted value
            // containing a space or a quote would otherwise split into extra
            // arguments (or inject flags) once the child parses its command line.
            command_line.extend(quote_windows_argument(&part).encode_utf16());
        }
        command_line.push(0);

        let mut attribute_size = 0usize;
        unsafe {
            InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &mut attribute_size);
        }
        if attribute_size == 0 {
            return fail(
                ReasonCode::Io,
                format!(
                    "InitializeProcThreadAttributeList did not report a size: {}",
                    last_error()
                ),
            );
        }
        let words = attribute_size.div_ceil(mem::size_of::<u64>());
        let mut attribute_storage = vec![0u64; words];
        let attribute_list = attribute_storage.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;
        if unsafe { InitializeProcThreadAttributeList(attribute_list, 1, 0, &mut attribute_size) }
            == 0
        {
            return fail(
                ReasonCode::Io,
                format!("InitializeProcThreadAttributeList failed: {}", last_error()),
            );
        }
        let handles = request.inherited;
        let updated = if handles.is_empty() {
            1
        } else {
            unsafe {
                UpdateProcThreadAttribute(
                    attribute_list,
                    0,
                    PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                    handles.as_ptr() as *const c_void,
                    handles.len() * mem::size_of::<HANDLE>(),
                    ptr::null_mut(),
                    ptr::null(),
                )
            }
        };
        if updated == 0 {
            let error = last_error();
            unsafe { DeleteProcThreadAttributeList(attribute_list) };
            return fail(
                ReasonCode::Io,
                format!("UpdateProcThreadAttribute failed: {error}"),
            );
        }

        let mut startup: STARTUPINFOEXW = unsafe { mem::zeroed() };
        startup.StartupInfo.cb = mem::size_of::<STARTUPINFOEXW>() as u32;
        startup.lpAttributeList = attribute_list;
        let mut info: PROCESS_INFORMATION = unsafe { mem::zeroed() };
        let created = unsafe {
            CreateProcessW(
                image.as_ptr(),
                command_line.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                1,
                CREATE_SUSPENDED | EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                ptr::null(),
                ptr::null(),
                &startup as *const STARTUPINFOEXW as *const STARTUPINFOW,
                &mut info,
            )
        };
        unsafe { DeleteProcThreadAttributeList(attribute_list) };
        if created == 0 {
            return fail(
                ReasonCode::Io,
                format!(
                    "CreateProcessW failed for {}: {}",
                    request.image.display(),
                    last_error()
                ),
            );
        }
        Ok(Self {
            process: info.hProcess,
            thread: info.hThread,
            pid: info.dwProcessId,
        })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// The process handle, for job assignment. Valid until this value is dropped.
    pub fn process_handle(&self) -> HANDLE {
        self.process
    }

    /// Lets the child run. Only called after job assignment succeeded.
    pub fn resume(&self) -> Result<(), ProtoError> {
        let previous = unsafe { ResumeThread(self.thread) };
        if previous == u32::MAX {
            return fail(
                ReasonCode::Io,
                format!("ResumeThread failed: {}", last_error()),
            );
        }
        Ok(())
    }

    /// Creation time of the process, from the handle rather than from the child.
    pub fn creation_filetime(&self) -> Result<u64, ProtoError> {
        let (creation, _) = self.times()?;
        Ok(creation)
    }

    /// Waits for exit, then reads the exit code and exit time from the handle.
    pub fn exit_facts(&self, timeout: Duration) -> Result<ExitFacts, ProtoError> {
        let milliseconds = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        let waited = unsafe { WaitForSingleObject(self.process, milliseconds) };
        if waited == WAIT_TIMEOUT {
            return fail(
                ReasonCode::Io,
                format!("the child did not exit within {} ms", timeout.as_millis()),
            );
        }
        if waited != WAIT_OBJECT_0 {
            return fail(
                ReasonCode::Io,
                format!("WaitForSingleObject returned 0x{waited:08x}"),
            );
        }
        let mut exit_code = 0u32;
        if unsafe { GetExitCodeProcess(self.process, &mut exit_code) } == 0 {
            return fail(
                ReasonCode::Io,
                format!("GetExitCodeProcess failed: {}", last_error()),
            );
        }
        let (_, exit_filetime) = self.times()?;
        Ok(ExitFacts {
            exit_code: exit_code as i32,
            exit_filetime,
        })
    }

    /// Terminates the child. Used when containment could not be established.
    pub fn terminate(&self, exit_code: u32) {
        unsafe {
            TerminateProcess(self.process, exit_code);
        }
    }

    fn times(&self) -> Result<(u64, u64), ProtoError> {
        let mut creation: FILETIME = unsafe { mem::zeroed() };
        let mut exit: FILETIME = unsafe { mem::zeroed() };
        let mut kernel: FILETIME = unsafe { mem::zeroed() };
        let mut user: FILETIME = unsafe { mem::zeroed() };
        if unsafe {
            GetProcessTimes(
                self.process,
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        } == 0
        {
            return fail(
                ReasonCode::Io,
                format!("GetProcessTimes failed: {}", last_error()),
            );
        }
        Ok((filetime(creation), filetime(exit)))
    }
}

impl Drop for ChildProcess {
    fn drop(&mut self) {
        unsafe {
            if !self.thread.is_null() {
                CloseHandle(self.thread);
            }
            if !self.process.is_null() {
                CloseHandle(self.process);
            }
        }
    }
}

fn filetime(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

fn wide(bytes: Vec<u16>) -> Vec<u16> {
    let mut out = bytes;
    if out.last() != Some(&0) {
        out.push(0);
    }
    out
}

fn last_error() -> u32 {
    unsafe { GetLastError() }
}
