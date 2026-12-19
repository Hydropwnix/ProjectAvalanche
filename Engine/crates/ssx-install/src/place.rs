use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use ssx_core::layout::APP_FOLDER;
use ssx_update::disk::{Files, Found as At, Patient, look};
use ssx_update::types::Platform;

use crate::found::{self, Contents, Untouchable, install_above, is_game_data};
use crate::machine::{Drive, FAT32_FILE, FileSystem, Machine, Personal, Volume};
use crate::{GAME_DATA, NAME};

pub const PROGRAM_PATH: usize = "update/stage/".len() + ssx_update::path::MAX_PATH + ".partial-7".len();
// PORT(choice): Windows' limit of 260 units with the text's end, which holds unless a program says it can do more AND
// the player has switched longer paths on for the system (they are off by default), so marking our programs alone would
// not lift it; Linux' 4 096 bytes with the end. On the console nobody chose a folder.
const LONGEST: usize = if cfg!(windows) { 259 } else { 4095 };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Program,
    GameData,
}

#[derive(Clone, Copy, Debug)]
pub struct Asked<'a> {
    pub kind: Kind,
    pub platform: Platform,
    pub bytes: u64,
    pub largest_file: u64,
    pub longest_path: usize,
    pub player_folder: Option<&'a Path>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub folder: PathBuf,
    pub within: bool,
    pub holds: Contents,
    pub warnings: Vec<Warning>,
    pub free: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warning {
    Synced,
    Personal(Personal),
    Memory,
    Removable,
    Plain(FileSystem),
}

impl Warning {
    pub fn is_strong(self) -> bool {
        matches!(self, Self::Synced | Self::Personal(_) | Self::Memory)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    NotWhole,
    BadName(String),
    NoDrive(PathBuf),
    DriveRoot,
    System(PathBuf),
    Network,
    NotAFolder(PathBuf),
    NoPrograms,
    InsideInstall(PathBuf),
    InsidePlayerFolder(PathBuf),
    Taken(PathBuf),
    Untouchable(PathBuf, Untouchable),
    TooLong(usize),
    FileTooLarge,
    NoSpace { needed: u64, free: u64 },
    NotWritable(PathBuf, io::ErrorKind, String),
}

pub fn is_below(path: &Path, folder: &Path) -> bool {
    let same = |a: &OsStr, b: &OsStr| {
        a == b || cfg!(windows) && a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    };
    let mut parts = path.components();
    folder.components().all(|b| parts.next().is_some_and(|a| same(a.as_os_str(), b.as_os_str())))
}

fn is_same(a: &Path, b: &Path) -> bool {
    is_below(a, b) && is_below(b, a)
}

fn refused(at: &Path, e: &io::Error) -> Refusal {
    Refusal::NotWritable(at.to_path_buf(), e.kind(), e.to_string())
}

pub fn judge(path: &Path, asked: &Asked<'_>, machine: &dyn Machine) -> Result<Place, Refusal> {
    by_name(path)?;
    if machine.drive(path) == Drive::Network {
        return Err(Refusal::Network);
    }
    not_the_systems(path, machine)?;
    judge_resolved(path, asked, machine, false)
}

fn not_the_systems(path: &Path, machine: &dyn Machine) -> Result<(), Refusal> {
    let system = machine.system_folders().into_iter().find(|system| is_below(path, system));
    system.map_or(Ok(()), |system| Err(Refusal::System(system)))
}

fn judge_resolved(path: &Path, asked: &Asked<'_>, machine: &dyn Machine, within: bool) -> Result<Place, Refusal> {
    let Resolved { folder, there } = resolved(path)?;
    by_name(&folder)?;
    not_the_systems(&folder, machine)?;
    let volume = machine.volume(&there).map_err(|e| refused(&there, &e))?;
    if volume.drive == Drive::Network {
        return Err(Refusal::Network);
    }
    inside(&folder, asked)?;
    let holds = match holds(&folder, asked)? {
        Contents::Other if within => return Err(Refusal::Taken(folder)),
        Contents::Other => {
            let own = if asked.kind == Kind::Program { NAME } else { GAME_DATA };
            return judge_resolved(&folder.join(own), asked, machine, true);
        }
        holds => holds,
    };
    if asked.kind == Kind::Program && !volume.starts_programs {
        return Err(Refusal::NoPrograms);
    }
    if volume.kind == FileSystem::Fat32 && asked.largest_file > FAT32_FILE {
        return Err(Refusal::FileTooLarge);
    }
    let length = units(folder.as_os_str()) + 1 + asked.longest_path;
    if length > LONGEST {
        return Err(Refusal::TooLong(length - LONGEST));
    }
    let replaced = match &holds {
        Contents::Ours(_) => size(&folder.join(APP_FOLDER)) + size(&folder.join(UPDATE_FOLDER)),
        _ => 0,
    };
    if volume.free.saturating_add(replaced) < asked.bytes {
        return Err(Refusal::NoSpace { needed: asked.bytes, free: volume.free });
    }
    tried(&folder, &holds, machine.files())?;
    let warnings = warnings(&folder, &there, &volume, machine);
    Ok(Place { folder, within, holds, warnings, free: volume.free })
}

pub const UPDATE_FOLDER: &str = "update";

fn by_name(path: &Path) -> Result<(), Refusal> {
    let mut named = false;
    for part in path.components() {
        match part {
            #[cfg(windows)]
            Component::Prefix(prefix) => match prefix.kind() {
                std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_) => {}
                std::path::Prefix::UNC(..) | std::path::Prefix::VerbatimUNC(..) => return Err(Refusal::Network),
                _ => return Err(Refusal::NotWhole),
            },
            #[cfg(not(windows))]
            Component::Prefix(_) => return Err(Refusal::NotWhole),
            Component::RootDir => {}
            Component::CurDir | Component::ParentDir => return Err(Refusal::NotWhole),
            Component::Normal(name) if is_a_name(name) => named = true,
            Component::Normal(name) => return Err(Refusal::BadName(name.to_string_lossy().into_owned())),
        }
    }
    if !path.is_absolute() {
        return Err(Refusal::NotWhole);
    }
    if named { Ok(()) } else { Err(Refusal::DriveRoot) }
}

fn is_a_name(name: &OsStr) -> bool {
    if cfg!(windows) {
        let Some(name) = name.to_str() else { return false };
        let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ').to_ascii_uppercase();
        let port = |port: &str| {
            let mut number = stem.strip_prefix(port).unwrap_or_default().chars();
            matches!((number.next(), number.next()), (Some('0'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}'), None))
        };
        let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$");
        !device
            && !port("COM")
            && !port("LPT")
            && !name.ends_with([' ', '.'])
            && !name.contains(|c: char| c < ' ' || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'))
            && units(name.as_ref()) <= 255
    } else {
        !name.as_encoded_bytes().contains(&0) && name.len() <= 255
    }
}

fn units(text: &OsStr) -> usize {
    #[cfg(windows)]
    return std::os::windows::ffi::OsStrExt::encode_wide(text).count();
    #[cfg(not(windows))]
    text.len()
}

struct Resolved {
    folder: PathBuf,
    there: PathBuf,
}

pub fn resolve(path: &Path) -> Result<PathBuf, Refusal> {
    Ok(resolved(path)?.folder)
}

fn resolved(path: &Path) -> Result<Resolved, Refusal> {
    let (mut missing, mut at) = (Vec::new(), path);
    loop {
        match fs::symlink_metadata(at) {
            Ok(_) => break,
            Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) || leads_round(&e) => {
                let (Some(name), Some(above)) = (at.file_name(), at.parent()) else {
                    return Err(Refusal::NoDrive(at.to_path_buf()));
                };
                missing.push(name);
                at = above;
            }
            Err(e) => return Err(refused(at, &e)),
        }
    }
    let there = fs::canonicalize(at).map(without_mark).map_err(|_| Refusal::NotAFolder(at.to_path_buf()))?;
    if !fs::metadata(&there).map_err(|e| refused(at, &e))?.is_dir() {
        return Err(Refusal::NotAFolder(at.to_path_buf()));
    }
    let folder = missing.into_iter().rev().fold(there.clone(), |at, name| at.join(name));
    Ok(Resolved { folder, there })
}

fn leads_round(e: &io::Error) -> bool {
    #[cfg(unix)]
    const ROUND: i32 = libc::ELOOP;
    #[cfg(not(unix))]
    const ROUND: i32 = 1921;
    e.raw_os_error() == Some(ROUND)
}

pub fn without_mark(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        use std::path::Prefix;
        let mut parts = path.components();
        if let Some(Component::Prefix(prefix)) = parts.next() {
            let plain = match prefix.kind() {
                Prefix::VerbatimDisk(letter) => Some(format!("{}:", char::from(letter)).into()),
                Prefix::VerbatimUNC(server, share) => {
                    let mut plain = std::ffi::OsString::from(r"\\");
                    plain.push(server);
                    plain.push(r"\");
                    plain.push(share);
                    Some(plain)
                }
                _ => None,
            };
            if let Some(mut plain) = plain {
                plain.push(parts.as_path());
                return plain.into();
            }
        }
    }
    path
}

fn inside(folder: &Path, asked: &Asked<'_>) -> Result<(), Refusal> {
    let data_of = |root: &Path| asked.kind == Kind::GameData && is_same(folder, &root.join(GAME_DATA));
    let player = asked.player_folder.map(|dir| resolve(dir).unwrap_or_else(|_| dir.to_path_buf()));
    if let Some(player) = player {
        let itself = asked.kind == Kind::GameData && is_same(folder, &player);
        if data_of(&player) || itself {
            return Ok(());
        }
        if is_below(folder, &player) {
            return Err(Refusal::InsidePlayerFolder(player));
        }
    }
    match install_above(folder, asked.platform) {
        Some(root) if !data_of(&root) => Err(Refusal::InsideInstall(root)),
        _ => Ok(()),
    }
}

fn holds(folder: &Path, asked: &Asked<'_>) -> Result<Contents, Refusal> {
    let program = || match found::contents(folder, asked.platform) {
        Ok(Ok(contents)) => Ok(contents),
        Ok(Err(untouchable)) => Err(Refusal::Untouchable(folder.to_path_buf(), untouchable)),
        Err(e) => Err(refused(folder, &e)),
    };
    match asked.kind {
        Kind::Program => program(),
        Kind::GameData if is_game_data(folder) => Ok(Contents::GameDataOnly),
        Kind::GameData if asked.player_folder.is_some_and(|dir| is_same(folder, dir)) => Ok(Contents::Other),
        Kind::GameData => Ok(match program() {
            Ok(Contents::Empty) => Contents::Empty,
            Ok(_) | Err(Refusal::Untouchable(..)) => Contents::Other,
            Err(why) => return Err(why),
        }),
    }
}

fn size(path: &Path) -> u64 {
    match look(path) {
        Ok(At::File(size)) => size,
        Ok(At::Folder) => fs::read_dir(path).into_iter().flatten().flatten().map(|entry| size(&entry.path())).sum(),
        _ => 0,
    }
}

struct Made(Vec<PathBuf>);

impl Drop for Made {
    fn drop(&mut self) {
        for dir in self.0.iter().rev() {
            let _ = fs::remove_dir(dir);
        }
    }
}

fn tried(folder: &Path, holds: &Contents, files: &dyn Files) -> Result<(), Refusal> {
    let mut made = Made(Vec::new());
    let missing: Vec<&Path> = folder.ancestors().take_while(|dir| matches!(look(dir), Ok(At::Nothing))).collect();
    for dir in missing.into_iter().rev() {
        fs::create_dir(dir).map_err(|e| refused(dir, &e))?;
        made.0.push(dir.to_path_buf());
    }
    let mut dirs = vec![folder.to_path_buf()];
    if matches!(holds, Contents::Ours(_)) {
        let ours = [APP_FOLDER, UPDATE_FOLDER].map(|name| folder.join(name));
        dirs.extend(ours.into_iter().filter(|dir| matches!(look(dir), Ok(At::Folder))));
    }
    dirs.iter().try_for_each(|dir| tried_in(dir, files).map_err(|e| refused(dir, &e)))
}

const TRIAL: &[u8] = b"a trial of this folder";

fn tried_in(dir: &Path, files: &dyn Files) -> io::Result<()> {
    let disk = Patient { files, pause: Duration::from_millis(20) };
    let usable = |path: &PathBuf| match look(path) {
        Ok(At::Nothing) => true,
        Ok(At::File(_)) => {
            matches!(ssx_update::disk::bytes(path, TRIAL.len() as u64), Ok(Some(found)) if found == TRIAL)
        }
        _ => false,
    };
    let mut free = (0..100).map(|n| dir.join(format!(".avalanche-trial-{n}"))).filter(usable);
    let (Some(first), Some(second)) = (free.next(), free.next()) else {
        return Err(io::ErrorKind::AlreadyExists.into());
    };
    let done = disk
        .run(|files| files.remove(&second))
        .and_then(|()| disk.run(|files| files.write(&first, TRIAL)))
        .and_then(|()| disk.run(|files| files.move_new(&first, &second)));
    let gone = disk.run(|files| files.remove(&second)).and(disk.run(|files| files.remove(&first)));
    done.and(gone)
}

fn warnings(folder: &Path, there: &Path, volume: &Volume, machine: &dyn Machine) -> Vec<Warning> {
    let mut warnings = Vec::new();
    if machine.synced(there) {
        warnings.push(Warning::Synced);
    }
    let personal = machine.personal_folders().into_iter().find(|(_, dir)| is_below(folder, dir));
    warnings.extend(personal.map(|(what, _)| Warning::Personal(what)));
    match volume.drive {
        Drive::Memory => warnings.push(Warning::Memory),
        Drive::Removable => warnings.push(Warning::Removable),
        Drive::Fixed | Drive::Network => {}
    }
    if volume.kind != FileSystem::Other {
        warnings.push(Warning::Plain(volume.kind));
    }
    warnings
}

#[cfg(test)]
pub(crate) mod tests;
