use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ssx_core::install::RECOMPLAUNCHER_FOLDER;
use ssx_core::layout::{APP_FOLDER, GAME, file_name};
use ssx_update::disk::{Folder, Found as At, look};
use ssx_update::record::{Install, PRODUCT, SETUP, Stored};
use ssx_update::types::Platform;

use crate::GAME_DATA;

const PORTABLE: &str = "portable.txt";
const DATA_MARKER: &str = "setup.json";
const MAX_DATA_MARKER: u64 = 64 << 10;

pub const PARTS: [(&str, &str); 2] = [("server", "avalanche-server"), ("tools", "ssx-assets")];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Contents {
    Empty,
    GameDataOnly,
    Ours(Ours),
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ours {
    pub layout: Layout,
    pub install: Option<Install>,
    pub flat_files: bool,
    pub flat_parts: Vec<&'static str>,
    pub portable: bool,
}

impl Ours {
    pub fn has(&self, id: &str) -> bool {
        let said = self.install.as_ref().and_then(|install| install.part(id));
        said.unwrap_or_else(|| self.flat_parts.contains(&id))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    App,
    Flat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Untouchable {
    RecompLauncher,
    OtherSystem,
    Newer,
}

pub fn contents(folder: &Path, platform: Platform) -> io::Result<Result<Contents, Untouchable>> {
    let mut names = match fs::read_dir(folder) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Ok(Contents::Empty)),
        names => names?,
    };
    let Some(first) = names.next().transpose()? else { return Ok(Ok(Contents::Empty)) };
    match ours(folder, platform)? {
        Ok(Some(ours)) => return Ok(Ok(Contents::Ours(ours))),
        Ok(None) => {}
        Err(untouchable) => return Ok(Err(untouchable)),
    }
    let alone = first.file_name() == GAME_DATA && names.next().is_none();
    Ok(Ok(if alone && is_game_data(&folder.join(GAME_DATA)) { Contents::GameDataOnly } else { Contents::Other }))
}

fn ours(folder: &Path, platform: Platform) -> io::Result<Result<Option<Ours>, Untouchable>> {
    let here = Folder::new(folder, platform);
    let file = |path: &Path| Ok::<_, io::Error>(matches!(look(path)?, At::File(_)));
    let install = match Install::load(&here.install()) {
        Ok(Stored::Here(install)) if install.is_ours() => Some(install),
        Ok(_) => None,
        Err(e) if e.kind() == io::ErrorKind::Unsupported => {
            return Ok(if later_is_ours(&here.install()) { Err(Untouchable::Newer) } else { Ok(None) });
        }
        Err(e) => return Err(e),
    };
    let game = file_name(GAME);
    let flat = file(&here.launcher())? && file(&folder.join(&game))?;
    let app = file(&here.launcher())? && file(&folder.join(APP_FOLDER).join(&game))?;
    if look(&folder.join(RECOMPLAUNCHER_FOLDER))? != At::Nothing && (install.is_some() || flat || app) {
        return Ok(Err(Untouchable::RecompLauncher));
    }
    if install.as_ref().is_some_and(|i| i.platform() != Some(platform)) {
        return Ok(Err(Untouchable::OtherSystem));
    }
    let layout = if app || install.is_some() && !flat {
        Layout::App
    } else if !flat {
        return Ok(Ok(None));
    } else if look(&folder.join(APP_FOLDER))? == At::Nothing {
        Layout::Flat
    } else if install.as_ref().is_some_and(|i| i.how() == Some(SETUP)) || look(&here.journal())? != At::Nothing {
        Layout::App
    } else {
        return Ok(Ok(None));
    };
    let portable = look(&folder.join(PORTABLE))? != At::Nothing;
    let mut flat_parts = Vec::new();
    for (id, program) in PARTS.into_iter().filter(|_| flat) {
        if file(&folder.join(file_name(program)))? {
            flat_parts.push(id);
        }
    }
    Ok(Ok(Some(Ours { layout, install, flat_files: flat, flat_parts, portable })))
}

fn later_is_ours(path: &Path) -> bool {
    let object = small_json(path, MAX_DATA_MARKER);
    object.is_some_and(|o| o.get("product").and_then(serde_json::Value::as_str) == Some(PRODUCT))
}

pub fn is_game_data(dir: &Path) -> bool {
    if !matches!(look(dir), Ok(At::Folder)) {
        return false;
    }
    let marker = small_json(&dir.join(DATA_MARKER), MAX_DATA_MARKER);
    marker.is_some_and(|m| {
        m.get("format").is_some_and(|f| f.is_u64()) && m.get("finished").is_some_and(|f| f.is_object())
    })
}

fn small_json(path: &Path, limit: u64) -> Option<serde_json::Value> {
    serde_json::from_slice(&ssx_update::disk::bytes(path, limit).ok()??).ok()
}

pub fn install_above(path: &Path, platform: Platform) -> Option<PathBuf> {
    let above = path.ancestors().skip(1);
    above.filter(|dir| !matches!(ours(dir, platform), Ok(Ok(None)) | Err(_))).map(Path::to_path_buf).next()
}
