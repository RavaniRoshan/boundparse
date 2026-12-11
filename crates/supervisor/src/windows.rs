use std::io;
use std::mem::{size_of, zeroed};
use std::os::windows::io::RawHandle;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_JOB_MEMORY,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};

/// RAII wrapper around a Win32 Job Object for process-tree containment and teardown.
pub(crate) struct WindowsJob {
    handle: HANDLE,
}

// SAFETY: A Win32 Job Object handle can be closed or terminated from the watchdog thread.
unsafe impl Send for WindowsJob {}
// SAFETY: Win32 TerminateJobObject is thread-safe for a valid Job handle while `self` outlives calls.
unsafe impl Sync for WindowsJob {}

impl WindowsJob {
    pub(crate) fn create_and_assign(
        process_handle: RawHandle,
        memory_limit_bytes: u64,
    ) -> io::Result<Self> {
        // SAFETY: Passing null security attributes and null name creates an anonymous Job Object.
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = Self { handle };

        // SAFETY: Zero-initializing POD Win32 struct before setting explicit limit flags.
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
        info.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_JOB_MEMORY;
        info.JobMemoryLimit = usize::try_from(memory_limit_bytes).unwrap_or(usize::MAX);

        // SAFETY: `info` is validly initialized for `JobObjectExtendedLimitInformation`.
        let set_ok = unsafe {
            SetInformationJobObject(
                job.handle,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
                    .unwrap_or(u32::MAX),
            )
        };
        if set_ok == 0 {
            return Err(io::Error::last_os_error());
        }

        // SAFETY: `process_handle` comes from an active `std::process::Child` owned by caller.
        let assign_ok = unsafe { AssignProcessToJobObject(job.handle, process_handle as HANDLE) };
        if assign_ok == 0 {
            return Err(io::Error::last_os_error());
        }

        Ok(job)
    }

    pub(crate) fn terminate(&self, exit_code: u32) {
        // SAFETY: `self.handle` is a valid Job Object handle owned by this wrapper.
        unsafe {
            let _ = TerminateJobObject(self.handle, exit_code);
        }
    }
}

impl Drop for WindowsJob {
    fn drop(&mut self) {
        // SAFETY: Closing owned Job Object handle on drop also triggers KILL_ON_JOB_CLOSE.
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}
