use std::ffi::OsString;
use std::path::{Path, PathBuf};

use ssx_assets::app_folder::{self, owned};
use ssx_assets::profiles::{self, Store};
use ssx_core::layout::Layout;
use ssx_core::output::{Keep, Stream};
use ssx_install::{note, place};
use ssx_update::disk::{Files, Patient, Real};

use crate::link_handler::{DISCORD_JOIN, GAME_LINKS, Handler, Status};
use crate::{data_folder, exit};

const INFO: &str = "--uninstall-info";
const RUN: &str = "--uninstall";
const DELETE_DATA: &str = "--delete-game-data";
const DELETE_PLAYER: &str = "--delete-player-files";
const LINKS: &str = "--link-handler";

pub const LEFT: i32 = 64;
pub const LEFT_LINKS: i32 = 1;
pub const LEFT_DATA: i32 = 2;
pub const LEFT_PLAYER: i32 = 4;

// PORT(choice): Setup's uninstaller (Inno Setup, frozen with an install) asks the installed launcher in these words,
// which never change: the launcher knows the files of every later version, the uninstaller only fixed names. Exit
// codes 0, and 64 + 1 links, + 2 game data, + 4 player's files left; anything else counts as "did not run". The
// console's games were removed by its dashboard.
pub fn answer(words: &[OsString]) -> Option<i32> {
    let words: Vec<&str> = words.iter().map(|word| word.to_str().unwrap_or_default()).collect();
    let code = match *words.as_slice() {
        [INFO] => info(),
        [LINKS, "on"] => links(true),
        [LINKS, "off"] => links(false),
        [RUN, ref also @ ..] if also.iter().all(|word| [DELETE_DATA, DELETE_PLAYER].contains(word)) => {
            run(also.contains(&DELETE_DATA), also.contains(&DELETE_PLAYER))
        }
        [INFO | RUN | LINKS, ..] => {
            ssx_core::eprintln!("error: {}: not used like this", words[0]);
            exit::REFUSED
        }
        _ => return None,
    };
    Some(code)
}

fn player_folder() -> Result<PathBuf, i32> {
    match app_folder::resolved() {
        Ok(folder) => Ok(folder.dev_copy_of.clone().unwrap_or_else(|| folder.path.clone())),
        Err(e) => {
            ssx_core::eprintln!("error: {e}");
            Err(exit::APP_FOLDER)
        }
    }
}

fn info() -> i32 {
    let app = match player_folder() {
        Ok(app) => app,
        Err(code) => return code,
    };
    match ssx_core::output::line(Stream::Out, Keep::Always, said(&app).into_bytes()) {
        Ok(()) => 0,
        Err(e) => {
            ssx_core::eprintln!("error: the answer was not given: {e}");
            1
        }
    }
}

fn said(app: &Path) -> String {
    let shown = |path: &Path| place::without_mark(path.to_path_buf()).display().to_string().replace(['\n', '\r'], "?");
    let real = std::fs::canonicalize(app).unwrap_or_else(|_| app.to_path_buf());
    let bytes: u64 = owned::deletable(&real, &[note::FILE]).iter().map(|path| data_folder::bytes_below(path)).sum();
    let mut said = format!("answer=1\nplayer_folder={}\nplayer_bytes={bytes}\n", shown(&real));
    let data = data_folder::of_app(app);
    if !data.is_empty() {
        let folders: Vec<_> = data.iter().map(|found| shown(&found.folder)).collect();
        let bytes: u64 = data.iter().map(|found| found.bytes).sum();
        said += &format!("game_data={}\ngame_data_bytes={bytes}\n", folders.join("; "));
    }
    said
}

fn links(on: bool) -> i32 {
    let done = if on {
        let this = std::env::current_exe().map_err(|e| format!("the launcher's own path: {e}"));
        this.and_then(|this| GAME_LINKS.take_for(&this))
    } else {
        off(&GAME_LINKS)
    };
    let kept = match player_folder() {
        Ok(app) => keep_choice(&app, on),
        Err(_) => Err("the choice was not kept".to_owned()),
    };
    said_all([done, kept])
}

fn keep_choice(app: &Path, on: bool) -> Result<String, String> {
    if ssx_install::links::wanted(app) == on {
        return Ok("the choice stands".to_owned());
    }
    let put = |m: &mut serde_json::Map<String, serde_json::Value>| {
        m.insert(ssx_install::links::MEMBER.to_owned(), on.into());
        Ok(())
    };
    let written = ssx_config::settings_file::update_object(&app.join("settings.json"), put);
    written.map(|_| "the choice kept".to_owned()).map_err(|e| e.to_string())
}

fn off(links: &Handler) -> Result<String, String> {
    match links.status() {
        Status::Ours => links.unregister(),
        Status::Unavailable(why) => Err(why),
        Status::None | Status::Other(_) | Status::Copy(_) => Ok("nothing to remove".to_owned()),
    }
}

fn said_all<const N: usize>(done: [Result<String, String>; N]) -> i32 {
    let mut code = 0;
    for done in done {
        match done {
            Ok(done) => ssx_core::eprintln!("{done}"),
            Err(why) => {
                ssx_core::eprintln!("error: {why}");
                code = 1;
            }
        }
    }
    code
}

fn run(delete_data: bool, delete_player: bool) -> i32 {
    let mut left = 0;
    if said_all([off(&GAME_LINKS), off(&DISCORD_JOIN)]) != 0 {
        left += LEFT_LINKS;
    }
    match player_folder() {
        Ok(app) => {
            let root = Layout::this().as_ref().ok().map(|layout| layout.root().to_path_buf());
            left += files(&app, root.as_deref(), delete_data, delete_player, &Real);
        }
        Err(_) => {
            left += if delete_data { LEFT_DATA } else { 0 } + if delete_player { LEFT_PLAYER } else { 0 };
        }
    }
    if left == 0 { 0 } else { LEFT + left }
}

fn files(app: &Path, root: Option<&Path>, data: bool, player: bool, files: &dyn Files) -> i32 {
    let mut left = 0;
    if data {
        for found in data_folder::of_app(app) {
            if let Err(why) = data_folder::delete(&found.named, files) {
                ssx_core::eprintln!("error: the game data in {}: {why}", found.folder.display());
                left |= LEFT_DATA;
            }
        }
    }
    if root.is_some() && note::read(app).as_deref() == root {
        let _ = Patient::new(files).run(|files| files.remove(&app.join(note::FILE)));
    }
    if player && let Err(why) = delete_player(app, files) {
        ssx_core::eprintln!("error: {why}");
        left |= LEFT_PLAYER;
    }
    left
}

fn delete_player(app: &Path, files: &dyn Files) -> Result<(), String> {
    let Ok(real) = std::fs::canonicalize(app) else { return Ok(()) };
    for app in [real.clone(), app_folder::dev::of(&real)] {
        if app.join(profiles::PROFILES_DIR).is_dir() {
            drop(Store::new(&app).hold_still().map_err(|e| format!("the profiles in {}: {e}", app.display()))?);
        }
    }
    let disk = Patient::new(files);
    for path in owned::deletable(&real, &[note::FILE]) {
        disk.remove_tree(&path).map_err(|e| e.to_string())?;
    }
    let copy = real.join(app_folder::dev::FOLDER);
    if std::fs::symlink_metadata(&copy).is_ok_and(|meta| meta.is_dir()) {
        disk.run(|files| files.remove_folder(&copy)).map_err(|e| e.to_string())?;
    }
    data_folder::leave_folder(app, &real, files).map_err(|e| e.to_string())
}

pub fn remove_this(delete_data: bool, delete_player: bool) -> Result<Vec<String>, String> {
    let layout = Layout::this().as_ref().map_err(|e| format!("The launcher's own folder cannot be found: {e}."))?;
    let platform = ssx_update::types::Platform::this().ok_or("No version is published for this system.")?;
    let folder = ssx_update::disk::Folder::new(layout.root(), platform);
    // PORT(choice): 5 s for the install's other programs to end (a game just closed lets go of its file), then the
    // player is asked to close them; Linux' uninstall from the launcher, which the console did not have.
    let wait = std::time::Duration::from_secs(5);
    let runs = ssx_install::install::running_but(&folder, &Real, wait, Some(&folder.launcher()));
    if !runs.is_empty() {
        return Err(format!("Please close {} first.", runs.join(", ")));
    }
    let mut stayed = Vec::new();
    if said_all([off(&GAME_LINKS), off(&DISCORD_JOIN)]) != 0 {
        stayed.push("Links still open with this launcher.".to_owned());
    }
    match player_folder() {
        Ok(app) => {
            let data = !data_folder::of_app(&app).is_empty();
            let left = files(&app, Some(layout.root()), delete_data, delete_player, &Real);
            if data && !delete_data {
                stayed.push("The game data stay where they are.".to_owned());
            }
            if !delete_player {
                stayed.push(format!("Your saves, settings and mods stay in {}.", app.display()));
            }
            if left & LEFT_DATA != 0 {
                stayed.push("Some of the game data stayed where they are.".to_owned());
            }
            if left & LEFT_PLAYER != 0 {
                stayed.push(format!("Some of your files stayed in {}.", app.display()));
            }
        }
        Err(_) if delete_data || delete_player => stayed.push("Your files' folder could not be read.".to_owned()),
        Err(_) => {}
    }
    if let Some(menu) = crate::menu_entry::Places::this() {
        crate::menu_entry::remove(&menu, &folder.launcher(), &Real)?;
    }
    ssx_install::install::remove_own(&folder, &Real).map_err(|stop| crate::install_offer::stopped(&stop))?;
    Ok(stayed)
}

#[derive(Clone, Debug)]
pub struct Shown {
    pub player_folder: PathBuf,
    pub player_bytes: u64,
    pub data: Vec<(PathBuf, u64)>,
}

pub fn shown() -> Result<Shown, String> {
    let app = player_folder().map_err(|_| "Your files' folder could not be read.".to_owned())?;
    let real = std::fs::canonicalize(&app).unwrap_or_else(|_| app.clone());
    let player_bytes = owned::deletable(&real, &[note::FILE]).iter().map(|path| data_folder::bytes_below(path)).sum();
    let data = data_folder::of_app(&app).into_iter().map(|found| (found.folder, found.bytes)).collect();
    Ok(Shown { player_folder: real, player_bytes, data })
}

#[cfg(test)]
mod tests;
