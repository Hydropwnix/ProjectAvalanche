mod restore;
#[cfg(test)]
mod tests;

use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value as Json, json};

use super::copy_in::{Cut, Kind, SETTINGS, copy_entries, shown, walk};
use crate::content::mods::ENABLED_FILE;
use crate::profiles::{IN_USE_FILE, OLD_SAVES_DIR, PROFILES_DIR, ProfileError, Store};

pub use restore::{Restored, recover, restore};

pub const BACKUPS_DIR: &str = "Backups";
pub const WRITTEN_BY: &str = "last-build.json";
pub const RECORD: &str = "backup.json";
pub const FORMAT: u64 = 1;
// PORT(choice): the files a build may change by itself when it starts (a profile's or the settings' new form) and that
// cannot be made again: about 1 MB a profile. Mods, the game data, the keys, the favourites and the scripts' own store
// are written only on the player's word and stay out. The console had one storage device and one build.
pub const ITEMS: [&str; 4] = [PROFILES_DIR, OLD_SAVES_DIR, SETTINGS, ENABLED_FILE];
// PORT(choice): five: a player who changes between two builds for a week still has the state from before; the sizes
// are a few MB each. The console made none.
pub const KEPT: usize = 5;
pub const UNSIGNED: &str = "0.4.x";

const MAKING: &str = ".making";
const GOING: &str = ".going-";
const MAX_RECORD: u64 = 64 * 1024;
const MAX_SAME: u32 = 999;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Build {
    pub version: String,
    pub number: Option<u16>,
}

impl Build {
    pub fn this() -> Self {
        Build { version: ssx_core::build::VERSION.to_owned(), number: ssx_core::build::this().number() }
    }

    pub fn shown(&self) -> String {
        ssx_core::build::shown_as(&ssx_core::text::shown_max(&self.version, 32).to_string(), self.number)
    }

    fn token(&self) -> String {
        let version: String = self
            .version
            .chars()
            .take(32)
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '.' { c } else { '_' })
            .collect();
        match self.number {
            Some(n) => format!("{version}.{n}"),
            None => format!("{version}-local"),
        }
    }

    fn of_object(object: &Map<String, Json>) -> Option<Self> {
        let version = object.get("version").and_then(Json::as_str).filter(|v| !v.is_empty())?.to_owned();
        let number = match object.get("build") {
            None | Some(Json::Null) => None,
            Some(n) => Some(n.as_u64().and_then(|n| u16::try_from(n).ok())?),
        };
        Some(Build { version, number })
    }

    fn to_json(&self) -> Json {
        json!({ "version": self.version, "build": self.number })
    }
}

fn written_by(app: &Path) -> Option<Build> {
    Build::of_object(&ssx_config::settings_file::read_object(&app.join(WRITTEN_BY)).ok()?)
}

fn sign(app: &Path, build: &Build) -> Result<(), Cut> {
    let bytes = serde_json::to_vec_pretty(&build.to_json()).map_err(|e| Cut::Failed(e.to_string()))?;
    ssx_files::create_dir_all(app)?;
    Ok(ssx_files::replace(&app.join(WRITTEN_BY), &bytes, &ssx_files::Options::new())?)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    NewBuild,
    Restore,
}

impl Reason {
    fn word(self) -> &'static str {
        match self {
            Reason::NewBuild => "new-build",
            Reason::Restore => "restore",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copied {
    pub name: &'static str,
    pub files: u64,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backup {
    pub name: String,
    pub made: SystemTime,
    pub of: Option<Build>,
    pub reason: Reason,
    pub items: Vec<Copied>,
}

impl Backup {
    pub fn bytes(&self) -> u64 {
        self.items.iter().map(|i| i.bytes).sum()
    }

    pub fn version(&self) -> String {
        self.of.as_ref().map_or_else(|| UNSIGNED.to_owned(), Build::shown)
    }

    pub fn time(&self) -> String {
        let utc = ssx_core::output::utc(self.made);
        let (day, time) = (utc.get(..10).unwrap_or_default(), utc.get(11..16).unwrap_or_default());
        format!("{day} {time} UTC")
    }

    fn read(dir: &Path) -> Option<Self> {
        let name = dir.file_name()?.to_str().filter(|n| !n.starts_with('.'))?.to_owned();
        let mut bytes = Vec::new();
        let file = ssx_files::open_plain(&dir.join(RECORD)).ok()??;
        file.take(MAX_RECORD + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 > MAX_RECORD {
            return None;
        }
        let Json::Object(m) = serde_json::from_slice(&bytes).ok()? else { return None };
        if m.get("format")?.as_u64()? != FORMAT {
            return None;
        }
        let made = UNIX_EPOCH.checked_add(Duration::from_secs(m.get("made")?.as_u64()?))?;
        let of = match m.get("of")? {
            Json::Null => None,
            Json::Object(of) => Some(Build::of_object(of)?),
            _ => return None,
        };
        let word = m.get("reason")?.as_str()?;
        let reason = [Reason::NewBuild, Reason::Restore].into_iter().find(|r| r.word() == word)?;
        let copied = m.get("items")?.as_object()?;
        let mut items = Vec::new();
        for name in ITEMS {
            let Some(v) = copied.get(name) else { continue };
            items.push(Copied { name, files: v.get("files")?.as_u64()?, bytes: v.get("bytes")?.as_u64()? });
        }
        if items.len() != copied.len() {
            return None;
        }
        Some(Backup { name, made, of, reason, items })
    }

    fn record(&self, by: &Build) -> Json {
        let made = self.made.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let items: Map<String, Json> =
            self.items.iter().map(|i| (i.name.to_owned(), json!({ "files": i.files, "bytes": i.bytes }))).collect();
        json!({
            "format": FORMAT,
            "made": made,
            "of": self.of.as_ref().map(Build::to_json),
            "by": by.to_json(),
            "reason": self.reason.word(),
            "items": items,
        })
    }
}

pub fn list(app: &Path) -> Vec<Backup> {
    let Ok(entries) = std::fs::read_dir(app.join(BACKUPS_DIR)) else { return Vec::new() };
    let plain = |e: &std::fs::DirEntry| e.file_type().is_ok_and(|t| t.is_dir());
    let mut found: Vec<Backup> = entries.flatten().filter(plain).filter_map(|e| Backup::read(&e.path())).collect();
    found.sort_by(|a, b| b.made.cmp(&a.made).then_with(|| b.name.cmp(&a.name)));
    found
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Before {
    SameBuild,
    NoData,
    Made(Backup),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stopped {
    pub why: String,
    pub may_go_on: bool,
}

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)
    }
}

impl From<String> for Stopped {
    fn from(why: String) -> Self {
        Stopped { why, may_go_on: true }
    }
}

pub fn before_start(app: &Path) -> Result<Before, Stopped> {
    before(app, &Build::this(), SystemTime::now())
}

pub fn before_update(app: &Path, next: &Build, its_folder: bool) -> Result<Option<Backup>, String> {
    update(app, next, its_folder, &Build::this(), SystemTime::now())
}

fn update(app: &Path, next: &Build, its_folder: bool, this: &Build, now: SystemTime) -> Result<Option<Backup>, String> {
    recover(app)?;
    if !holds_data(app) {
        return Ok(None);
    }
    let _held = Store::new(app).hold_still().map_err(held)?;
    let made = make(app, Job { of: written_by(app), by: this, reason: Reason::NewBuild, now, spare: None })?;
    if its_folder {
        signed_by(app, next)?;
    }
    Ok(Some(made))
}

pub fn without(app: &Path) -> Result<(), String> {
    signed_by(app, &Build::this())
}

pub(super) fn signed_by(app: &Path, build: &Build) -> Result<(), String> {
    sign(app, build).map_err(|cut| said(cut, app, None))
}

fn before(app: &Path, this: &Build, now: SystemTime) -> Result<Before, Stopped> {
    recover(app).map_err(|why| Stopped { why, may_go_on: false })?;
    if written_by(app).as_ref() == Some(this) {
        return Ok(Before::SameBuild);
    }
    if !holds_data(app) {
        sign(app, this).map_err(|cut| said(cut, app, None))?;
        return Ok(Before::NoData);
    }
    let _held = Store::new(app).hold_still().map_err(held)?;
    let of = written_by(app);
    if of.as_ref() == Some(this) {
        return Ok(Before::SameBuild);
    }
    let made = make(app, Job { of, by: this, reason: Reason::NewBuild, now, spare: None })?;
    sign(app, this).map_err(|cut| said(cut, app, None))?;
    Ok(Before::Made(made))
}

fn holds_data(app: &Path) -> bool {
    ITEMS.iter().any(|i| std::fs::symlink_metadata(app.join(i)).is_ok())
}

fn held(e: ProfileError) -> String {
    match e {
        ProfileError::InUse(_) => "a game plays one of the profiles now: close it first".to_owned(),
        ProfileError::Busy => "another program holds the profiles (a launcher, a game starting): try again".to_owned(),
        e => format!("the profiles cannot be held still: {e}"),
    }
}

fn said(cut: Cut, app: &Path, needs: Option<u64>) -> String {
    match (cut, needs) {
        (Cut::Full, Some(bytes)) => format!(
            "the disk is full: the backup needs {:.1} MB in {}; free some space and try again",
            bytes as f64 / 1e6,
            shown(&app.join(BACKUPS_DIR))
        ),
        (Cut::Full, None) => format!("the disk is full ({}): free some space and try again", shown(app)),
        (cut, _) => String::from(cut),
    }
}

struct Job<'a> {
    of: Option<Build>,
    by: &'a Build,
    reason: Reason,
    now: SystemTime,
    spare: Option<&'a str>,
}

fn make(app: &Path, job: Job<'_>) -> Result<Backup, String> {
    let dir = app.join(BACKUPS_DIR);
    let mut items = Vec::new();
    let mut entries = Vec::new();
    for name in ITEMS {
        if std::fs::symlink_metadata(app.join(name)).is_err_and(|e| e.kind() == ErrorKind::NotFound) {
            continue;
        }
        let mut found = walk(&app.join(name))?;
        found.retain(|(rel, kind, _)| *kind == Kind::Folder || !passing(rel));
        let files = found.iter().filter(|(_, kind, _)| *kind == Kind::File);
        let (files, bytes) = files.fold((0, 0), |(n, sum), (_, _, len)| (n + 1, sum + len));
        items.push(Copied { name, files, bytes });
        entries.extend(found);
    }
    let mut backup = Backup { name: String::new(), made: job.now, of: job.of, reason: job.reason, items };
    let staging = dir.join(MAKING);
    let result = (|| {
        ssx_files::create_dir_all(&dir)?;
        sweep(&dir).map_err(Cut::Failed)?;
        std::fs::create_dir(&staging).map_err(|e| Cut::of(e.kind(), format!("{}: {e}", shown(&staging))))?;
        copy_entries(app, &staging, &entries, &AtomicBool::new(false), &mut |_| {})?;
        let record = serde_json::to_vec_pretty(&backup.record(job.by)).map_err(|e| Cut::Failed(e.to_string()))?;
        ssx_files::create(&staging.join(RECORD), &record, &ssx_files::Options::new())?;
        ssx_files::sync_tree(&staging)?;
        name_it(&dir, &staging, &backup)
    })();
    match result {
        Ok(name) => backup.name = name,
        Err(cut) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(said(cut, app, Some(backup.bytes())));
        }
    }
    prune(app, job.spare);
    Ok(backup)
}

fn passing(rel: &Path) -> bool {
    let name = rel.file_name().and_then(|n| n.to_str());
    name.is_some_and(|n| n == IN_USE_FILE || ssx_files::partial_target(n).is_some())
}

fn name_it(dir: &Path, staging: &Path, backup: &Backup) -> Result<String, Cut> {
    let utc = ssx_core::output::utc(backup.made);
    let version = backup.of.as_ref().map_or_else(|| UNSIGNED.to_owned(), Build::token);
    let name = format!("{}-{version}", utc.get(..10).unwrap_or_default());
    for n in 1..=MAX_SAME {
        let name = if n == 1 { name.clone() } else { format!("{name}-{n}") };
        match ssx_files::rename_new(staging, &dir.join(&name)) {
            Ok(()) => return Ok(name),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(Cut::Failed(format!("{}: every name up to {name}-{MAX_SAME} is taken", shown(dir))))
}

fn sweep(dir: &Path) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", shown(dir)))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", shown(dir)))?;
        let name = entry.file_name();
        let ours = name.to_str().is_some_and(|n| n == MAKING || n.starts_with(GOING));
        if ours && entry.file_type().is_ok_and(|t| t.is_dir()) {
            let path = entry.path();
            std::fs::remove_dir_all(&path).map_err(|e| format!("{}: {e}", shown(&path)))?;
        }
    }
    Ok(())
}

fn prune(app: &Path, spare: Option<&str>) {
    let dir = app.join(BACKUPS_DIR);
    for old in list(app).into_iter().skip(KEPT).filter(|b| Some(b.name.as_str()) != spare) {
        let (from, going): (PathBuf, PathBuf) = (dir.join(&old.name), dir.join(format!("{GOING}{}", old.name)));
        let removed = ssx_files::rename_new(&from, &going)
            .map_err(|e| e.to_string())
            .and_then(|()| std::fs::remove_dir_all(&going).map_err(|e| format!("{}: {e}", shown(&going))));
        if let Err(e) = removed {
            ssx_core::eprintln!("note: an old backup was not removed: {e}");
        }
    }
}
