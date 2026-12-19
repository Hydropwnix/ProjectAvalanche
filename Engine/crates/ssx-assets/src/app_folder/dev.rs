use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::{AppFolder, AppFolderError, folder_or_missing};
#[cfg(feature = "pipeline")]
use super::{Problem, backup::Build, copy_in};

pub const FOLDER: &str = "Dev";
pub const MARK: &str = "dev-copy.json";

static ON: OnceLock<bool> = OnceLock::new();

// PORT(choice): a published dev build (`0.6.0-dev` with a build number) has its own copy as soon as the updater with the
// channels is in use: a player can change to it and back, and nothing it wrote in a newer form is in the way. A
// developer's local build keeps the folder it always had. The console had one build.
pub(super) fn on() -> bool {
    let build = ssx_core::build::this();
    *ON.get_or_init(|| ssx_core::build::NEW_UPDATER && is_dev(ssx_core::build::VERSION, build.number()))
}

pub fn is_dev(version: &str, number: Option<u16>) -> bool {
    version.ends_with("-dev") && number.is_some()
}

pub fn as_with_the_new_updater() {
    let _ = ON.set(is_dev(ssx_core::build::VERSION, ssx_core::build::this().number()));
}

pub fn of(app: &Path) -> PathBuf {
    if is_copy(app) { app.to_path_buf() } else { app.join(FOLDER) }
}

pub fn is_copy(app: &Path) -> bool {
    std::fs::symlink_metadata(app.join(MARK)).is_ok_and(|m| m.is_file())
}

pub(super) fn resolve(mut folder: AppFolder) -> Result<AppFolder, AppFolderError> {
    let path = of(&folder.path);
    if path != folder.path && !folder.recomplauncher {
        folder_or_missing(&path, folder.source)?;
        folder.dev_copy_of = Some(std::mem::replace(&mut folder.path, path));
    }
    Ok(folder)
}

#[cfg(feature = "pipeline")]
pub fn offer(app: &Path) -> Option<copy_in::Offer> {
    let to = of(app);
    if is_copy(&to) {
        return None;
    }
    let from = app.to_path_buf();
    Some(copy_in::items_of(&from).into_offer(from, to))
}

#[cfg(feature = "pipeline")]
pub fn make(app: &Path, by: &Build, progress: &dyn Fn(copy_in::Progress)) -> Result<(), String> {
    let Some(offer) = offer(app) else { return Ok(()) };
    ssx_files::create_dir_all(&offer.to).map_err(|e| e.to_string())?;
    copy_in::recover(&offer.to)?;
    if !copy_in::has_player_data(&offer.to) {
        let data = offer.game_data.is_some().then_some(copy_in::GameDataChoice::UseWhereItIs);
        copy_in::copy(&offer, data, &std::sync::atomic::AtomicBool::new(false), progress)?;
    }
    super::backup::signed_by(&offer.to, by)?;
    let mark = serde_json::json!({ "format": 1, "first": by.shown(), "filled": FILLED });
    let bytes = serde_json::to_vec_pretty(&mark).map_err(|e| e.to_string())?;
    ssx_files::replace(&offer.to.join(MARK), &bytes, &ssx_files::Options::new()).map_err(|e| e.to_string())
}

#[cfg(feature = "pipeline")]
pub(super) fn ensure(folder: &AppFolder) -> Result<(), AppFolderError> {
    let Some(app) = &folder.dev_copy_of else { return Ok(()) };
    make(app, &Build::this(), &|_| {}).map_err(|why| AppFolderError {
        source: folder.source,
        path: Some(folder.path.clone()),
        problem: Problem::NoDevCopy(why),
    })
}

pub const FILLED: u64 = 1;
#[cfg(feature = "pipeline")]
pub const LATER_ITEMS: [&str; 3] =
    [crate::content::mods::ENABLED_FILE, ssx_content::user::FOLDER, ssx_content::succession::APP_PENDING_FILE];
pub const FILL_STAGING: &str = ".fill-in";
const MAX_MARK_BYTES: u64 = 64 << 10;

fn mark_of(copy: &Path) -> Option<serde_json::Map<String, serde_json::Value>> {
    use std::io::Read as _;
    let file = ssx_files::open_plain(&copy.join(MARK)).ok()??;
    let mut bytes = Vec::new();
    file.take(MAX_MARK_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_MARK_BYTES {
        return None;
    }
    match serde_json::from_slice(&bytes).ok()? {
        serde_json::Value::Object(map) => Some(map),
        _ => None,
    }
}

pub fn filled(copy: &Path) -> bool {
    mark_of(copy).and_then(|m| m.get("filled")?.as_u64()).is_some_and(|v| v >= FILLED)
}

pub fn mark_filled(copy: &Path) -> Result<(), String> {
    let mut mark = mark_of(copy).unwrap_or_else(|| serde_json::Map::from_iter([("format".to_owned(), 1.into())]));
    mark.insert("filled".to_owned(), FILLED.into());
    let bytes = serde_json::to_vec_pretty(&serde_json::Value::Object(mark)).map_err(|e| e.to_string())?;
    ssx_files::replace(&copy.join(MARK), &bytes, &ssx_files::Options::new()).map_err(|e| format!("{MARK}: {e}"))
}

#[cfg(feature = "pipeline")]
pub fn fill_in(app: &Path, copy: &Path) -> Result<(Vec<&'static str>, Vec<String>), String> {
    use crate::profiles::Store;
    let _copy = Store::new(copy).hold_still().map_err(|e| format!("the dev copy: {e}"))?;
    let _app = Store::new(app).hold_still().map_err(|e| format!("the player's folder: {e}"))?;
    let staging = copy.join(FILL_STAGING);
    match std::fs::remove_dir_all(&staging) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{FILL_STAGING}: {e}")),
        _ => {}
    }
    let (mut filled, mut notes) = (Vec::new(), Vec::new());
    for name in LATER_ITEMS {
        let (src, dst) = (app.join(name), copy.join(name));
        if std::fs::symlink_metadata(&dst).is_ok() || std::fs::symlink_metadata(&src).is_err() {
            continue;
        }
        let checked = match name {
            crate::content::mods::ENABLED_FILE => crate::content::mods::EnabledList::read(app).map(|_| ()),
            ssx_content::succession::APP_PENDING_FILE => ssx_content::succession::read_pending(&src).map(|_| ()),
            _ => Ok(()),
        };
        if let Err(why) = checked {
            notes.push(format!("{name} is not carried over: {why}"));
            continue;
        }
        let entries = copy_in::walk(&src)?;
        ssx_files::create_dir_all(&staging).map_err(|e| format!("{FILL_STAGING}: {e}"))?;
        copy_in::copy_entries(app, &staging, &entries, &std::sync::atomic::AtomicBool::new(false), &mut |_| {})?;
        ssx_files::sync_tree(&staging).map_err(|e| format!("{FILL_STAGING}: {e}"))?;
        ssx_files::rename_new(&staging.join(name), &dst).map_err(|e| format!("{name}: {e}"))?;
        filled.push(name);
    }
    match std::fs::remove_dir_all(&staging) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => notes.push(format!("{FILL_STAGING}: {e}")),
        _ => {}
    }
    Ok((filled, notes))
}
