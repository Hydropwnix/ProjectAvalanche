use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;
use sha2::{Digest, Sha256};
use ureq::ResponseExt;

use super::{Progress, Release, github};

const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_REDIRECTS: u32 = 5;
const CHUNK: usize = 64 * 1024;

pub(crate) struct Answer {
    pub status: u16,
    pub final_url: String,
    pub length: Option<u64>,
    pub body: Box<dyn Read>,
}

pub(crate) trait Source: Sync {
    fn get(&self, url: &str) -> Result<Answer, String>;

    fn check_final(&self, final_url: &str) -> Result<(), String> {
        github::check_final_url_str(final_url)
    }
}

pub(crate) enum AnySource {
    Github,
    #[cfg(ssx_mods_test_registry)]
    Test {
        base: String,
    },
}

impl Source for AnySource {
    fn get(&self, url: &str) -> Result<Answer, String> {
        match self {
            AnySource::Github => Github.get(url),
            #[cfg(ssx_mods_test_registry)]
            AnySource::Test { base } => {
                let local = test_registry_url(base, url)?;
                let bytes = github::fetch_capped(&local, github::MAX_ARCHIVE)?;
                Ok(Answer {
                    status: 200,
                    final_url: local,
                    length: Some(bytes.len() as u64),
                    body: Box::new(std::io::Cursor::new(bytes)),
                })
            }
        }
    }

    fn check_final(&self, final_url: &str) -> Result<(), String> {
        match self {
            AnySource::Github => github::check_final_url_str(final_url),
            #[cfg(ssx_mods_test_registry)]
            AnySource::Test { base } => {
                if !final_url.starts_with(base.as_str()) {
                    return Err(format!("the download came from {final_url}, not the test registry {base}"));
                }
                Ok(())
            }
        }
    }
}

#[cfg(ssx_mods_test_registry)]
pub(crate) fn test_registry_url(base: &str, url: &str) -> Result<String, String> {
    let rest = url.strip_prefix("https://github.com/").ok_or_else(|| format!("{url}: not a GitHub release asset"))?;
    Ok(format!("{base}dl/{rest}"))
}

pub(crate) fn source() -> Result<AnySource, String> {
    #[cfg(ssx_mods_test_registry)]
    if let Some(base) = crate::mods_index::test_registry_base(&|name| std::env::var(name).ok()) {
        return base.map(|base| AnySource::Test { base });
    }
    Ok(AnySource::Github)
}

pub(crate) struct Github;

impl Source for Github {
    fn get(&self, url: &str) -> Result<Answer, String> {
        let agent = github::agent(DOWNLOAD_TIMEOUT, CONNECT_TIMEOUT, MAX_REDIRECTS)?;
        let response = agent
            .get(url)
            .header("Accept", "application/octet-stream")
            .call()
            .map_err(|e| format!("the download could not start: {e}"))?;
        let status = response.status().as_u16();
        let final_url = response.get_uri().to_string();
        let length =
            response.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
        let (_, body) = response.into_parts();
        Ok(Answer { status, final_url, length, body: Box::new(body.into_reader()) })
    }
}

pub fn fetch(
    release: &Release,
    dir: &Path,
    progress: &Arc<Mutex<Progress>>,
    ctx: &egui::Context,
) -> Result<PathBuf, String> {
    let wanted = Wanted {
        url: &release.asset.url,
        size: release.asset.size,
        sha256: release.asset.sha256,
        cap: github::MAX_ARCHIVE,
        dir,
        file: "download.tar.gz",
    };
    fetch_checked(&Github, wanted, progress, ctx)
}

pub(crate) struct Wanted<'a> {
    pub url: &'a str,
    pub size: u64,
    pub sha256: [u8; 32],
    pub cap: u64,
    pub dir: &'a Path,
    pub file: &'a str,
}

// PORT(choice): one download path for the launcher's own updates and for a mod's asset, bounded by the pinned size and
// by a cap, its final address and its SHA-256 checked before the file is used; the console had neither an updater nor
// mod downloads.
pub(crate) fn fetch_checked(
    source: &dyn Source,
    wanted: Wanted<'_>,
    progress: &Arc<Mutex<Progress>>,
    ctx: &egui::Context,
) -> Result<PathBuf, String> {
    let Wanted { url, size, sha256, cap, dir, file } = wanted;
    if size > cap {
        return Err(format!("the file is {size} bytes, more than the {cap} this launcher takes"));
    }
    let mut answer = source.get(url)?;
    if answer.status != 200 {
        return Err(format!("the download answered HTTP {}", answer.status));
    }
    source.check_final(&answer.final_url)?;
    if let Some(len) = answer.length
        && len != size
    {
        return Err(format!("the download is {len} bytes, the index or the release says {size}"));
    }
    let path = dir.join(file);
    let mut written = Present::new(&path)?;
    let mut buf = vec![0u8; CHUNK];
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let mut last = Instant::now();
    loop {
        let n = answer.body.read(&mut buf).map_err(|e| format!("the download stopped: {e}"))?;
        if n == 0 {
            break;
        }
        total = total.checked_add(n as u64).ok_or("the download is larger than any file")?;
        if total > size || total > cap {
            return Err(format!("the download is larger than the {size} bytes promised"));
        }
        hasher.update(&buf[..n]);
        written.write_all(&buf[..n])?;
        if last.elapsed().as_millis() >= 100 {
            let (done, all) = (total as f64 / 1e6, size as f64 / 1e6);
            set(progress, total as f32 / size.max(1) as f32, format!("{done:.1} of {all:.1} MB"));
            ctx.request_repaint();
            last = Instant::now();
        }
    }
    written.finish()?;
    if total != size {
        return Err(format!("the download is {total} bytes, the index or the release says {size}"));
    }
    let got: [u8; 32] = hasher.finalize().into();
    if got != sha256 {
        return Err("the download's SHA-256 does not match the index's or the release's; nothing was installed".into());
    }
    set(progress, 1.0, "Downloaded and verified.".into());
    ctx.request_repaint();
    written.keep();
    Ok(path)
}

struct Present {
    path: PathBuf,
    file: Option<std::fs::File>,
}

impl Present {
    fn new(path: &Path) -> Result<Self, String> {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(Present { path: path.to_path_buf(), file: Some(file) })
    }

    fn write_all(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.file
            .as_mut()
            .ok_or("the download is closed")?
            .write_all(bytes)
            .map_err(|e| format!("cannot write the download: {e}"))
    }

    fn finish(&mut self) -> Result<(), String> {
        let file = self.file.take().ok_or("the download is closed")?;
        file.sync_all().map_err(|e| format!("cannot finish the download: {e}"))
    }

    fn keep(mut self) {
        self.path = PathBuf::new();
    }
}

impl Drop for Present {
    fn drop(&mut self) {
        if !self.path.as_os_str().is_empty() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn set(progress: &Arc<Mutex<Progress>>, fraction: f32, detail: String) {
    if let Ok(mut p) = progress.lock() {
        p.fraction = fraction.clamp(0.0, 1.0);
        p.detail = detail;
    }
}
