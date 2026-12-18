use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use windows_sys::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO,
    DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
    QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
use windows_sys::Win32::Graphics::Gdi::{
    DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsExW, GetMonitorInfoW, HMONITOR, MONITORINFO, MONITORINFOEXW,
};

use super::rational::{rational_mhz, same_device};

const NONE: u64 = u64::MAX;
const PENDING: u64 = u64::MAX - 1;
const MAX_PATHS: u32 = 64;
const MAX_MODES: u32 = 128;
const AGAIN: Duration = Duration::from_millis(500);

pub(super) struct Reader {
    ask: Option<Sender<isize>>,
    rate: Arc<AtomicU64>,
}

impl Reader {
    pub(super) fn start() -> Reader {
        let rate = Arc::new(AtomicU64::new(PENDING));
        let (tx, rx) = channel();
        let out = Arc::clone(&rate);
        let spawned = std::thread::Builder::new().name("display: refresh rate".into()).spawn(move || run(&rx, &out));
        if let Err(e) = &spawned {
            bevy::log::warn!("display: no thread for the refresh rate ({e}): it is read on the main thread");
        }
        Reader { ask: spawned.is_ok().then_some(tx), rate }
    }

    pub(super) fn ask(&mut self, monitor: isize) {
        let sent = self.ask.as_ref().is_some_and(|tx| tx.send(monitor).is_ok());
        if !sent {
            self.ask = None;
            store(&self.rate, read(monitor));
        }
    }

    pub(super) fn latest(&self) -> super::Reading {
        match self.rate.load(Ordering::Relaxed) {
            PENDING => None,
            v => Some(u32::try_from(v).ok()),
        }
    }
}

fn store(rate: &AtomicU64, mhz: Option<u32>) {
    rate.store(mhz.map_or(NONE, u64::from), Ordering::Relaxed);
}

fn run(rx: &Receiver<isize>, rate: &AtomicU64) {
    let mut monitor = None;
    loop {
        match rx.recv_timeout(AGAIN) {
            Ok(m) => monitor = Some(rx.try_iter().last().unwrap_or(m)),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if let Some(m) = monitor {
            store(rate, read(m));
        }
    }
}

pub(super) fn read(monitor: isize) -> Option<u32> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let ok = unsafe { GetMonitorInfoW(monitor as HMONITOR, (&raw mut info).cast::<MONITORINFO>()) };
    if ok == 0 {
        return None;
    }
    configured(&info.szDevice).or_else(|| current_mode(&info.szDevice))
}

fn configured(device: &[u16; 32]) -> Option<u32> {
    let mut paths = Vec::new();
    for _ in 0..3 {
        let (mut np, mut nm) = (0u32, 0u32);
        if unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) } != ERROR_SUCCESS
            || np > MAX_PATHS
            || nm > MAX_MODES
        {
            return None;
        }
        paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        let r = unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut np,
                paths.as_mut_ptr(),
                &mut nm,
                modes.as_mut_ptr(),
                std::ptr::null_mut(),
            )
        };
        match r {
            ERROR_SUCCESS => {
                paths.truncate(np.min(paths.len() as u32) as usize);
                break;
            }
            ERROR_INSUFFICIENT_BUFFER => paths.clear(),
            _ => return None,
        }
    }
    paths.iter().find_map(|path| {
        let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: path.sourceInfo.adapterId,
                id: path.sourceInfo.id,
            },
            ..Default::default()
        };
        let r = unsafe { DisplayConfigGetDeviceInfo(&mut name.header) };
        let rate = path.targetInfo.refreshRate;
        (r == ERROR_SUCCESS as i32 && same_device(&name.viewGdiDeviceName, device))
            .then(|| rational_mhz(rate.Numerator, rate.Denominator))
            .flatten()
    })
}

fn current_mode(device: &[u16; 32]) -> Option<u32> {
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    let ok = unsafe { EnumDisplaySettingsExW(device.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode, 0) };
    (ok != 0 && mode.dmDisplayFrequency > 1).then(|| mode.dmDisplayFrequency.saturating_mul(1000))
}
