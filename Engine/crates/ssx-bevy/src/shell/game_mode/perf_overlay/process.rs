use std::time::Instant;

use ssx_ui::game::perf_overlay::CpuUse;

#[derive(Default)]
pub(super) struct CpuClock {
    last: Option<(Instant, u64)>,
    threads: Option<u32>,
}

impl CpuClock {
    pub(super) fn read(&mut self) -> Option<CpuUse> {
        let now = (Instant::now(), cpu_time_us()?);
        let threads = *self.threads.get_or_insert_with(|| {
            std::thread::available_parallelism().map_or(1, |n| u32::try_from(n.get()).unwrap_or(u32::MAX))
        });
        let last = self.last.replace(now)?;
        let wall = now.0.saturating_duration_since(last.0).as_secs_f64();
        (wall > 0.0)
            .then(|| CpuUse { threads_busy: (now.1.saturating_sub(last.1) as f64 * 1e-6 / wall) as f32, threads })
    }

    pub(super) fn reset(&mut self) {
        self.last = None;
    }
}

#[cfg(target_os = "linux")]
fn cpu_time_us() -> Option<u64> {
    let usage = unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        (libc::getrusage(libc::RUSAGE_SELF, &mut usage) == 0).then_some(usage)
    }?;
    let us = |t: libc::timeval| {
        u64::try_from(t.tv_sec).unwrap_or(0).saturating_mul(1_000_000) + u64::try_from(t.tv_usec).unwrap_or(0)
    };
    Some(us(usage.ru_utime).saturating_add(us(usage.ru_stime)))
}

#[cfg(target_os = "linux")]
pub(super) fn resident_bytes() -> Option<u64> {
    use std::io::Read;
    let mut buf = [0u8; 128];
    let n = std::fs::File::open("/proc/self/statm").and_then(|mut f| f.read(&mut buf)).ok()?;
    let pages = statm_resident(buf.get(..n)?)?;
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    pages.checked_mul(u64::try_from(page).ok().filter(|&p| p > 0)?)
}

#[cfg(any(target_os = "linux", test))]
pub(super) fn statm_resident(text: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(text).ok()?;
    text.split_ascii_whitespace().nth(1)?.parse().ok()
}

#[cfg(windows)]
fn cpu_time_us() -> Option<u64> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut created, mut exited, mut kernel, mut user) =
        (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    let ok = unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user) };
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    (ok != 0).then(|| ticks(kernel).saturating_add(ticks(user)) / 10)
}

#[cfg(windows)]
pub(super) fn resident_bytes() -> Option<u64> {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let mut counters = PROCESS_MEMORY_COUNTERS { cb: size, ..Default::default() };
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) };
    (ok != 0).then_some(counters.WorkingSetSize as u64)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn cpu_time_us() -> Option<u64> {
    None
}

#[cfg(not(any(target_os = "linux", windows)))]
pub(super) fn resident_bytes() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statm_and_the_cpu_clock() {
        assert_eq!(statm_resident(b"123456 7890 321 4 0 5678 0\n"), Some(7890));
        for bad in [&b""[..], b"12", b"12 x 3", b"\xff\xfe 1 2"] {
            assert_eq!(statm_resident(bad), None, "{bad:?}");
        }
        let mut clock = CpuClock::default();
        assert_eq!(clock.read(), None);
        let spin = Instant::now();
        while spin.elapsed().as_millis() < 30 {
            std::hint::black_box(0);
        }
        #[cfg(any(target_os = "linux", windows))]
        {
            let c = clock.read().expect("a reading");
            assert!(c.threads >= 1 && c.threads_busy >= 0.0, "{c:?}");
            assert!(resident_bytes().is_some_and(|b| b > 1 << 20));
        }
    }
}
