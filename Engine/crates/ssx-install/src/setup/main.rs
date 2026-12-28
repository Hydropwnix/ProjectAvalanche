mod said;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use ssx_install::found::{Contents, contents};
use ssx_install::install;
use ssx_install::machine::{self, Real};
use ssx_install::place::{self, Asked, Kind, Place, Refusal};
use ssx_install::{links, note, rights};
use ssx_update::disk::{Folder, Real as Disk};
use ssx_update::types::Platform;

use said::Said;

fn main() -> ExitCode {
    let words: Vec<OsString> = std::env::args_os().skip(1).collect();
    let said = match run(&words) {
        Ok(said) => said,
        Err(why) => {
            ssx_core::eprintln!("avalanche-setup: {why}");
            return ExitCode::from(2);
        }
    };
    let mut out = std::io::stdout().lock();
    match out.write_all(said.text().as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

#[derive(Default)]
struct Words {
    folder: Option<PathBuf>,
    bytes: Option<u64>,
    largest: Option<u64>,
    parts: Option<BTreeMap<String, bool>>,
    wait: Duration,
    accept: bool,
}

const LONGEST_WAIT: u64 = 600;

impl Words {
    fn read(words: &[OsString]) -> Result<Self, String> {
        let mut read = Self::default();
        let mut words = words.iter();
        while let Some(word) = words.next() {
            if word == "--accept-warnings" {
                read.accept = true;
                continue;
            }
            let value = words.next().ok_or_else(|| format!("{} without a value", word.display()))?;
            let text = || value.to_str().ok_or_else(|| format!("{} is no text", value.display()));
            let number = || text()?.parse::<u64>().map_err(|_| format!("{} is no number", value.display()));
            match word.to_str() {
                Some("--folder") => read.folder = Some(PathBuf::from(value)),
                Some("--bytes") => read.bytes = Some(number()?),
                Some("--largest") => read.largest = Some(number()?),
                Some("--wait") => read.wait = Duration::from_secs(number()?.min(LONGEST_WAIT)),
                Some("--parts") => read.parts = Some(parts(text()?)?),
                _ => return Err(format!("no such word: {}", word.display())),
            }
        }
        Ok(read)
    }

    fn folder(&self) -> Result<&Path, String> {
        self.folder.as_deref().ok_or_else(|| "--folder is missing".to_owned())
    }
}

fn parts(text: &str) -> Result<BTreeMap<String, bool>, String> {
    let part = |part: &str| {
        let (id, wanted) = part.split_once('=')?;
        let plain = !id.is_empty() && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        let wanted = match wanted {
            "on" => true,
            "off" => false,
            _ => return None,
        };
        plain.then(|| (id.to_owned(), wanted))
    };
    text.split(',').map(|p| part(p).ok_or_else(|| format!("no part: {p}"))).collect()
}

fn run(words: &[OsString]) -> Result<Said, String> {
    let (command, rest) = words.split_first().ok_or("a command is missing")?;
    let words = Words::read(rest)?;
    let platform = Platform::this().ok_or("not a system with packages")?;
    match command.to_str() {
        Some("judge") => Ok(match judge(&words, platform)? {
            Ok(place) => Said::place(&place).links(links_wanted(&place)),
            Err(refusal) => Said::refusal(&refusal),
        }),
        Some("find") => Ok(Said::found(&find(platform))),
        Some("prepare") => {
            let parts = words.parts.as_ref().ok_or("--parts is missing")?;
            let place = match judge(&words, platform)? {
                Ok(place) => place,
                Err(refusal) => return Ok(Said::refusal(&refusal)),
            };
            let new = !matches!(place.holds, Contents::Ours(_));
            if new && !words.accept && place.warnings.iter().any(|warning| warning.is_strong()) {
                return Ok(Said::warned(&place));
            }
            Ok(prepare(&place, platform, parts, words.wait))
        }
        Some("launcher") => Ok(Said::done(install::place_launcher(&Folder::new(words.folder()?, platform), &Disk))),
        Some("finish") => Ok(Said::done(install::finish(&Folder::new(words.folder()?, platform), &Disk))),
        Some("leave") => Ok(Said::done(install::leave(&Folder::new(words.folder()?, platform), &Disk))),
        Some("undo") => Ok(Said::done(install::undo(&Folder::new(words.folder()?, platform), &Disk))),
        _ => Err(format!("no such command: {}", command.display())),
    }
}

fn judge(words: &Words, platform: Platform) -> Result<Result<Place, Refusal>, String> {
    let player_folder = machine::player_folder();
    let asked = Asked {
        kind: Kind::Program,
        platform,
        bytes: words.bytes.ok_or("--bytes is missing")?,
        largest_file: words.largest.ok_or("--largest is missing")?,
        longest_path: place::PROGRAM_PATH,
        player_folder: player_folder.as_deref(),
    };
    Ok(place::judge(words.folder()?, &asked, &Real))
}

fn links_wanted(place: &Place) -> bool {
    let player_folder = match &place.holds {
        Contents::Ours(ours) if ours.portable => Some(place.folder.join("PortableData")),
        _ => machine::player_folder(),
    };
    player_folder.is_none_or(|folder| links::wanted(&folder))
}

fn prepare(place: &Place, platform: Platform, parts: &BTreeMap<String, bool>, wait: Duration) -> Said {
    let prepared = match install::prepare(place, platform, parts, &Disk, wait) {
        Ok(prepared) => prepared,
        Err(stop) => return Said::stop(&stop),
    };
    let own = if prepared.new { rights::own(&place.folder) } else { Ok(false) };
    Said::prepared(&place.folder, prepared, own)
}

fn find(platform: Platform) -> Vec<PathBuf> {
    let noted = machine::player_folder().and_then(|dir| note::read(&dir));
    let mut found: Vec<PathBuf> = Vec::new();
    for folder in machine::link_handler_folder().into_iter().chain(noted) {
        let Ok(folder) = place::resolve(&folder) else { continue };
        let usable = matches!(contents(&folder, platform), Ok(Ok(Contents::Ours(ours))) if !ours.portable);
        if usable && !found.contains(&folder) {
            found.push(folder);
        }
    }
    found
}
