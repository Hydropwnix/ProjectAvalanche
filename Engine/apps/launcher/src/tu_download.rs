use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use eframe::egui;
use sha2::{Digest, Sha256};
use ssx_assets::content::title_update::{self, Staging, TuInstallReport};
use ssx_update::fetch::{Time, Transport, Trouble};
use ssx_update::pointer::Addresses;
use url::Url;

use crate::jobs::Background;
use crate::updater::net::Web;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pin {
    pub name: &'static str,
    pub size: u64,
    pub sha256: [u8; 32],
    pub content_id: [u8; 20],
}

pub const CONTENT_ID_AT: usize = 0x32C;

// PORT(choice): title update 3.02 comes from XboxUnity (the user's decision, 2026-12-26), whose list
// `TitleUpdateInfo.php?titleid=4541096D` names it for media id 55ABAB6C as TitleUpdateID 22466, version 3, base version
// 00000002, 9100 KiB, its "hash" the content id 17773861C4813B19E6D66CACC25BBF9C795E5D98; Microsoft's server
// (download.xbox.com, content/4541096D/tu00000002_00000000 and the 1.02 file's naming) answers 404. The file is pinned
// to the copy checked on the disc's research: `tu00000002_00000000`, 9 318 400 bytes, SHA-256 2620d842…3c3686,
// `default.xexp` 6 705 152 B and `patch0.big` 2 501 760 B, XEX 3.02 (2012-07-09). The console's system downloaded the
// update from Xbox Live.
pub const SOURCE: &str = "https://xboxunity.net/Resources/Lib/TitleUpdate.php?tuid=22466";
pub const TU_3_02: Pin = Pin {
    name: "tu00000002_00000000",
    size: 9_318_400,
    sha256: hex("2620d842a9dd6716d08aa35ee87b6eaaf8698ea310eb89ef1f047a03d34c3686"),
    content_id: hex("17773861C4813B19E6D66CACC25BBF9C795E5D98"),
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Times {
    pub idle: Duration,
    pub pace_window: Duration,
    pub pace_bytes: u64,
}

// PORT(choice): 30 s for the answer and for each read, and at least 64 KiB in every 30 s (the 9.3 MB file within 72
// minutes at that floor), the updater's floor for an object (`ssx_update::fetch`: 64 KiB in 60 s) on a file a fifth of
// a build's; the console's system had its own.
impl Default for Times {
    fn default() -> Self {
        Self { idle: Duration::from_secs(30), pace_window: Duration::from_secs(30), pace_bytes: 64 * 1024 }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Unreachable(String),
    Date(String),
    Status(u16),
    TooLong(u64),
    TooShort(u64),
    Broken(String),
    Stalled(String),
    Hash,
    ContentId,
    Stopped,
    Disk(String),
    Install(String),
}

#[derive(Debug, Default)]
pub struct Watch {
    received: AtomicU64,
    stopped: AtomicBool,
    installing: AtomicBool,
}

impl Watch {
    pub fn received(&self) -> u64 {
        self.received.load(Ordering::Relaxed)
    }

    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    pub fn installing(&self) -> bool {
        self.installing.load(Ordering::SeqCst)
    }
}

pub fn fetch(net: &dyn Transport, url: &Url, pin: &Pin, to: &Path, watch: &Watch, times: Times) -> Result<(), Failure> {
    let reply = match net.get(url, 0, Time::Flowing(times.idle)) {
        Ok(reply) => reply,
        Err(_) if watch.stopped() => return Err(Failure::Stopped),
        Err(Trouble::Date(why)) => return Err(Failure::Date(why)),
        Err(Trouble::Other(why)) => return Err(Failure::Unreachable(why)),
    };
    if reply.status != 200 {
        return Err(Failure::Status(reply.status));
    }
    match reply.length {
        Some(length) if length > pin.size => return Err(Failure::TooLong(length)),
        Some(length) if length < pin.size => return Err(Failure::TooShort(length)),
        _ => {}
    }
    let mut file = File::create_new(to).map_err(|e| Failure::Disk(format!("{}: {e}", to.display())))?;
    let (mut body, mut sha, mut head) = (reply.body, Sha256::new(), Vec::with_capacity(CONTENT_ID_AT + 20));
    let (mut buffer, mut got) = (vec![0; 64 * 1024], 0u64);
    let (mut since, mut here) = (Instant::now(), 0u64);
    loop {
        if watch.stopped() {
            return Err(Failure::Stopped);
        }
        let read = match body.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) if watch.stopped() => return Err(Failure::Stopped),
            Err(e) if timed_out(&e) => return Err(Failure::Stalled(e.to_string())),
            Err(e) => return Err(Failure::Broken(e.to_string())),
        };
        let bytes = &buffer[..read];
        if got + read as u64 > pin.size {
            return Err(Failure::TooLong(got + read as u64));
        }
        file.write_all(bytes).map_err(|e| Failure::Disk(format!("{}: {e}", to.display())))?;
        sha.update(bytes);
        let wanted = (CONTENT_ID_AT + 20).saturating_sub(head.len()).min(read);
        head.extend_from_slice(&bytes[..wanted]);
        got += read as u64;
        here += read as u64;
        watch.received.store(got, Ordering::Relaxed);
        if since.elapsed() >= times.pace_window {
            if here < times.pace_bytes {
                return Err(Failure::Stalled(format!("{here} bytes in {} s", times.pace_window.as_secs())));
            }
            (since, here) = (Instant::now(), 0);
        }
    }
    if watch.stopped() {
        return Err(Failure::Stopped);
    }
    if got < pin.size {
        return Err(Failure::TooShort(got));
    }
    file.sync_all().map_err(|e| Failure::Disk(format!("{}: {e}", to.display())))?;
    if sha.finalize().as_slice() != pin.sha256 {
        return Err(Failure::Hash);
    }
    if head.get(CONTENT_ID_AT..CONTENT_ID_AT + 20) != Some(&pin.content_id[..]) {
        return Err(Failure::ContentId);
    }
    Ok(())
}

fn timed_out(e: &std::io::Error) -> bool {
    let ureq_timeout = e.get_ref().and_then(|inner| inner.downcast_ref::<ureq::Error>());
    matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)
        || matches!(ureq_timeout, Some(ureq::Error::Timeout(_)))
}

pub fn fetch_and_install(
    net: &dyn Transport,
    url: &Url,
    pin: &Pin,
    places: &Places,
    watch: &Watch,
    times: Times,
) -> Result<TuInstallReport, Failure> {
    ssx_files::create_dir_all(&places.tu_root)
        .map_err(|e| Failure::Disk(format!("{}: {e}", places.tu_root.display())))?;
    let staging = Staging::new(&places.tu_root).map_err(Failure::Disk)?;
    let file = staging.path().join(pin.name);
    fetch(net, url, pin, &file, watch, times)?;
    watch.installing.store(true, Ordering::SeqCst);
    let header = places.big_root.as_deref().and_then(title_update::retail_header);
    let report = title_update::install(&file, &places.dlc_root, header.as_deref(), true)
        .map_err(|e| Failure::Install(e.to_string()))?;
    drop(staging);
    Ok(report)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    pub dlc_root: PathBuf,
    pub tu_root: PathBuf,
    pub big_root: Option<PathBuf>,
}

pub struct Download {
    watch: Arc<Watch>,
    net: Web,
    end: Background<Result<TuInstallReport, Failure>>,
}

impl Download {
    pub fn start(ctx: &egui::Context, places: Places) -> Result<Self, Failure> {
        let url = Url::parse(SOURCE).map_err(|e| Failure::Unreachable(e.to_string()))?;
        let net = Web::new(Addresses::Https).map_err(Failure::Unreachable)?;
        let watch = Arc::new(Watch::default());
        let (on, seen) = (net.clone(), watch.clone());
        let end =
            Background::spawn(ctx, move || fetch_and_install(&on, &url, &TU_3_02, &places, &seen, Times::default()));
        Ok(Self { watch, net, end })
    }

    pub fn cancel(&self) {
        self.watch.stopped.store(true, Ordering::SeqCst);
        self.net.stop();
    }

    pub fn watch(&self) -> &Watch {
        &self.watch
    }

    pub fn take(&self) -> Option<Result<TuInstallReport, Failure>> {
        self.end.take()
    }
}

const fn hex<const N: usize>(text: &str) -> [u8; N] {
    const fn nibble(b: u8) -> u8 {
        match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => panic!("not a hex digit"),
        }
    }
    let b = text.as_bytes();
    assert!(b.len() == 2 * N, "not 2 N hex digits");
    let mut out = [0u8; N];
    let mut i = 0;
    while i < N {
        out[i] = (nibble(b[2 * i]) << 4) | nibble(b[2 * i + 1]);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests;
