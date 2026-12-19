use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use ssx_content::version::Version;
use ssx_files::newer::Syntax;

pub const FILE: &str = ssx_assets::content::mods::ORIGINS_FILE;
pub const FORMAT: u32 = 1;
pub const MAX_BYTES: u64 = 256 << 10;
pub const MAX_RECORDS: usize = 1_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub folder: String,
    pub name: String,
    pub repo_id: u64,
    pub repo: String,
    pub version: String,
    pub sha256: String,
    pub channel: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct OriginsFile {
    format: u32,
    #[serde(default)]
    origins: Vec<Record>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Records {
    map: BTreeMap<String, Record>,
}

impl Records {
    pub fn read(app_dir: &Path) -> (Self, Option<String>) {
        let path = app_dir.join(FILE);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Self::default(), None),
            Err(e) => return (Self::default(), Some(format!("{FILE}: {e}"))),
        };
        match Self::parse(&bytes) {
            Ok(records) => (records, None),
            Err(e) => (Self::default(), Some(e)),
        }
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() as u64 > MAX_BYTES {
            return Err(format!("{FILE}: over {MAX_BYTES} bytes"));
        }
        let text = std::str::from_utf8(bytes).map_err(|_| format!("{FILE}: not UTF-8"))?;
        Syntax::Toml.check(bytes, i64::from(FORMAT)).map_err(|newer| format!("{FILE}: {newer}"))?;
        let parsed: OriginsFile =
            toml::from_str(text).map_err(|e| format!("{FILE}: {}", ssx_core::text::message(e.message())))?;
        if parsed.format != FORMAT {
            return Err(format!("{FILE}: format {}; this launcher reads {FORMAT}", parsed.format));
        }
        if parsed.origins.len() > MAX_RECORDS {
            return Err(format!("{FILE}: {} records (at most {MAX_RECORDS})", parsed.origins.len()));
        }
        let mut map = BTreeMap::new();
        for (i, r) in parsed.origins.into_iter().enumerate() {
            check(&r).map_err(|why| format!("{FILE}: record {i} ({}): {why}", ssx_core::text::quoted(&r.folder)))?;
            let key = r.folder.to_ascii_lowercase();
            if map.insert(key, r).is_some() {
                return Err(format!("{FILE}: a folder is recorded twice"));
            }
        }
        Ok(Records { map })
    }

    pub fn of_project(&self, name: &str) -> Option<&Record> {
        self.map.values().find(|r| r.name == name)
    }

    pub fn get(&self, folder: &str) -> Option<&Record> {
        self.map.get(&folder.to_ascii_lowercase())
    }

    pub fn insert(&mut self, record: Record) {
        self.map.insert(record.folder.to_ascii_lowercase(), record);
    }

    pub fn remove(&mut self, folder: &str) {
        self.map.remove(&folder.to_ascii_lowercase());
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Record> {
        self.map.values()
    }

    pub fn repo_ids(&self) -> std::collections::BTreeSet<u64> {
        self.map.values().map(|r| r.repo_id).collect()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn to_toml(&self) -> String {
        let file = OriginsFile { format: FORMAT, origins: self.map.values().cloned().collect() };
        toml::to_string(&file).unwrap_or_default()
    }

    pub fn write(&self, app_dir: &Path) -> Result<(), String> {
        let path = app_dir.join(FILE);
        Syntax::Toml.check_file(&path, i64::from(FORMAT)).map_err(|newer| format!("{FILE}: {newer}"))?;
        ssx_files::create_dir_all(app_dir).map_err(|e| format!("{FILE}: {e}"))?;
        ssx_files::replace(&path, self.to_toml().as_bytes(), &ssx_files::Options::new())
            .map_err(|e| format!("{FILE}: {e}"))
    }
}

pub fn forget(app_dir: &Path, folder: &str) -> Result<(), String> {
    let (mut records, _why) = Records::read(app_dir);
    if records.get(folder).is_none() {
        return Ok(());
    }
    records.remove(folder);
    records.write(app_dir)
}

fn check(r: &Record) -> Result<(), String> {
    ssx_content::path::check_package_path(&r.folder, false).map_err(|e| e.to_string())?;
    if r.folder.to_ascii_lowercase().ends_with(".zip") {
        return Err("a .zip is no folder".into());
    }
    ssx_modindex::valid_package_name(&r.name).map_err(|e| e.to_string())?;
    if r.repo_id == 0 {
        return Err("no repository id".into());
    }
    let repo_ok = r.repo.split_once('/').is_some_and(|(o, n)| {
        !o.is_empty()
            && o.len() <= 39
            && !n.is_empty()
            && n.len() <= 100
            && r.repo.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'/'))
    });
    if !repo_ok {
        return Err("not an owner/name repository".into());
    }
    r.version.parse::<Version>().map_err(|e| e.to_string())?;
    let hex = r.sha256.len() == 64 && r.sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !hex {
        return Err("the SHA-256 is not 64 lower-case hex digits".into());
    }
    if r.channel != "release" && r.channel != "beta" {
        return Err("the channel is neither release nor beta".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> Record {
        Record {
            folder: "neon-board".into(),
            name: "neon-board".into(),
            repo_id: 1234,
            repo: "someone/neon-board".into(),
            version: "1.2.0".into(),
            sha256: "ab".repeat(32),
            channel: "release".into(),
        }
    }

    #[test]
    fn records_round_trip_and_refuse_what_it_did_not_write() {
        let mut records = Records::default();
        records.insert(record());
        records.insert(Record { folder: "Neon-Board".into(), ..record() });
        assert_eq!(records.len(), 1, "one folder per spelling");
        let text = records.to_toml();
        assert_eq!(Records::parse(text.as_bytes()).unwrap(), records);
        assert!(Records::parse(text.as_bytes()).unwrap().get("NEON-BOARD").is_some());
        for (why, change) in [
            ("an unknown field", text.replace("channel = \"release\"", "channel = \"release\"\nextra = 1")),
            ("a bad format", text.replace("format = 1", "format = 2")),
            ("a bad version", text.replace("version = \"1.2.0\"", "version = \"1.2\"")),
            ("a bad hash", text.replace(&"ab".repeat(32), "AB")),
            ("a bad channel", text.replace("channel = \"release\"", "channel = \"nightly\"")),
            ("no id", text.replace("repo_id = 1234", "repo_id = 0")),
            ("a zip folder", text.replace("folder = \"Neon-Board\"", "folder = \"neonboard.zip\"")),
        ] {
            assert!(Records::parse(change.as_bytes()).is_err(), "{why}: {change}");
        }
        let twice = format!("{text}\n{}", text.trim_start_matches("format = 1\n"));
        assert!(Records::parse(twice.as_bytes()).is_err(), "two format lines");
    }

    #[test]
    fn a_missing_file_is_no_record_and_a_bad_one_says_why() {
        let dir = std::env::temp_dir().join(format!("launcher-origins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(Records::read(&dir), (Records::default(), None));
        let mut records = Records::default();
        records.insert(record());
        records.write(&dir).unwrap();
        let (read, why) = Records::read(&dir);
        assert_eq!((read.len(), why), (1, None));
        std::fs::write(dir.join(FILE), b"format = 1\norigins = [{ folder = 1 }]").unwrap();
        assert!(Records::read(&dir).1.is_some_and(|e| e.starts_with(FILE)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_newer_versions_file_is_left_as_it_is() {
        let dir = std::env::temp_dir().join(format!("launcher-origins-newer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let text = "format = 2\nanother = \"shape\"\n";
        std::fs::write(dir.join(FILE), text).unwrap();
        let (records, why) = Records::read(&dir);
        assert!(records.is_empty() && why.is_some_and(|w| w.contains("newer version")));
        assert!(Records::default().write(&dir).unwrap_err().contains("newer version"));
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), text);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
