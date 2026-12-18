use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ssx_core::layout::Layout;
use ssx_update::disk::{Folder, Found, Patient, Real, look};
use ssx_update::error::Error;
use ssx_update::journal::Change;
use ssx_update::lock::Lock;
use ssx_update::swap::{Recovered, Work};
use ssx_update::types::Platform;

use super::{Config, Installed, trust, words};

pub const HELPER: &str = "--finish-update";
const SAID: &str = "said.txt";
const MAX_SAID: u64 = 4096;
const PATIENCE: Duration = Duration::from_secs(60);

fn folder() -> Option<Folder> {
    let layout = Layout::this().as_ref().ok()?;
    Some(Folder::new(layout.root(), Platform::this()?))
}

pub fn at_start() {
    if !trust::IN_USE || crate::update::managed_by_recomplauncher() {
        return;
    }
    let Some(folder) = folder() else { return };
    if matches!(look(&folder.update()), Ok(Found::Nothing)) {
        return;
    }
    let done = Lock::take(&folder).and_then(|_lock| {
        let disk = Patient::new(&Real);
        let recovered = Work { folder: &folder, disk }.recover()?;
        let helper = folder.helper().join(folder.platform().launcher());
        disk.run(|files| files.remove(&helper))?;
        Ok(recovered)
    });
    match done {
        Ok(Recovered::Nothing) => {}
        Ok(Recovered::Undone) => ssx_core::eprintln!("update: an interrupted update was undone"),
        Ok(Recovered::Finished(note)) => {
            ssx_core::eprintln!(
                "update: an interrupted update was finished{}",
                note.map(|n| format!("; {n}")).unwrap_or_default()
            );
        }
        Ok(Recovered::SetAside) => {
            ssx_core::eprintln!("update: the folder was written by another program since an interrupted update");
        }
        Err(Error::Busy) => {}
        Err(why) => ssx_core::eprintln!("update: {why}"),
    }
}

pub fn half_done() -> bool {
    trust::IN_USE && folder().is_some_and(|folder| !matches!(look(&folder.journal()), Ok(Found::Nothing)))
}

pub(super) fn install(config: &Config, change: &Change) -> Result<Installed, Error> {
    let lock = Lock::take(&config.folder)?;
    let web = super::Web::new(config.trust.addresses).map_err(Error::Refused)?;
    let files = files();
    let updater = config.updater(&web, files);
    updater.back_up(change, &config.player)?;
    if cfg!(windows) && change.launcher.is_some() {
        drop(lock);
        spawn_helper(&config.folder)?;
        return Ok(Installed::ByHelper);
    }
    if let Some(note) = updater.perform(&lock, change)? {
        ssx_core::eprintln!("update: {note}");
    }
    Ok(if change.launcher.is_some() { Installed::Restart } else { Installed::Here })
}

fn files() -> &'static dyn ssx_update::disk::Files {
    #[cfg(ssx_update_test_server)]
    return super::test_run::files();
    #[cfg(not(ssx_update_test_server))]
    &Real
}

fn launcher(folder: &Folder) -> std::process::Command {
    let mut launcher = std::process::Command::new(folder.launcher());
    launcher.current_dir(folder.root());
    #[cfg(ssx_update_test_server)]
    super::test_run::started_again(&mut launcher);
    launcher
}

pub fn restart() -> String {
    let Some(folder) = folder() else { return "the launcher's own folder cannot be found".into() };
    let mut again = launcher(&folder);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        format!("the new launcher could not be started: {}", again.exec())
    }
    #[cfg(not(unix))]
    match again.spawn() {
        Ok(_) => std::process::exit(0),
        Err(e) => format!("the new launcher could not be started: {e}"),
    }
}

fn spawn_helper(folder: &Folder) -> Result<(), Error> {
    let disk = Patient::new(&Real);
    let helper = folder.helper().join(folder.platform().launcher());
    disk.run(|files| files.make_folder(&folder.helper()))?;
    disk.run(|files| files.remove(&helper))?;
    disk.run(|files| files.copy_new(&folder.launcher(), &helper))?;
    let mut helper = std::process::Command::new(helper);
    helper.arg(HELPER).arg(std::process::id().to_string()).current_dir(folder.root());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        helper.creation_flags(CREATE_NO_WINDOW);
    }
    helper.spawn()?;
    Ok(())
}

pub fn helper(words: &[String]) -> i32 {
    const REFUSED: i32 = 2;
    let ([process], Ok(me), Some(platform)) = (words, std::env::current_exe(), Platform::this()) else {
        return REFUSED;
    };
    let (Ok(process), Some(root)) = (process.parse::<u32>(), root_of(&me)) else { return REFUSED };
    let folder = Folder::new(&root, platform);
    wait_for_exit(process);
    let done = (|| {
        let lock = wait_for_lock(&folder)?;
        let work = Work { folder: &folder, disk: Patient::new(files()) };
        let change = work.staged_change().ok_or_else(|| Error::Changed("the prepared update".into()))?;
        let note = work.perform(&change)?;
        drop(lock);
        Ok::<_, Error>(note)
    })();
    if let Err(why) = &done {
        let _ = std::fs::write(folder.helper().join(SAID), why.to_string());
    }
    let started = launcher(&folder).spawn();
    i32::from(done.is_err() || started.is_err())
}

fn root_of(me: &Path) -> Option<PathBuf> {
    let helper = me.parent()?;
    let update = helper.parent()?;
    (helper.file_name()? == "helper" && update.file_name()? == "update")
        .then(|| update.parent().map(Path::to_path_buf))?
}

fn wait_for_lock(folder: &Folder) -> Result<Lock, Error> {
    let began = Instant::now();
    loop {
        match Lock::take(folder) {
            Err(Error::Busy) if began.elapsed() < PATIENCE => std::thread::sleep(Duration::from_millis(200)),
            taken => return taken,
        }
    }
}

#[cfg(windows)]
fn wait_for_exit(process: u32) {
    crate::update::install::wait_for_exit(process);
}

#[cfg(not(windows))]
fn wait_for_exit(_: u32) {}

pub fn said_by_the_helper() -> Option<words::Told> {
    use std::io::Read as _;
    if !trust::IN_USE {
        return None;
    }
    let path = folder()?.helper().join(SAID);
    let file = ssx_files::open_plain(&path).ok()??;
    let mut text = Vec::new();
    file.take(MAX_SAID).read_to_end(&mut text).ok()?;
    let _ = std::fs::remove_file(&path);
    Some(words::by_the_helper(&String::from_utf8_lossy(&text)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helper_works_in_its_own_place_alone() {
        let at = |path: &str| root_of(Path::new(path));
        assert_eq!(at("/games/pa/update/helper/project-avalanche"), Some("/games/pa".into()));
        for other in ["/games/pa/project-avalanche", "/games/update/pa/project-avalanche", "/update/helper", "/x"] {
            assert_eq!(at(other), None, "{other}");
        }
        assert_eq!(helper(&["1".into()]), 2);
        for words in [vec![], vec!["x".to_owned()], vec!["1".to_owned(), "2".to_owned()]] {
            assert_eq!(helper(&words), 2);
        }
    }
}
