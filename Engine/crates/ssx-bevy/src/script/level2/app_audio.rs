// The Enhanced Menus game update: other apps' sound in Windows' audio sessions: which apps make sound (and how loud),
// one app's sound taken in (process loopback, Windows 10 2004 and later) to play through the game, and that app turned
// down to near silence meanwhile so it is heard once. Windows applies an app's session volume before handing its sound
// over (a muted app hands over silence), so the app is set to DUCK and what comes in is raised back by 1 / DUCK: the
// samples are floats, so nothing is lost. The volumes changed are written down (ScriptData/media-volumes.tsv) until put
// back, so a game that ends without putting them back puts them back the next time it starts.
#![cfg(windows)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, E_FAIL, HWND, LPARAM};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible};
use windows::core::{BOOL, Error, HRESULT, IUnknown, Interface, PWSTR, Ref, Result, implement};

/// An app's level while its sound comes through the game (-60 dB): too low to hear under the game's copy.
pub(super) const DUCK: f32 = 0.001;
const RATE: u32 = ssx_assets::content::audio::stream::MUSIC_RATE;

pub(super) fn com() {
    // (the thread's own apartment: the media sessions and the audio sessions are free-threaded)
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

/// One app's audio session on one of the outputs.
pub(super) struct Session {
    pub pid: u32,
    /// The program's file name without its extension, in lower case (spotify, chrome, qobuz...).
    pub stem: String,
    pub path: String,
    pub active: bool,
    pub peak: f32,
    volume: Option<ISimpleAudioVolume>,
}

impl Session {
    pub fn level(&self) -> Option<f32> {
        self.volume.as_ref().and_then(|v| unsafe { v.GetMasterVolume() }.ok())
    }

    pub fn set_level(&self, v: f32) {
        if let Some(vol) = &self.volume {
            unsafe {
                let _ = vol.SetMasterVolume(v, std::ptr::null());
            }
        }
    }
}

fn exe(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(String::from_utf16_lossy(&buf[..n as usize]))
    }
}

pub(super) fn stem_of(path: &str) -> String {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let name = name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(name);
    name.to_lowercase()
}

/// Every app's audio session on every output in use (the game's own left out).
pub(super) fn sessions() -> Vec<Session> {
    let mut all = Vec::new();
    let me = std::process::id();
    let found: Result<()> = (|| unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let devs = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for d in 0..devs.GetCount()? {
            let Ok(dev) = devs.Item(d) else { continue };
            let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
            let Ok(list) = mgr.GetSessionEnumerator() else { continue };
            for i in 0..list.GetCount().unwrap_or(0) {
                let Ok(c) = list.GetSession(i) else { continue };
                let Ok(c2) = c.cast::<IAudioSessionControl2>() else { continue };
                let pid = c2.GetProcessId().unwrap_or(0);
                if pid == 0 || pid == me {
                    continue;
                }
                let Some(path) = exe(pid) else { continue };
                all.push(Session {
                    pid,
                    stem: stem_of(&path),
                    path,
                    active: c.GetState().is_ok_and(|s| s == AudioSessionStateActive),
                    peak: c.cast::<IAudioMeterInformation>().and_then(|m| m.GetPeakValue()).unwrap_or(0.0),
                    volume: c.cast::<ISimpleAudioVolume>().ok(),
                });
            }
        }
        Ok(())
    })();
    if let Err(e) = found {
        bevy::log::debug!("scripts: other apps' music: the audio sessions can't be read ({e})");
    }
    all
}

/// The title of a visible window of a program (some players show the song there).
pub(super) fn window_title(path: &str) -> String {
    struct Look<'a> {
        path: &'a str,
        found: String,
    }
    unsafe extern "system" fn each(hwnd: HWND, l: LPARAM) -> BOOL {
        let look = unsafe { &mut *(l.0 as *mut Look) };
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return true.into();
        }
        let mut buf = [0u16; 512];
        let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
        if n <= 0 {
            return true.into();
        }
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if exe(pid).is_some_and(|p| p.eq_ignore_ascii_case(look.path)) {
            look.found = String::from_utf16_lossy(&buf[..n as usize]);
            return false.into();
        }
        true.into()
    }
    let mut look = Look { path, found: String::new() };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut look as *mut Look as isize));
    }
    look.found
}

// The changed volumes, written down until put back.
fn ledger() -> PathBuf {
    ssx_core::app_dir().join("ScriptData").join("media-volumes.tsv")
}

/// The apps turned down (DUCK) while their sound comes through the game, with their own level from before.
#[derive(Default)]
pub(super) struct Ducked {
    // (program path, its level before)
    apps: Vec<(String, f32)>,
}

impl Ducked {
    /// Puts back what a game before this one left turned down.
    pub fn recover(&mut self) {
        let Ok(text) = std::fs::read_to_string(ledger()) else { return };
        for line in text.lines() {
            if let Some((path, v)) = line.split_once('\t')
                && let Ok(v) = v.trim().parse::<f32>()
            {
                self.apps.push((path.to_string(), v));
            }
        }
        if !self.apps.is_empty() {
            bevy::log::info!("scripts: other apps' music: {} app(s) left turned down, put back", self.apps.len());
        }
        self.only(None, &sessions());
    }

    /// Turns down the app at `path` (all its sessions) and puts back every other one.
    pub fn only(&mut self, path: Option<&str>, all: &[Session]) {
        let before = self.apps.clone();
        let mut kept = Vec::new();
        for (p, v) in std::mem::take(&mut self.apps) {
            if Some(p.as_str()) == path {
                kept.push((p, v));
                continue;
            }
            for s in all.iter().filter(|s| s.path.eq_ignore_ascii_case(&p)) {
                if s.level().is_some_and(|l| l <= DUCK * 2.0) {
                    s.set_level(v);
                }
            }
        }
        self.apps = kept;
        if let Some(path) = path {
            for s in all.iter().filter(|s| s.path.eq_ignore_ascii_case(path)) {
                let Some(level) = s.level() else { continue };
                if level > DUCK * 2.0 {
                    if !self.apps.iter().any(|(p, _)| p == path) {
                        self.apps.push((path.to_string(), level));
                    }
                    s.set_level(DUCK);
                }
            }
        }
        if self.apps != before {
            self.write();
        }
    }

    fn write(&self) {
        let f = ledger();
        if self.apps.is_empty() {
            let _ = std::fs::remove_file(&f);
            return;
        }
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let text: String = self.apps.iter().map(|(p, v)| format!("{p}\t{v}\n")).collect();
        let _ = std::fs::write(&f, text);
    }

    pub fn path(&self) -> Option<&str> {
        self.apps.first().map(|(p, _)| p.as_str())
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated(std::sync::mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(&self, _op: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

// A PROPVARIANT holding a blob (VT_BLOB), as ActivateAudioInterfaceAsync takes its parameters.
#[repr(C)]
struct BlobVariant {
    vt: u16,
    r1: u16,
    r2: u16,
    r3: u16,
    size: u32,
    data: *const u8,
}

/// One app's sound (its process and the ones it started) coming in on a thread of its own, raised back from DUCK, in
/// blocks of stereo frames at the music's rate; stops when dropped.
pub(super) struct Capture {
    pub pid: u32,
    stop: Arc<AtomicBool>,
    /// Sound came in lately (set by the thread).
    pub heard: Arc<AtomicBool>,
}

impl Capture {
    pub fn start(pid: u32, tx: Sender<Vec<f32>>) -> Option<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let heard = Arc::new(AtomicBool::new(false));
        let (s, h) = (stop.clone(), heard.clone());
        let spawned = std::thread::Builder::new().name("ssx_app_sound".into()).spawn(move || {
            com();
            if let Err(e) = take_in(pid, &tx, &s, &h) {
                bevy::log::warn!("scripts: other apps' music: the app's sound can't be taken in ({e})");
            }
        });
        match spawned {
            Ok(_) => Some(Self { pid, stop, heard }),
            Err(e) => {
                bevy::log::warn!("scripts: other apps' music: no thread for the app's sound ({e})");
                None
            }
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn take_in(pid: u32, tx: &Sender<Vec<f32>>, stop: &AtomicBool, heard: &AtomicBool) -> Result<()> {
    unsafe {
        let params = AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                    TargetProcessId: pid,
                    ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                },
            },
        };
        let pv = BlobVariant {
            vt: 65,
            r1: 0,
            r2: 0,
            r3: 0,
            size: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
            data: (&raw const params).cast(),
        };
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let handler: IActivateAudioInterfaceCompletionHandler = Activated(done_tx).into();
        let op = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some((&raw const pv).cast::<PROPVARIANT>()),
            &handler,
        )?;
        done_rx.recv_timeout(Duration::from_secs(5)).map_err(|_| Error::from(E_FAIL))?;
        let mut hr = HRESULT(0);
        let mut unk: Option<IUnknown> = None;
        op.GetActivateResult(&mut hr, &mut unk)?;
        hr.ok()?;
        let client: IAudioClient = unk.ok_or_else(|| Error::from(E_FAIL))?.cast()?;
        let fmt = WAVEFORMATEX {
            wFormatTag: 3, // (WAVE_FORMAT_IEEE_FLOAT)
            nChannels: 2,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        let flags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM;
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 200_000, 0, &fmt, None)?;
        let ev = CreateEventW(None, false, false, None)?;
        client.SetEventHandle(ev)?;
        let cc: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        bevy::log::info!("scripts: other apps' music: the app's sound comes through the game (process {pid})");
        let raise = 1.0 / DUCK;
        let mut quiet_for = 0u32;
        while !stop.load(Ordering::Relaxed) {
            WaitForSingleObject(ev, 100);
            let mut got = false;
            while cc.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut f) = (std::ptr::null_mut(), 0u32, 0u32);
                cc.GetBuffer(&mut data, &mut frames, &mut f, None, None)?;
                let n = frames as usize * 2;
                let block = if f & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    vec![0.0; n]
                } else {
                    let s = std::slice::from_raw_parts(data as *const f32, n);
                    if s.iter().any(|v| v.abs() > 1.0e-7) {
                        got = true;
                    }
                    s.iter().map(|v| (v * raise).clamp(-4.0, 4.0)).collect()
                };
                cc.ReleaseBuffer(frames)?;
                if tx.send(block).is_err() {
                    stop.store(true, Ordering::Relaxed);
                    break;
                }
            }
            quiet_for = if got { 0 } else { quiet_for.saturating_add(1) };
            heard.store(quiet_for < 30, Ordering::Relaxed);
        }
        let _ = client.Stop();
        let _ = CloseHandle(ev);
        bevy::log::info!("scripts: other apps' music: the app's sound let go (process {pid})");
        Ok(())
    }
}

/// A media key pressed (for an app outside the system's media controls: the keys reach it).
pub(super) fn media_key(vk: u8) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, keybd_event};
    unsafe {
        keybd_event(vk, 0, KEYBD_EVENT_FLAGS(1), 0);
        keybd_event(vk, 0, KEYBD_EVENT_FLAGS(1) | KEYEVENTF_KEYUP, 0);
    }
}
