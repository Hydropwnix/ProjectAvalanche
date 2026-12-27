use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

use serde_json::{Value as Json, json};

use super::super::copy_in::{Cut, Kind, copy_entries, shown, walk};
use super::{BACKUPS_DIR, Backup, Build, ITEMS, Job, Reason, held, holds_data, list, make, said, written_by};
use crate::profiles::Store;

const STAGING: &str = ".restore";
const READY: &str = ".restore.ready";
const DONE: &str = ".restore.done";
const ASIDE: &str = ".restore.kept";
const NEW: &str = "new";
const OLD: &str = "old";
const ABSENT: &str = "absent.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Restored {
    pub from: Backup,
    pub before: Option<Backup>,
}

pub fn restore(app: &Path, name: &str) -> Result<Restored, String> {
    put_back(app, name, &Build::this(), SystemTime::now())
}

pub(super) fn put_back(app: &Path, name: &str, this: &Build, now: SystemTime) -> Result<Restored, String> {
    recover(app)?;
    let from = list(app).into_iter().find(|b| b.name == name);
    let from = from.ok_or_else(|| format!("there is no whole backup called {}", ssx_core::text::shown(name)))?;
    let mut still = Store::new(app).hold_still().map_err(held)?;
    let mut entries = Vec::new();
    let dir = app.join(BACKUPS_DIR).join(&from.name);
    for item in &from.items {
        let found = walk(&dir.join(item.name))?;
        let files = found.iter().filter(|(_, kind, _)| *kind == Kind::File);
        let (files, bytes) = files.fold((0, 0), |(n, sum), (_, _, len)| (n + 1, sum + len));
        if (files, bytes) != (item.files, item.bytes) {
            return Err(format!(
                "the backup {} is damaged: {} holds {files} files of {bytes} bytes, its record says {} of {}",
                from.name, item.name, item.files, item.bytes
            ));
        }
        entries.extend(found);
    }
    let before = match holds_data(app) {
        true => {
            let of = written_by(app);
            Some(make(app, Job { of, by: this, reason: Reason::Restore, now, spare: Some(&from.name) })?)
        }
        false => None,
    };
    let staging = app.join(STAGING);
    let staged = (|| {
        let new = staging.join(NEW);
        ssx_files::create_dir_all(&new)?;
        ssx_files::create_dir_all(&staging.join(OLD))?;
        copy_entries(&dir, &new, &entries, &AtomicBool::new(false), &mut |_| {})?;
        let absent: Vec<&str> = ITEMS.into_iter().filter(|i| !from.items.iter().any(|c| c.name == *i)).collect();
        let absent = json!({ "absent": absent }).to_string();
        ssx_files::create(&staging.join(ABSENT), absent.as_bytes(), &ssx_files::Options::new())?;
        ssx_files::sync_tree(&staging)?;
        Ok::<(), Cut>(ssx_files::rename_new(&staging, &app.join(READY))?)
    })();
    if let Err(cut) = staged {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(said(cut, app, None));
    }
    still.let_folders_go();
    swap(app).map_err(|why| format!("the older files are not all in place yet, the next start goes on: {why}"))?;
    Ok(Restored { from, before })
}

pub fn recover(app: &Path) -> Result<(), String> {
    let there = |name: &str| std::fs::symlink_metadata(app.join(name)).is_ok();
    if ![STAGING, READY, DONE].into_iter().any(there) {
        return Ok(());
    }
    let mut still = Store::new(app).hold_still().map_err(held)?;
    for left in [STAGING, DONE] {
        if there(left) {
            let path = app.join(left);
            std::fs::remove_dir_all(&path).map_err(|e| format!("{}: {e}", shown(&path)))?;
        }
    }
    still.let_folders_go();
    if there(READY) { swap(app) } else { Ok(()) }
}

fn swap(app: &Path) -> Result<(), String> {
    let ready = app.join(READY);
    let (new, old) = (ready.join(NEW), ready.join(OLD));
    let absent = ssx_config::settings_file::read_object(&ready.join(ABSENT)).map_err(|e| format!("{e:#}"))?;
    let absent = absent.get("absent").and_then(Json::as_array);
    let absent = absent.ok_or_else(|| format!("{}: not a restore's", shown(&ready.join(ABSENT))))?;
    let there = |path: &Path| std::fs::symlink_metadata(path).is_ok();
    for item in ITEMS {
        let (here, fresh, aside) = (app.join(item), new.join(item), old.join(item));
        let leaves = absent.iter().any(|a| a.as_str() == Some(item)) && !there(&aside);
        if there(&here) && (there(&fresh) || leaves) {
            if there(&aside) {
                let names = (1..=99).map(|n| app.join(format!("{ASIDE}-{n}-{item}")));
                let kept = ssx_files::move_aside(&here, names).map_err(|e| e.to_string())?;
                let kept = kept.ok_or_else(|| format!("{}: no name left to keep it under", shown(&here)))?;
                ssx_core::eprintln!("note: {item} was made while a restore was cut short: kept as {}", shown(&kept));
            } else {
                ssx_files::rename_new(&here, &aside).map_err(|e| e.to_string())?;
            }
        }
        if there(&fresh) {
            ssx_files::rename_new(&fresh, &here).map_err(|e| e.to_string())?;
        }
    }
    let done = app.join(DONE);
    ssx_files::rename_new(&ready, &done).map_err(|e| e.to_string())?;
    if let Err(e) = std::fs::remove_dir_all(&done) {
        ssx_core::eprintln!("note: {}: {e}", shown(&done));
    }
    Ok(())
}
