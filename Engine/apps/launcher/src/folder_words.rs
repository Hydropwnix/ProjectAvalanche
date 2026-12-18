use ssx_install::found::Untouchable;
use ssx_install::machine::{FileSystem, Personal};
use ssx_install::place::{Kind, Refusal, Warning};

fn what(kind: Kind) -> &'static str {
    match kind {
        Kind::Program => "the program",
        Kind::GameData => "the game data",
    }
}

const MB: u64 = 1_000_000;

pub fn refusal(refusal: &Refusal, kind: Kind) -> String {
    let example = if cfg!(windows) { r"D:\Games" } else { "/home/you/Games" };
    match refusal {
        Refusal::NotWhole => format!("Please enter the whole path with its drive, for example {example}."),
        Refusal::BadName(name) => format!("No folder can be called \"{name}\" on this system."),
        Refusal::NoDrive(path) => format!("The drive {} is not there.", path.display()),
        Refusal::DriveRoot => {
            format!("Please choose a folder on the drive, not the drive itself. For example {example}.")
        }
        Refusal::System(path) => {
            format!("Please choose a folder outside of {}. Only an administrator may write there.", path.display())
        }
        Refusal::Network => "This folder is on another computer. Please choose one on a drive of this PC.".into(),
        Refusal::NotAFolder(path) => format!("{} is not a folder, or a link that leads nowhere.", path.display()),
        Refusal::NoPrograms => "No programs may be started from this folder (the drive is mounted noexec).".into(),
        Refusal::InsideInstall(path) => {
            format!("The folder {} is an installed Project Avalanche. Please choose one outside of it.", path.display())
        }
        Refusal::InsidePlayerFolder(path) => format!(
            "Project Avalanche keeps your saves and settings in {}. Please choose another folder for {}.",
            path.display(),
            what(kind)
        ),
        Refusal::Taken(path) => {
            format!("There are already other files in {}. Please choose another folder.", path.display())
        }
        Refusal::Untouchable(path, Untouchable::RecompLauncher) => format!(
            "RecompLauncher has installed Project Avalanche in {} and takes care of it. Please choose another folder.",
            path.display()
        ),
        Refusal::Untouchable(path, Untouchable::OtherSystem) => format!(
            "In {} is Project Avalanche for another operating system. Please choose another folder.",
            path.display()
        ),
        Refusal::Untouchable(path, Untouchable::Newer) => format!(
            "In {} is a later version of Project Avalanche than this one knows. Please use the newest version.",
            path.display()
        ),
        Refusal::TooLong(by) => {
            format!("The path of this folder is too long by {by} characters. Please choose a shorter one.")
        }
        Refusal::FileTooLarge => {
            "This drive is formatted with FAT32, which cannot hold files of 4 GB and more. Please \
             choose another drive."
                .into()
        }
        Refusal::NoSpace { needed, free } => format!(
            "There is not enough free space on this drive: {} MB are needed, {} MB are free.",
            needed.div_ceil(MB),
            free / MB
        ),
        Refusal::NotWritable(path, _, why) => format!(
            "Nothing can be written to {} without administrator rights, or another program prevents it. The system \
             says: {why}",
            path.display()
        ),
    }
}

pub fn warning(warning: Warning) -> &'static str {
    match warning {
        Warning::Synced => {
            "OneDrive or another cloud service keeps a copy of this folder. It would upload every \
             change, and can lock files or bring back old ones while the game runs."
        }
        Warning::Personal(Personal::Desktop) => "This folder is on your desktop.",
        Warning::Personal(Personal::Documents) => "This folder is in your documents.",
        Warning::Memory => "This drive is in memory: everything on it is gone after a restart.",
        Warning::Removable => "This drive can be unplugged. The game only starts while it is connected.",
        Warning::Plain(FileSystem::Fat32) => {
            "This drive is formatted with FAT32: it is slower, and files can be damaged when it is unplugged too early."
        }
        Warning::Plain(_) => "This drive is formatted with exFAT: files can be damaged when it is unplugged too early.",
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn every_answer_is_said() {
        let at = PathBuf::from(if cfg!(windows) { r"C:\Spiele\Übung" } else { "/spiele/Übung" });
        let refusals = [
            Refusal::NotWhole,
            Refusal::BadName("CON".into()),
            Refusal::NoDrive(at.clone()),
            Refusal::DriveRoot,
            Refusal::System(at.clone()),
            Refusal::Network,
            Refusal::NotAFolder(at.clone()),
            Refusal::NoPrograms,
            Refusal::InsideInstall(at.clone()),
            Refusal::InsidePlayerFolder(at.clone()),
            Refusal::Taken(at.clone()),
            Refusal::Untouchable(at.clone(), Untouchable::RecompLauncher),
            Refusal::Untouchable(at.clone(), Untouchable::OtherSystem),
            Refusal::Untouchable(at.clone(), Untouchable::Newer),
            Refusal::TooLong(7),
            Refusal::FileTooLarge,
            Refusal::NoSpace { needed: 4_744_531_892, free: 1_000_000_000 },
            Refusal::NotWritable(at.clone(), std::io::ErrorKind::PermissionDenied, "denied".into()),
        ];
        for refused in &refusals {
            for kind in [Kind::Program, Kind::GameData] {
                let words = refusal(refused, kind);
                assert!(words.ends_with('.') || words.ends_with("denied"), "{words}");
            }
        }
        assert!(refusal(&Refusal::Taken(at.clone()), Kind::GameData).contains(&*at.to_string_lossy()));
        assert!(refusal(&refusals[16], Kind::GameData).contains("4745 MB are needed, 1000 MB are free"));
        let warnings = [Warning::Synced, Warning::Memory, Warning::Removable, Warning::Plain(FileSystem::ExFat)];
        assert!(warnings.into_iter().all(|w| !warning(w).is_empty()));
    }
}
