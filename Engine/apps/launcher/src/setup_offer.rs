use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ssx_assets::app_folder::{AppFolder, Source};
use ssx_update::disk::Folder;
use ssx_update::pointer::Setup;
use ssx_update::record::{Install, SETUP};
use ssx_update::types::Platform;

use crate::jobs::Background;
use crate::update::{Asset, Progress, current_version, download, github};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Here,
    Elsewhere,
}

#[derive(Default)]
pub enum SetupOffer {
    #[default]
    Hidden,
    Asked,
    Fetching {
        how: How,
        progress: Arc<Mutex<Progress>>,
        job: Background<Result<PathBuf, String>>,
    },
    Failed(String),
}

pub fn wanted(folder: &AppFolder, root: &Path, left: bool, seen: Option<&Path>) -> bool {
    cfg!(windows)
        && asks(folder.source, folder.recomplauncher, ssx_core::build::this().number(), left)
        && came_by_0_4(root, seen)
        && !by_setup(root)
        && !ssx_install::listed::is_listed(&ssx_install::listed::key(), root)
}

// PORT(choice): asked once, of a published build in the system's per-user folder, whose install folder came by the
// updater of 0.4.x and was not made by Setup; the answer "Leave as it is" is kept in the settings. A console game was
// installed by its dashboard.
pub(crate) fn asks(source: Source, recomplauncher: bool, number: Option<u16>, left: bool) -> bool {
    source == Source::System && !recomplauncher && number.is_some() && !left
}

fn came_by_0_4(root: &Path, seen: Option<&Path>) -> bool {
    let Some(platform) = Platform::this() else { return false };
    let none = matches!(std::fs::symlink_metadata(Folder::new(root, platform).install()), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
    none || seen == Some(root)
}

pub(crate) fn by_setup(root: &Path) -> bool {
    let Some(platform) = Platform::this() else { return false };
    let read = Install::load(&Folder::new(root, platform).install());
    read.ok().and_then(|stored| stored.here()).is_some_and(|install| install.is_ours() && install.how() == Some(SETUP))
}

pub fn words(how: How, root: &Path) -> Vec<String> {
    let folder = root.display().to_string();
    match how {
        How::Here => ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/START"]
            .map(str::to_owned)
            .into_iter()
            .chain([format!("/DIR={folder}")])
            .collect(),
        How::Elsewhere => vec![format!("/LEAVE={folder}")],
    }
}

impl SetupOffer {
    pub fn at_start(left: bool, seen: Option<&Path>) -> (Self, Option<PathBuf>) {
        let (Ok(folder), Ok(layout)) = (ssx_assets::app_folder::checked(), ssx_core::layout::Layout::this()) else {
            return (SetupOffer::Hidden, None);
        };
        let root = layout.root();
        if !wanted(folder, root, left, seen) {
            return (SetupOffer::Hidden, None);
        }
        (SetupOffer::Asked, (seen != Some(root)).then(|| root.to_path_buf()))
    }

    pub fn start(&mut self, ctx: &eframe::egui::Context, how: How) {
        let progress = Arc::new(Mutex::new(Progress { fraction: 0.0, detail: "Asking GitHub for Setup…".into() }));
        let (p, c) = (progress.clone(), ctx.clone());
        let job = Background::spawn(ctx, move || fetch(&p, &c));
        *self = SetupOffer::Fetching { how, progress, job };
    }

    pub fn poll(&mut self, root: &Path) -> bool {
        let SetupOffer::Fetching { how, job, .. } = self else { return false };
        let Some(done) = job.take() else { return false };
        let started = done.and_then(|setup| {
            std::process::Command::new(&setup)
                .args(words(*how, root))
                .spawn()
                .map(drop)
                .map_err(|e| format!("Setup did not start: {e}"))
        });
        match started {
            Ok(()) => true,
            Err(e) => {
                *self = SetupOffer::Failed(e);
                false
            }
        }
    }

    pub fn progress(&self) -> Option<Progress> {
        match self {
            SetupOffer::Fetching { progress, .. } => progress.lock().ok().map(|p| p.clone()),
            _ => None,
        }
    }
}

fn fetch(progress: &Arc<Mutex<Progress>>, ctx: &eframe::egui::Context) -> Result<PathBuf, String> {
    let release = github::setup_of(&current_version())?;
    let (size, sha256) = if crate::updater::IN_USE {
        signed(crate::updater::signed_setup()?, &release.asset)?
    } else {
        (release.asset.size, release.asset.sha256)
    };
    let dir = fresh_temp()?;
    let wanted = download::Wanted {
        url: &release.asset.url,
        size,
        sha256,
        cap: github::MAX_ARCHIVE,
        dir: &dir,
        file: github::SETUP_ASSET,
    };
    download::fetch_checked(&download::Github, wanted, progress, ctx).inspect_err(|_| {
        let _ = std::fs::remove_dir(&dir);
    })
}

fn signed(setup: Setup, asset: &Asset) -> Result<(u64, [u8; 32]), String> {
    if (asset.size, asset.sha256) != (setup.size, setup.sha256.0) {
        return Err("GitHub's Setup is another file than the one this build's signed pointer names.".into());
    }
    Ok((setup.size, setup.sha256.0))
}

fn fresh_temp() -> Result<PathBuf, String> {
    let base = std::env::temp_dir();
    for n in 0..1000u32 {
        let dir = base.join(format!("project-avalanche-setup-{n}"));
        match crate::update::private_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("no folder for Setup in {}: {e}", base.display())),
        }
    }
    Err(format!("no folder for Setup in {}: too many", base.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asked_of_a_published_build_in_the_players_folder_until_it_is_left() {
        assert!(asks(Source::System, false, Some(216), false));
        assert!(!asks(Source::System, false, None, false), "a local build");
        assert!(!asks(Source::System, false, Some(216), true), "left as it is");
        assert!(!asks(Source::System, true, Some(216), false), "RecompLauncher's");
        for source in [Source::Home, Source::Portable, Source::RecompLauncherEnv, Source::RecompLauncherFolder] {
            assert!(!asks(source, false, Some(216), false), "{source:?}");
        }
    }

    #[test]
    fn a_folder_setup_made_is_not_asked_about() {
        let root = std::env::temp_dir().join(format!("pa-setup-offer-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let install = Folder::new(&root, Platform::this().unwrap()).install();
        assert!(!by_setup(&root), "no install.json: a folder of 0.4.x");
        for (text, by) in [
            (r#"{"format":1,"product":"project-avalanche","platform":"windows-x64","how":"setup","parts":{}}"#, true),
            (
                r#"{"format":1,"product":"project-avalanche","platform":"windows-x64","how":"portable","parts":{}}"#,
                false,
            ),
            (r#"{"format":1,"product":"another","platform":"windows-x64","how":"setup","parts":{}}"#, false),
            ("not json", false),
        ] {
            std::fs::write(&install, text).unwrap();
            assert_eq!(by_setup(&root), by, "{text}");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn only_a_folder_of_0_4_is_asked_about() {
        let root = std::env::temp_dir().join(format!("pa-setup-offer-0.4-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let install = Folder::new(&root, Platform::this().unwrap()).install();
        assert!(came_by_0_4(&root, None), "no install.json");
        std::fs::write(
            &install,
            r#"{"format":1,"product":"project-avalanche","platform":"windows-x64","how":"portable"}"#,
        )
        .unwrap();
        assert!(!came_by_0_4(&root, None), "the archive of 0.5");
        assert!(came_by_0_4(&root, Some(&root)), "seen without one before the new updater gave it one");
        assert!(!came_by_0_4(&root, Some(&root.join("other"))), "another folder seen");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn setup_gets_the_folder_whole() {
        let root = Path::new(r"C:\Spiele\Übung 雪");
        let here = words(How::Here, root);
        assert_eq!(here.last().unwrap(), r"/DIR=C:\Spiele\Übung 雪");
        assert!(here.iter().any(|w| w == "/VERYSILENT") && here.iter().any(|w| w == "/START"));
        assert_eq!(words(How::Elsewhere, root), [r"/LEAVE=C:\Spiele\Übung 雪"]);
    }

    #[test]
    fn setup_is_the_file_the_signed_pointer_names() {
        use ssx_update::types::Hash;
        let setup = Setup { sha256: Hash::of(b"Setup 217"), size: 9 };
        let asset =
            |size, sha256| Asset { name: github::SETUP_ASSET.into(), url: "https://github.com/x".into(), size, sha256 };
        assert_eq!(signed(setup, &asset(9, setup.sha256.0)), Ok((9, setup.sha256.0)));
        for other in [asset(9, Hash::of(b"Setup 666").0), asset(10, setup.sha256.0)] {
            assert!(signed(setup, &other).unwrap_err().contains("another file"));
        }
    }
}
