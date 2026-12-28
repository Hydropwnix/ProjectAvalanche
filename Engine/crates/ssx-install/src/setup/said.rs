use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};

use ssx_install::found::{Contents, Layout, PARTS, Untouchable};
use ssx_install::install::{Prepared, Stop};
use ssx_install::machine::{FileSystem, Personal};
use ssx_install::place::{Place, Refusal, Warning};

pub struct Said(String);

impl Said {
    fn new(answer: &str) -> Self {
        Self(format!("answer={answer}\n"))
    }

    fn line(mut self, name: &str, value: impl std::fmt::Display) -> Self {
        let value = value.to_string().replace(|c: char| c.is_control(), " ");
        let _ = writeln!(self.0, "{name}={value}");
        self
    }

    pub fn text(&self) -> &str {
        &self.0
    }

    pub fn place(place: &Place) -> Self {
        Self::new("ok").with(place)
    }

    pub fn links(self, on: bool) -> Self {
        self.line("links", if on { "on" } else { "off" })
    }

    pub fn warned(place: &Place) -> Self {
        Self::new("refused").line("reason", "warned").with(place)
    }

    fn with(self, place: &Place) -> Self {
        let mut said = self
            .line("folder", place.folder.display())
            .line("within", u8::from(place.within))
            .line("free", place.free)
            .line("holds", holds_id(&place.holds));
        if let Contents::Ours(ours) = &place.holds {
            said = said.line("portable", u8::from(ours.portable));
            for (part, _) in PARTS {
                said = said.line(part, if ours.has(part) { "on" } else { "off" });
            }
        }
        for warning in &place.warnings {
            said = said.line(if warning.is_strong() { "strong" } else { "mild" }, warning_id(*warning));
        }
        said
    }

    pub fn refusal(refusal: &Refusal) -> Self {
        let said = Self::new("refused").line("reason", refusal_id(refusal));
        match refusal {
            Refusal::BadName(name) => said.line("what", name),
            Refusal::NoDrive(path)
            | Refusal::System(path)
            | Refusal::NotAFolder(path)
            | Refusal::InsideInstall(path)
            | Refusal::InsidePlayerFolder(path)
            | Refusal::Taken(path)
            | Refusal::Untouchable(path, _) => said.line("what", path.display()),
            Refusal::TooLong(by) => said.line("what", by),
            Refusal::NoSpace { needed, free } => said.line("needed", needed).line("free", free),
            Refusal::NotWritable(path, _, why) => said.line("what", path.display()).line("system", why),
            Refusal::NotWhole | Refusal::DriveRoot | Refusal::Network | Refusal::NoPrograms | Refusal::FileTooLarge => {
                said
            }
        }
    }

    pub fn stop(stop: &Stop) -> Self {
        let said = Self::new("refused").line("reason", stop_id(stop));
        match stop {
            Stop::Running(programs) => said.line("what", programs.join(", ")),
            Stop::Busy => said,
            Stop::Disk(path, _, why) => said.line("what", path.display()).line("system", why),
        }
    }

    pub fn prepared(folder: &Path, prepared: Prepared, rights: io::Result<bool>) -> Self {
        Self::new("ok")
            .line("folder", folder.display())
            .line("new", u8::from(prepared.new))
            .line("flat", u8::from(prepared.flat))
            .line("portable", u8::from(prepared.portable))
            .line("rights", rights.map_or_else(|e| e.to_string(), |own| if own { "own" } else { "kept" }.to_owned()))
    }

    pub fn found(folders: &[PathBuf]) -> Self {
        folders.iter().fold(Self::new("ok"), |said, folder| said.line("folder", folder.display()))
    }

    pub fn done(done: Result<(), Stop>) -> Self {
        done.map_or_else(|stop| Self::stop(&stop), |()| Self::new("ok"))
    }
}

fn holds_id(holds: &Contents) -> &'static str {
    match holds {
        Contents::Empty | Contents::Other => "nothing",
        Contents::GameDataOnly => "game_data",
        Contents::Ours(ours) if ours.layout == Layout::Flat => "flat",
        Contents::Ours(_) => "install",
    }
}

fn warning_id(warning: Warning) -> &'static str {
    match warning {
        Warning::Synced => "synced",
        Warning::Personal(Personal::Desktop) => "desktop",
        Warning::Personal(Personal::Documents) => "documents",
        Warning::Memory => "memory",
        Warning::Removable => "removable",
        Warning::Plain(FileSystem::Fat32) => "fat32",
        Warning::Plain(_) => "exfat",
    }
}

fn refusal_id(refusal: &Refusal) -> &'static str {
    match refusal {
        Refusal::NotWhole => "not_whole",
        Refusal::BadName(_) => "bad_name",
        Refusal::NoDrive(_) => "no_drive",
        Refusal::DriveRoot => "drive_root",
        Refusal::System(_) => "system",
        Refusal::Network => "network",
        Refusal::NotAFolder(_) => "not_a_folder",
        Refusal::NoPrograms => "no_programs",
        Refusal::InsideInstall(_) => "inside_install",
        Refusal::InsidePlayerFolder(_) => "inside_player_folder",
        Refusal::Taken(_) => "taken",
        Refusal::Untouchable(_, Untouchable::RecompLauncher) => "recomplauncher",
        Refusal::Untouchable(_, Untouchable::OtherSystem) => "other_system",
        Refusal::Untouchable(_, Untouchable::Newer) => "newer",
        Refusal::TooLong(_) => "too_long",
        Refusal::FileTooLarge => "file_too_large",
        Refusal::NoSpace { .. } => "no_space",
        Refusal::NotWritable(..) => "not_writable",
    }
}

fn stop_id(stop: &Stop) -> &'static str {
    match stop {
        Stop::Running(_) => "running",
        Stop::Busy => "busy",
        Stop::Disk(..) => "disk",
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
