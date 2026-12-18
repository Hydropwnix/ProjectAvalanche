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
    let mark = serde_json::json!({ "format": 1, "first": by.shown() });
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
