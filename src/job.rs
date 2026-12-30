//! Everything this tool starts dies with it, also when the tool itself is killed.

/// Puts this process into a job object that kills its members when its only handle closes.
/// Children join the job of their parent, and Windows closes the handle however we end.
#[cfg(windows)]
pub fn kill_children_with_us() -> std::io::Result<()> {
    use std::ffi::c_void;

    /// `JOBOBJECT_BASIC_LIMIT_INFORMATION`
    #[repr(C)]
    #[derive(Default)]
    struct BasicLimits {
        process_user_time: i64,
        job_user_time: i64,
        limit_flags: u32,
        minimum_working_set: usize,
        maximum_working_set: usize,
        active_processes: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    /// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`
    #[repr(C)]
    #[derive(Default)]
    struct ExtendedLimits {
        basic: BasicLimits,
        io_counters: [u64; 6],
        process_memory: usize,
        job_memory: usize,
        peak_process_memory: usize,
        peak_job_memory: usize,
    }

    const EXTENDED_LIMIT_INFORMATION: i32 = 9;
    const KILL_ON_JOB_CLOSE: u32 = 0x2000;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            job: *mut c_void,
            class: i32,
            info: *const c_void,
            length: u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
    }

    let limits = ExtendedLimits {
        basic: BasicLimits {
            limit_flags: KILL_ON_JOB_CLOSE,
            ..BasicLimits::default()
        },
        ..ExtendedLimits::default()
    };
    // SAFETY: the struct matches the information class and its size is passed with it.
    // The handle is never closed on purpose: it has to live as long as the process.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null()
            || SetInformationJobObject(
                job,
                EXTENDED_LIMIT_INFORMATION,
                (&raw const limits).cast(),
                size_of::<ExtendedLimits>() as u32,
            ) == 0
            || AssignProcessToJobObject(job, GetCurrentProcess()) == 0
        {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Only Windows can load the DLL, so there is no harness to outlive us elsewhere.
#[cfg(not(windows))]
pub fn kill_children_with_us() -> std::io::Result<()> {
    Ok(())
}
