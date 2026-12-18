use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use ssx_files::newer::Syntax;

pub const FORMAT: i64 = 1;
pub const MAX_FILE_BYTES: u64 = 64 * 1024;
pub const MAX_PACKAGES: usize = 512;
pub const MAX_NAME: usize = 64;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackageRecord {
    pub writes: BTreeMap<String, i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordError {
    Name(String),
    Full,
}

impl fmt::Display for RecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(n) => write!(f, "{} is no package name", ssx_core::text::quoted(n)),
            Self::Full => write!(f, "the save's record holds {MAX_PACKAGES} packages already"),
        }
    }
}

impl std::error::Error for RecordError {}

fn beside(save: &Path, suffix: &str) -> PathBuf {
    let mut name = save.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(suffix);
    save.with_file_name(name)
}

// PORT(choice): which packages wrote a profile is kept in a file of the port's beside the save (each package's name
// and its writes' count, summed over the runs), so the save stays the console's format and loads in the game; the
// console has no packages.
pub fn record_path(save: &Path) -> PathBuf {
    beside(save, ".packages.toml")
}

pub fn keep_path(save: &Path) -> PathBuf {
    beside(save, ".keep")
}

fn name_ok(n: &str) -> bool {
    n.len() <= MAX_NAME && ssx_content::id::valid_namespace(n)
}

impl PackageRecord {
    pub fn can_add(&self, package: &str) -> Result<(), RecordError> {
        if !name_ok(package) {
            return Err(RecordError::Name(package.to_string()));
        }
        if !self.writes.contains_key(package) && self.writes.len() >= MAX_PACKAGES {
            return Err(RecordError::Full);
        }
        Ok(())
    }

    pub fn add(&mut self, package: &str) -> Result<(), RecordError> {
        self.can_add(package)?;
        let n = self.writes.entry(package.to_string()).or_insert(0);
        *n = n.saturating_add(1);
        Ok(())
    }

    pub fn write(&self) -> String {
        let mut out = format!("format = {FORMAT}\n\n[writes]\n");
        for (name, n) in &self.writes {
            out.push_str(&format!("\"{name}\" = {n}\n"));
        }
        out
    }

    pub fn parse(text: &str) -> Result<PackageRecord, String> {
        if text.len() as u64 > MAX_FILE_BYTES {
            return Err(format!("{} bytes (at most {MAX_FILE_BYTES})", text.len()));
        }
        Syntax::Toml.check(text.as_bytes(), FORMAT).map_err(|newer| newer.to_string())?;
        let table: toml::Table = text.parse().map_err(|e: toml::de::Error| e.message().to_string())?;
        if let Some(k) = table.keys().find(|k| *k != "format" && *k != "writes") {
            return Err(format!("unknown key {}", ssx_core::text::quoted(k)));
        }
        match table.get("format").and_then(toml::Value::as_integer) {
            Some(FORMAT) => {}
            Some(f) => return Err(format!("format {f} (this game reads {FORMAT})")),
            None => return Err("no integer `format`".into()),
        }
        let writes = match table.get("writes") {
            Some(toml::Value::Table(t)) => t,
            Some(_) => return Err("`writes` is no table".into()),
            None => return Ok(PackageRecord::default()),
        };
        if writes.len() > MAX_PACKAGES {
            return Err(format!("{} packages (at most {MAX_PACKAGES})", writes.len()));
        }
        let mut out = PackageRecord::default();
        for (name, v) in writes {
            if !name_ok(name) {
                return Err(format!("{} is no package name", ssx_core::text::quoted(name)));
            }
            match v.as_integer() {
                Some(n) if n >= 1 => out.writes.insert(name.clone(), n),
                _ => return Err(format!("{}: the count is no integer of at least 1", ssx_core::text::quoted(name))),
            };
        }
        Ok(out)
    }

    pub fn read_file(save: &Path) -> Result<Option<PackageRecord>> {
        let path = record_path(save);
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| path.display().to_string()),
        };
        if !meta.is_file() {
            anyhow::bail!("{}: not a regular file", path.display());
        }
        let mut bytes = Vec::new();
        let f = std::fs::File::open(&path).with_context(|| path.display().to_string())?;
        std::io::Read::read_to_end(&mut std::io::Read::take(f, MAX_FILE_BYTES + 1), &mut bytes)
            .with_context(|| path.display().to_string())?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            anyhow::bail!("{}: more than {MAX_FILE_BYTES} bytes", path.display());
        }
        let text = std::str::from_utf8(&bytes).with_context(|| format!("{}: not UTF-8", path.display()))?;
        PackageRecord::parse(text).map(Some).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))
    }

    pub fn write_file(&self, save: &Path) -> Result<()> {
        let path = record_path(save);
        if self.writes.is_empty() && !path.exists() {
            return Ok(());
        }
        ssx_files::replace(&path, self.write().as_bytes(), &ssx_files::Options::new())
            .map_err(|e| anyhow::anyhow!("{}: {}", path.display(), e.io()))
    }
}

pub fn write_record(save: &Path, record: &PackageRecord, unread: bool) -> Result<Option<PathBuf>> {
    let path = record_path(save);
    Syntax::Toml.check_file(&path, FORMAT).with_context(|| path.display().to_string())?;
    let mut aside = None;
    if unread && path.exists() {
        let names = (1..100).map(|n| beside(save, &format!(".packages.unread{n}")));
        let moved =
            ssx_files::move_aside(&path, names).map_err(|e| anyhow::anyhow!("{}: {}", path.display(), e.io()))?;
        aside = Some(moved.with_context(|| format!("{}: a hundred unread records are kept already", path.display()))?);
    }
    record.write_file(save)?;
    Ok(aside)
}

// PORT(choice): the keep-aside is one copy beside the save, made by the save writer before the first save in a run of
// the game that carries a package's write (so the copy is the save as the run found it), never again in that run,
// and replaced by a later run's; with the record it lets a player go back to the save before the packages' writes of
// the last run that had any. The console has no packages and keeps no copy.
pub fn keep_aside(save: &Path) -> Result<Option<PathBuf>> {
    let bytes = match std::fs::read(save) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| save.display().to_string()),
    };
    let keep = keep_path(save);
    ssx_files::replace(&keep, &bytes, &ssx_files::Options::new())
        .map_err(|e| anyhow::anyhow!("{}: {}", keep.display(), e.io()))?;
    Ok(Some(keep))
}

#[cfg(test)]
mod tests;
