#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Map, Value as Json};

use super::{AppFolder, AppFolderError};
use crate::profiles::{self, ProfileError, Store};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    pub name: &'static str,
    pub folder: bool,
    pub what: &'static str,
}

const fn item(name: &'static str, folder: bool, what: &'static str) -> Item {
    Item { name, folder, what }
}

// PORT(choice): the player's own files are copied, the mods with the list of those switched on, the launcher's record
// of where they came from, the player's files for them (ModFiles) and the moves of their data the player agreed to
// (succession.toml); the logs (game.log …), the caches (LauncherCache, ResourceCache, Cache, Blocklists), Benchmarks
// and Screenshots stay in the old folder (made again, or the player's to move). The console had no folders.
pub const ITEMS: [Item; 16] = [
    item(profiles::PROFILES_DIR, true, "profiles and saves"),
    item(profiles::OLD_SAVES_DIR, true, "the save of 0.4.2 and before"),
    item(crate::content::mods::MODS_DIR, true, "mods"),
    item(crate::content::mods::ENABLED_FILE, false, "which mods are switched on"),
    item(crate::content::mods::ORIGINS_FILE, false, "where your mods came from"),
    item(ssx_content::user::FOLDER, true, "your files for mods"),
    item(ssx_content::succession::APP_PENDING_FILE, false, "the mods' data moves you agreed to"),
    item("DLC", true, "DLC and title updates"),
    item("Tuner", true, "level-15 data"),
    item("ScriptData", true, "the scripts' stored data"),
    item("Server", true, "the Host page's server"),
    item("LauncherArt", true, "your launcher pictures"),
    item("identity.key", false, "your online identity"),
    item("known_servers.txt", false, "the servers' keys you trusted"),
    item("servers.json", false, "your favourite servers"),
    item(crate::export_index::EXPORTS_FILE, false, "your exports' records"),
];
pub const SETTINGS: &str = "settings.json";
pub const GAME_DATA: &str = "GameData";
pub const STAGING: &str = ".copy-in";
pub const READY: &str = ".copy-in.ready";
pub const KEPT: &str = ".copy-in.kept";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub from: PathBuf,
    pub to: PathBuf,
    pub items: Vec<Found>,
    pub settings: bool,
    pub game_data: Option<Found>,
    pub blocked: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub item: Item,
    pub bytes: u64,
    pub files: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameDataChoice {
    Copy,
    UseWhereItIs,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Copied {
    pub items: Vec<&'static str>,
    pub notes: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
}

pub fn offer(folder: &AppFolder, system: Result<PathBuf, AppFolderError>) -> Option<Offer> {
    if !folder.source.beside_program() {
        return None;
    }
    let from = system.ok()?;
    let to = folder.path.clone();
    let (from_c, to_c) = (std::fs::canonicalize(&from).ok()?, std::fs::canonicalize(&to).unwrap_or(to.clone()));
    if from_c == to_c || has_player_data(&to) {
        return None;
    }
    let mut there = items_of(&from);
    if to_c.starts_with(&from_c) {
        there.blocked = Some("the new folder lies inside the old one".to_owned());
    }
    let offer = there.into_offer(from, to);
    (!offer.items.is_empty() || offer.settings || offer.game_data.is_some()).then_some(offer)
}

#[derive(Clone, Debug, Default)]
pub(super) struct There {
    items: Vec<Found>,
    settings: bool,
    game_data: Option<Found>,
    blocked: Option<String>,
}

pub(super) fn items_of(from: &Path) -> There {
    let mut there = There::default();
    for item in ITEMS.iter().copied().filter(|i| std::fs::symlink_metadata(from.join(i.name)).is_ok()) {
        match size_of(&from.join(item.name), item.folder) {
            Ok((bytes, files)) => there.items.push(Found { item, bytes, files }),
            Err(why) => there.blocked = there.blocked.or(Some(why)),
        }
    }
    there.settings = std::fs::symlink_metadata(from.join(SETTINGS)).is_ok();
    if game_data_inside(from) {
        match size_of(&from.join(GAME_DATA), true) {
            Ok((bytes, files)) => {
                there.game_data = Some(Found { item: item(GAME_DATA, true, "the game data"), bytes, files });
            }
            Err(why) => there.blocked = there.blocked.or(Some(why)),
        }
    }
    there
}

impl There {
    pub(super) fn into_offer(self, from: PathBuf, to: PathBuf) -> Offer {
        let There { items, settings, game_data, blocked } = self;
        let own_data = std::fs::symlink_metadata(to.join(GAME_DATA)).is_ok();
        Offer { from, to, items, settings, game_data: game_data.filter(|_| !own_data), blocked }
    }
}

pub fn has_player_data(dir: &Path) -> bool {
    ITEMS.iter().any(|i| std::fs::symlink_metadata(dir.join(i.name)).is_ok())
}

fn game_data_inside(from: &Path) -> bool {
    let default = from.join(GAME_DATA);
    let named = ssx_config::settings_file::read_object(&from.join(SETTINGS))
        .ok()
        .and_then(|m| m.get("game_data").and_then(Json::as_str).map(PathBuf::from));
    named.is_none_or(|p| p == default) && std::fs::metadata(&default).is_ok_and(|m| m.is_dir())
}

fn size_of(path: &Path, folder: bool) -> Result<(u64, u64), String> {
    let mut total = (0, 0);
    for (_, kind, len) in walk(path)? {
        if kind == Kind::File {
            total = (total.0 + len, total.1 + 1);
        }
    }
    if folder != matches!(walk_root_kind(path)?, Kind::Folder) {
        return Err(format!("{} is not a {}", shown(path), if folder { "folder" } else { "file" }));
    }
    Ok(total)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Folder,
    File,
}

pub(super) fn shown(p: &Path) -> String {
    ssx_core::text::shown_max(&p.to_string_lossy(), ssx_core::text::PATH_CHARS).to_string()
}

fn walk_root_kind(path: &Path) -> Result<Kind, String> {
    let m = std::fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", shown(path)))?;
    match m.file_type() {
        t if t.is_dir() => Ok(Kind::Folder),
        t if t.is_file() => Ok(Kind::File),
        _ => Err(format!("{} is a link or a special file: it is not copied", shown(path))),
    }
}

pub(super) fn walk(root: &Path) -> Result<Vec<(PathBuf, Kind, u64)>, String> {
    let base = root.parent().unwrap_or(Path::new(""));
    let mut out = Vec::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(path) = todo.pop() {
        let kind = walk_root_kind(&path)?;
        let rel = path.strip_prefix(base).map_err(|e| e.to_string())?.to_path_buf();
        let len = std::fs::symlink_metadata(&path).map(|m| m.len()).unwrap_or(0);
        out.push((rel, kind, if kind == Kind::File { len } else { 0 }));
        if kind == Kind::Folder {
            let entries = std::fs::read_dir(&path).map_err(|e| format!("{}: {e}", shown(&path)))?;
            for entry in entries {
                todo.push(entry.map_err(|e| format!("{}: {e}", shown(&path)))?.path());
            }
        }
    }
    Ok(out)
}

fn held(e: ProfileError, which: &str) -> String {
    match e {
        ProfileError::InUse(_) => format!("a game plays a profile of {which} now: close it first; nothing was copied"),
        ProfileError::Busy => {
            format!("another program holds {which}'s profiles (a launcher, a game starting): try again")
        }
        e => format!("{which}'s profiles cannot be held still: {e}"),
    }
}

pub fn copy(
    offer: &Offer,
    game_data: Option<GameDataChoice>,
    cancel: &AtomicBool,
    progress: &dyn Fn(Progress),
) -> Result<Copied, String> {
    if let Some(why) = &offer.blocked {
        return Err(why.clone());
    }
    let _new = Store::new(&offer.to).hold_still().map_err(|e| held(e, "the new folder"))?;
    let earlier = recover_held(&offer.to)?;
    if has_player_data(&offer.to) {
        return Err("the new folder has the player's files of its own now: nothing was copied".to_owned());
    }
    let staging = offer.to.join(STAGING);
    let own_data = std::fs::symlink_metadata(offer.to.join(GAME_DATA)).is_ok();
    let copy_data = game_data == Some(GameDataChoice::Copy) && offer.game_data.is_some() && !own_data;
    let result = (|| {
        ssx_files::create_dir_all(&staging).map_err(|e| e.to_string())?;
        let old = Store::new(&offer.from).hold_still().map_err(|e| held(e, "the old folder"))?;
        let mut entries = Vec::new();
        for found in &offer.items {
            entries.extend(walk(&offer.from.join(found.item.name))?);
        }
        let data = if copy_data { walk(&offer.from.join(GAME_DATA))? } else { Vec::new() };
        let total: u64 = entries.iter().chain(&data).map(|(_, _, len)| len).sum();
        let mut done = 0;
        copy_entries(&offer.from, &staging, &entries, cancel, &mut |len| {
            done += len;
            progress(Progress { done, total });
        })?;
        if offer.settings {
            let object = ssx_config::settings_file::read_object(&offer.from.join(SETTINGS))
                .map_err(|e| format!("the old folder's {SETTINGS}: {e:#}"))?;
            let object = for_new_folder(object, &offer.from, game_data, own_data || copy_data);
            let bytes = serde_json::to_vec_pretty(&Json::Object(object)).map_err(|e| e.to_string())?;
            ssx_files::create(&staging.join(SETTINGS), &bytes, &ssx_files::Options::new())
                .map_err(|e| e.to_string())?;
        }
        drop(old);
        copy_entries(&offer.from, &staging, &data, cancel, &mut |len| {
            done += len;
            progress(Progress { done, total });
        })?;
        ssx_files::sync_tree(&staging).map_err(|e| e.to_string())?;
        ssx_files::rename_new(&staging, &offer.to.join(READY)).map_err(|e| e.to_string())
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(e);
    }
    let mut copied = finish(&offer.to)?;
    copied.notes.splice(0..0, earlier.notes);
    Ok(copied)
}

#[derive(Debug)]
pub(super) enum Cut {
    Stopped,
    Full,
    Failed(String),
}

impl Cut {
    pub(super) fn of(kind: std::io::ErrorKind, text: String) -> Self {
        use std::io::ErrorKind::{QuotaExceeded, StorageFull};
        if matches!(kind, StorageFull | QuotaExceeded) { Cut::Full } else { Cut::Failed(text) }
    }
}

impl From<ssx_files::Error> for Cut {
    fn from(e: ssx_files::Error) -> Self {
        Cut::of(e.kind(), e.to_string())
    }
}

impl From<Cut> for String {
    fn from(cut: Cut) -> Self {
        match cut {
            Cut::Stopped => "the copy was stopped: nothing was copied".to_owned(),
            Cut::Full => "the disk is full: nothing was copied".to_owned(),
            Cut::Failed(why) => why,
        }
    }
}

pub(super) fn copy_entries(
    from: &Path,
    to: &Path,
    entries: &[(PathBuf, Kind, u64)],
    cancel: &AtomicBool,
    each: &mut dyn FnMut(u64),
) -> Result<(), Cut> {
    for (rel, kind, len) in entries {
        if cancel.load(Ordering::Acquire) {
            return Err(Cut::Stopped);
        }
        let (src, dst) = (from.join(rel), to.join(rel));
        match kind {
            Kind::Folder => {
                std::fs::create_dir(&dst).map_err(|e| Cut::of(e.kind(), format!("{}: {e}", shown(&dst))))?;
            }
            Kind::File => ssx_files::copy_new(&src, &dst)?,
        }
        each(*len);
    }
    Ok(())
}

pub fn for_new_folder(
    mut object: Map<String, Json>,
    from: &Path,
    game_data: Option<GameDataChoice>,
    has_data: bool,
) -> Map<String, Json> {
    let default = from.join(GAME_DATA);
    let named = object.get("game_data").and_then(Json::as_str).map(PathBuf::from);
    let elsewhere = named.as_ref().is_some_and(|p| *p != default);
    if has_data || (!elsewhere && game_data != Some(GameDataChoice::UseWhereItIs)) {
        object.remove("game_data");
    } else if !elsewhere && let Some(text) = default.to_str() {
        object.insert("game_data".to_owned(), Json::String(text.to_owned()));
    }
    let server = from.join("Server");
    if let Some(Json::Object(host)) = object.get_mut("host")
        && host.get("folder").and_then(Json::as_str).is_some_and(|p| Path::new(p) == server)
    {
        host.remove("folder");
    }
    object
}

pub fn merge_into(theirs: &mut Map<String, Json>, ours: Map<String, Json>) {
    for (key, value) in ours {
        match (theirs.get_mut(&key), value) {
            (None, value) => {
                theirs.insert(key, value);
            }
            (Some(Json::Object(t)), Json::Object(o)) => {
                for (k, v) in o {
                    t.entry(k).or_insert(v);
                }
            }
            (Some(_), _) => {}
        }
    }
}

pub fn recover(to: &Path) -> Result<Copied, String> {
    if std::fs::symlink_metadata(to.join(STAGING)).is_err() && std::fs::symlink_metadata(to.join(READY)).is_err() {
        return Ok(Copied::default());
    }
    let _new = Store::new(to).hold_still().map_err(|e| held(e, "the new folder"))?;
    recover_held(to)
}

fn recover_held(to: &Path) -> Result<Copied, String> {
    let staging = to.join(STAGING);
    if std::fs::symlink_metadata(&staging).is_ok() {
        std::fs::remove_dir_all(&staging).map_err(|e| format!("{}: {e}", shown(&staging)))?;
    }
    let mut copied = finish(to)?;
    if !copied.items.is_empty() {
        copied.notes.insert(0, "a copy cut short at its end was finished".to_owned());
    }
    Ok(copied)
}

fn finish(to: &Path) -> Result<Copied, String> {
    let ready = to.join(READY);
    let mut copied = Copied::default();
    if std::fs::symlink_metadata(&ready).is_err() {
        return Ok(copied);
    }
    let known = ITEMS.iter().map(|i| i.name).chain([GAME_DATA, SETTINGS]);
    let entries = std::fs::read_dir(&ready).map_err(|e| format!("{}: {e}", shown(&ready)))?;
    let mut kept = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", shown(&ready)))?;
        let name = entry.file_name();
        let Some(name) = known.clone().find(|k| name == **k) else {
            kept.push(name.to_string_lossy().into_owned());
            continue;
        };
        if name == SETTINGS {
            let ours = ssx_config::settings_file::read_object(&entry.path()).map_err(|e| format!("{e:#}"))?;
            let merged = ssx_config::settings_file::update_object(&to.join(SETTINGS), |theirs| {
                merge_into(theirs, ours);
                Ok(())
            });
            match merged {
                Ok(_) => {
                    std::fs::remove_file(entry.path()).map_err(|e| format!("{}: {e}", shown(&entry.path())))?;
                    copied.items.push(SETTINGS);
                }
                Err(e) => {
                    copied.notes.push(format!("your settings were not merged in: {e}"));
                    kept.push(SETTINGS.to_owned());
                }
            }
            continue;
        }
        match ssx_files::rename_new(&entry.path(), &to.join(name)) {
            Ok(()) => copied.items.push(name),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                copied.notes.push(format!("{name} was not copied in: the new folder has its own"));
                kept.push(name.to_owned());
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    if kept.is_empty() {
        std::fs::remove_dir(&ready).map_err(|e| format!("{}: {e}", shown(&ready)))?;
    } else {
        let names = std::iter::once(to.join(KEPT)).chain((2..=99).map(|n| to.join(format!("{KEPT}-{n}"))));
        match ssx_files::move_aside(&ready, names) {
            Ok(Some(aside)) => {
                let at = aside.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                copied.notes.push(format!("what was not used is kept in {at}: {}", kept.join(", ")));
            }
            Ok(None) => copied.notes.push(format!("what was not used is left in {READY}: {}", kept.join(", "))),
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(copied)
}
