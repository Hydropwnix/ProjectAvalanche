use std::ffi::{CStr, c_char};
use std::io;

use crate::isolate_os::Seal;

// PORT(choice): the console reads disc movies. For mods, require a deny-by-default macOS sandbox before
// decoding any AV1. Keep the pipes, a pre-opened VideoToolbox session and its VM support query.
unsafe extern "C" {
    fn sandbox_init(profile: *const c_char, flags: u64, error: *mut *mut c_char) -> i32;
    fn sandbox_free_error(error: *mut c_char);
}

fn limit(resource: i32, value: u64, name: &str) -> Result<(), String> {
    let limit = libc::rlimit { rlim_cur: value, rlim_max: value };
    // SAFETY: limit is a live, initialized rlimit.
    if unsafe { libc::setrlimit(resource, &limit) } != 0 {
        return Err(format!("{name}: {}", io::Error::last_os_error()));
    }
    Ok(())
}

pub fn prepare(mode: Seal) -> Result<(), String> {
    if mode != Seal::Enforce {
        return measure_from_here();
    }
    for fd in 3..unsafe { libc::getdtablesize() } {
        // SAFETY: the single-threaded child owns any inherited descriptors.
        if unsafe { libc::close(fd) } != 0 && io::Error::last_os_error().raw_os_error() != Some(libc::EBADF) {
            return Err(format!("close {fd}: {}", io::Error::last_os_error()));
        }
    }
    limit(libc::RLIMIT_CORE, 0, "RLIMIT_CORE")
}

pub fn seal(_: Seal) -> Result<(), String> {
    let profile = cr#"(version 1)
        (deny default (with no-log))
        (allow sysctl-read (sysctl-name "kern.hv_vmm_present"))"#;
    let mut error = std::ptr::null_mut();
    // SAFETY: a static NUL-terminated policy and a writable error pointer.
    let status = unsafe { sandbox_init(profile.as_ptr(), 0, &mut error) };
    if status != 0 {
        let detail = if error.is_null() {
            io::Error::last_os_error().to_string()
        } else {
            // SAFETY: the API returns an owned NUL-terminated diagnostic.
            let text = unsafe { CStr::from_ptr(error) }.to_string_lossy().into_owned();
            unsafe { sandbox_free_error(error) };
            text
        };
        return Err(format!("macOS could not restrict the movie decoder: {detail}"));
    }
    limit(libc::RLIMIT_NOFILE, 3, "RLIMIT_NOFILE")?;
    limit(libc::RLIMIT_FSIZE, 0, "RLIMIT_FSIZE")?;
    limit(libc::RLIMIT_NPROC, 0, "RLIMIT_NPROC")
}

pub fn measure_from_here() -> Result<(), String> {
    Err("the sandbox's list is measured on Linux".into())
}

// PORT(choice): Darwin rejected RLIMIT_DATA and RLIMIT_AS. Sample the mod decoder's physical footprint
// from the parent even if decoding stalls. Allocations can exceed the budget between samples.
impl super::Process {
    pub(crate) fn monitor(child: &std::sync::Arc<std::sync::Mutex<Self>>) -> Result<(), String> {
        let weak = std::sync::Arc::downgrade(child);
        std::thread::Builder::new()
            .name("ssx_movie_memory".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    let Some(child) = weak.upgrade() else { return };
                    let mut process = child.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if !matches!(process.try_wait(), Ok(None)) {
                        return;
                    }
                    let mut info = std::mem::MaybeUninit::<libc::rusage_info_v0>::uninit();
                    // SAFETY: the flavor selects exactly this layout. The child cannot
                    // be reaped by another thread while we hold its process lock.
                    let status = unsafe {
                        libc::proc_pid_rusage(process.id() as i32, libc::RUSAGE_INFO_V0, info.as_mut_ptr().cast())
                    };
                    // SAFETY: only a successful query initializes the record.
                    if status != 0 || unsafe { info.assume_init() }.ri_phys_footprint > crate::isolate_os::MEMORY_LIMIT
                    {
                        let _ = process.kill();
                        return;
                    }
                }
            })
            .map(|_| ())
            .map_err(|e| format!("cannot monitor the movie decoder's memory: {e}"))
    }
}
