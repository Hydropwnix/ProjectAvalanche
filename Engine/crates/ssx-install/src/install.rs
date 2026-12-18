use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ssx_core::layout::{APP_FOLDER, GAME, PROGRAMS};
use ssx_update::disk::{Files, Folder, Found as At, Patient, look};
use ssx_update::error::Error;
use ssx_update::lock::Lock;
use ssx_update::record::{Install, PORTABLE, SETUP, Stored};
use ssx_update::types::Platform;

use crate::found::{Contents, Ours};
use crate::place::Place;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    Running(Vec<String>),
    Busy,
    Disk(PathBuf, io::ErrorKind, String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Prepared {
    pub new: bool,
    pub flat: bool,
    pub portable: bool,
}

fn stop(path: &Path, e: &io::Error) -> Stop {
    Stop::Disk(path.to_path_buf(), e.kind(), e.to_string())
}

pub fn running(folder: &Folder, files: &dyn Files, wait: Duration) -> Vec<String> {
    running_but(folder, files, wait, None)
}

pub fn running_but(folder: &Folder, files: &dyn Files, wait: Duration, but: Option<&Path>) -> Vec<String> {
    let end = Instant::now() + wait;
    loop {
        let runs: Vec<String> = programs(folder)
            .into_iter()
            .filter(|path| Some(path.as_path()) != but && files.runs(path))
            .map(|path| path.file_name().unwrap_or_default().to_string_lossy().into_owned())
            .collect();
        if runs.is_empty() || Instant::now() >= end {
            return runs;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn programs(folder: &Folder) -> Vec<PathBuf> {
    let ending = if folder.platform() == Platform::WindowsX64 { ".exe" } else { "" };
    let app = folder.root().join(APP_FOLDER);
    let names = PROGRAMS.map(|name| format!("{name}{ending}"));
    let both = names.iter().flat_map(|name| [app.join(name), folder.root().join(name)]);
    let all = std::iter::once(folder.launcher()).chain(both);
    all.filter(|path| matches!(look(path), Ok(At::File(_)))).collect()
}

pub fn prepare(
    place: &Place,
    platform: Platform,
    parts: &BTreeMap<String, bool>,
    files: &dyn Files,
    wait: Duration,
) -> Result<Prepared, Stop> {
    let folder = Folder::new(&place.folder, platform);
    let ours = match &place.holds {
        Contents::Ours(ours) => Some(ours),
        Contents::Empty | Contents::GameDataOnly | Contents::Other => None,
    };
    let runs = running(&folder, files, wait);
    if !runs.is_empty() {
        return Err(Stop::Running(runs));
    }
    let held = match look(&folder.update()) {
        Ok(At::Folder) => Some(lock(&folder)?),
        _ => None,
    };
    let disk = Patient::new(files);
    disk.run(|f| f.make_folder(folder.root())).map_err(|e| stop(folder.root(), &e))?;
    let mut install = match ours {
        Some(Ours { install: Some(install), .. }) => install.clone(),
        _ => match Install::load(&folder.install()) {
            Ok(Stored::Here(install)) if install.is_ours() => install,
            _ => Install::new(platform, SETUP),
        },
    };
    let portable = ours.is_some_and(|ours| ours.portable);
    install.set_how(if portable { PORTABLE } else { SETUP });
    install.set_parts(parts);
    disk.run(|f| install.save(f, &folder.install())).map_err(|e| stop(&folder.install(), &e))?;
    empty(&folder, &disk, held)?;
    if ours.is_some() {
        remove_inno_leftovers(&folder, &disk)?;
    }
    let flat = ours.is_some_and(|ours| ours.flat_files);
    Ok(Prepared { new: ours.is_none(), flat, portable })
}

fn is_inno_temporary(name: &std::ffi::OsStr) -> bool {
    let Some(name) = name.to_str() else { return false };
    let Some(middle) = name.strip_prefix("is-").and_then(|rest| rest.strip_suffix(".tmp")) else { return false };
    middle.len() == 10 && middle.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
}

// PORT(choice): Setup's prepare step (and the uninstaller, uninstall.iss) remove such files at the root of an install of
// ours: Inno Setup writes the uninstaller there through one, and a Setup killed meanwhile left it in 1 and in 3 of 12
// cuts under Wine (round inst1). Only that exact name of Inno's at the root; app\ and update\ are emptied whole anyway.
// The console installed from its disc and had no installer to cut.
fn remove_inno_leftovers(folder: &Folder, disk: &Patient<'_>) -> Result<(), Stop> {
    let root = folder.root();
    for entry in fs::read_dir(root).map_err(|e| stop(root, &e))? {
        let path = entry.map_err(|e| stop(root, &e))?.path();
        let named = path.file_name().is_some_and(is_inno_temporary);
        if named && matches!(look(&path).map_err(|e| stop(&path, &e))?, At::File(_)) {
            disk.run(|f| f.remove(&path)).map_err(|e| stop(&path, &e))?;
        }
    }
    Ok(())
}

fn lock(folder: &Folder) -> Result<Lock, Stop> {
    Lock::take(folder).map_err(|e| match e {
        Error::Busy => Stop::Busy,
        e => Stop::Disk(folder.lock(), io::ErrorKind::Other, e.to_string()),
    })
}

fn empty(folder: &Folder, disk: &Patient<'_>, held: Option<Lock>) -> Result<(), Stop> {
    let remove = |path: &Path| disk.remove_tree(path).map_err(|e| stop(path, &e));
    let (app, update) = (folder.root().join(APP_FOLDER), folder.update());
    for path in [&app, &update] {
        if matches!(look(path).map_err(|e| stop(path, &e))?, At::File(_) | At::Other) {
            remove(path)?;
        }
    }
    let lock = held.map_or_else(|| lock(folder), Ok)?;
    remove(&folder.journal())?;
    remove(&app)?;
    disk.run(|f| f.make_folder(&app)).map_err(|e| stop(&app, &e))?;
    for entry in fs::read_dir(&update).map_err(|e| stop(&update, &e))? {
        let path = entry.map_err(|e| stop(&update, &e))?.path();
        if path != folder.lock() {
            remove(&path)?;
        }
    }
    drop(lock);
    Ok(())
}

// PORT(choice): Setup (Inno Setup 7.1.1) writes the launcher as app/Project Avalanche.exe.setup and the helper moves it
// over the root's launcher in one rename; a Setup killed at any of 12 points under Wine left no launcher half written.
// A PC's installer; the console installed from its disc.
pub fn staged_launcher(folder: &Folder) -> PathBuf {
    folder.root().join(APP_FOLDER).join(format!("{}.setup", folder.platform().launcher()))
}

pub fn place_launcher(folder: &Folder, files: &dyn Files) -> Result<(), Stop> {
    let staged = staged_launcher(folder);
    let launcher = folder.launcher();
    match look(&staged) {
        Ok(At::File(_)) => {
            Patient::new(files).run(|f| f.move_over(&staged, &launcher)).map_err(|e| stop(&launcher, &e))
        }
        Ok(At::Nothing) if matches!(look(&launcher), Ok(At::File(_))) => Ok(()),
        Ok(_) => Err(stop(&staged, &io::Error::new(io::ErrorKind::NotFound, "the launcher is not there"))),
        Err(e) => Err(stop(&staged, &e)),
    }
}

pub fn finish(folder: &Folder, files: &dyn Files) -> Result<(), Stop> {
    let disk = Patient::new(files);
    let game = folder.root().join(match folder.platform() {
        Platform::WindowsX64 => format!("{GAME}.exe"),
        Platform::LinuxX64 => GAME.to_owned(),
    });
    let old: Vec<_> = ssx_update::path::flat(folder.platform()).map(|(path, _)| path).collect();
    let mut paths: Vec<PathBuf> = old.iter().map(|path| folder.at(path)).collect();
    paths.sort_by_key(|path| *path == game);
    for path in &paths {
        let above = path.parent().filter(|dir| *dir != folder.root());
        let reached = above.is_none_or(|dir| matches!(look(dir), Ok(At::Folder)));
        if reached && matches!(look(path), Ok(At::File(_))) {
            disk.run(|f| f.remove(path)).map_err(|e| stop(path, &e))?;
        }
    }
    let folders = old.iter().flat_map(|path| path.folders());
    disk.remove_empty(folder.root(), folders).map_err(|e| stop(folder.root(), &e))
}

pub fn undo(folder: &Folder, files: &dyn Files) -> Result<(), Stop> {
    let disk = Patient::new(files);
    let root = folder.root();
    let ours = [root.join(APP_FOLDER), folder.update(), folder.launcher(), folder.install()];
    for path in ours {
        disk.remove_tree(&path).map_err(|e| stop(&path, &e))?;
    }
    disk.run(|f| f.remove_folder(root)).map(drop).map_err(|e| stop(root, &e))
}

// PORT(choice): deleted by fixed names only (the 19 files of 0.4.x, the launcher, install.json, app/, update/), never
// by a pattern, after up to 60 s for running programs to end; `.update-*` leftovers of 0.4.x's updater stay. A PC's
// install folder; the console had none.
pub fn leave(folder: &Folder, files: &dyn Files) -> Result<(), Stop> {
    removed(folder, files, None)
}

pub fn remove_own(folder: &Folder, files: &dyn Files) -> Result<(), Stop> {
    if folder.platform() != Platform::LinuxX64 {
        let why = io::Error::new(io::ErrorKind::Unsupported, "the uninstaller removes it");
        return Err(stop(folder.root(), &why));
    }
    removed(folder, files, Some(&folder.launcher()))
}

fn removed(folder: &Folder, files: &dyn Files, itself: Option<&Path>) -> Result<(), Stop> {
    let root = folder.root();
    match crate::found::contents(root, folder.platform()) {
        Ok(Ok(Contents::Ours(_))) => {}
        Ok(_) => return Err(stop(root, &io::Error::new(io::ErrorKind::InvalidInput, "no install of ours"))),
        Err(e) => return Err(stop(root, &e)),
    }
    let runs = running_but(folder, files, Duration::from_secs(60), itself);
    if !runs.is_empty() {
        return Err(Stop::Running(runs));
    }
    finish(folder, files)?;
    undo(folder, files)
}

#[cfg(test)]
mod tests;
