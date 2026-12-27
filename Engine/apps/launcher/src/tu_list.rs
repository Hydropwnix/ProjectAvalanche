use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::egui;
use ssx_assets::content::title_update::{self, InstallTuError, TuInstallReport, TuSet};

use crate::app::Launcher;
use crate::dlc_list::Confirm;
use crate::jobs::Background;

impl Launcher {
    pub fn refresh_tu(&mut self, ctx: &egui::Context) {
        let big = self.data_ready.then(|| self.settings.big_root());
        self.tu.refresh(ctx, self.tu_root.clone(), big);
    }

    pub fn tu_places(&self) -> crate::tu_download::Places {
        crate::tu_download::Places {
            dlc_root: self.dlc_root.clone(),
            tu_root: self.tu_root.clone(),
            big_root: self.data_ready.then(|| self.settings.big_root()),
        }
    }

    pub fn tu_needed(&self) -> bool {
        self.data_ready && self.tu.has_3_02() == Some(false)
    }

    pub fn download_tu(&mut self, ctx: &egui::Context) {
        let places = self.tu_places();
        self.tu.start_download(ctx, places);
    }

    pub fn cancel_tu_download(&self) {
        if let Some(download) = &self.tu.download {
            download.cancel();
        }
    }

    pub fn install_tu_from(&mut self, ctx: &egui::Context, folder: bool) {
        if self.tu.download.is_some() || self.tu.install.is_some() {
            return;
        }
        let dialog = rfd::FileDialog::new();
        let picked = match folder {
            true => dialog.set_title("Install title update 3.02 from a folder").pick_folder(),
            false => dialog.set_title("Install title update 3.02: tu00000002_00000000 or a .zip").pick_file(),
        };
        let Some(path) = picked else { return };
        self.tu.download_failed = None;
        let big = self.data_ready.then(|| self.settings.big_root());
        self.tu.start_install(ctx, self.dlc_root.clone(), big, path, true);
    }

    pub fn tu_blocker(&self) -> Option<&'static str> {
        match self.tu.has_3_02() {
            Some(true) => None,
            Some(false) => Some(crate::tu_words::NOT_STARTED),
            None => Some(crate::tu_words::NOT_READ_YET),
        }
    }
}

pub struct Snapshot {
    pub set: TuSet,
    pub seconds: f64,
}

pub enum InstallEnd {
    Done(TuInstallReport),
    Exists { source: PathBuf, folder: String, name: String },
    Failed(String),
}

#[derive(Default)]
pub struct TuPage {
    pub snapshot: Option<Snapshot>,
    job: Option<Background<Snapshot>>,
    stale: bool,
    pub install: Option<Background<InstallEnd>>,
    pub confirm: Option<Confirm>,
    pub message: Option<(bool, String)>,
    base: Option<(PathBuf, Option<PathBuf>)>,
    pub download: Option<crate::tu_download::Download>,
    pub download_failed: Option<crate::tu_download::Failure>,
}

fn snapshot(tu_root: PathBuf, big_root: Option<PathBuf>) -> Snapshot {
    let start = Instant::now();
    let header = big_root.as_deref().and_then(title_update::retail_header);
    let set = TuSet::load(&tu_root, header.as_deref());
    Snapshot { set, seconds: start.elapsed().as_secs_f64() }
}

impl TuPage {
    pub fn root(app_dir: &Path) -> PathBuf {
        crate::dlc_list::DlcPage::root(app_dir).join("Title Updates")
    }

    pub fn busy(&self) -> bool {
        self.job.is_some() || self.install.is_some() || self.download.is_some()
    }

    pub fn reading(&self) -> bool {
        self.job.is_some()
    }

    pub fn has_3_02(&self) -> Option<bool> {
        self.snapshot.as_ref().map(|s| title_update::require_3_02(&s.set).is_ok())
    }

    pub fn start_download(&mut self, ctx: &egui::Context, places: crate::tu_download::Places) {
        if self.download.is_some() || self.install.is_some() {
            return;
        }
        (self.message, self.download_failed) = (None, None);
        match crate::tu_download::Download::start(ctx, places) {
            Ok(download) => self.download = Some(download),
            Err(failure) => self.download_failed = Some(failure),
        }
    }

    fn switch_on_3_02(&mut self) -> bool {
        let Some(snapshot) = &self.snapshot else { return false };
        let off = snapshot
            .set
            .entries
            .iter()
            .find(|e| e.target_version == title_update::REQUIRED_VERSION && e.ready && !e.enabled)
            .map(|e| e.folder.clone());
        match off {
            Some(folder) if title_update::require_3_02(&snapshot.set).is_err() => self.set_enabled(&folder, true),
            _ => false,
        }
    }

    pub fn refresh(&mut self, ctx: &egui::Context, tu_root: PathBuf, big_root: Option<PathBuf>) {
        self.base = Some((tu_root.clone(), big_root.clone()));
        if self.job.is_some() {
            self.stale = true;
            return;
        }
        self.job = Some(Background::spawn(ctx, move || snapshot(tu_root, big_root)));
    }

    pub fn needs_refresh(&self, tu_root: &Path, big_root: &Option<PathBuf>) -> bool {
        self.base.as_ref().is_none_or(|(r, b)| r != tu_root || b != big_root)
    }

    pub fn poll(&mut self) -> bool {
        let mut due = false;
        if let Some(s) = self.job.as_ref().and_then(Background::take) {
            self.snapshot = Some(s);
            self.job = None;
            due = std::mem::take(&mut self.stale);
            due |= self.switch_on_3_02();
        }
        if let Some(end) = self.download.as_ref().and_then(crate::tu_download::Download::take) {
            self.download = None;
            due = true;
            match end {
                Ok(report) => self.message = Some((true, report.lines().join("\n"))),
                Err(failure) => self.download_failed = Some(failure),
            }
        }
        if let Some(end) = self.install.as_ref().and_then(Background::take) {
            self.install = None;
            due = true;
            match end {
                InstallEnd::Done(report) => self.message = Some((true, report.lines().join("\n"))),
                InstallEnd::Exists { source, folder, name } => {
                    self.confirm = Some(Confirm::Replace { source, folder, name });
                }
                InstallEnd::Failed(e) => self.message = Some((false, e)),
            }
        }
        due
    }

    pub fn set_enabled(&mut self, folder: &str, on: bool) -> bool {
        let Some(snapshot) = &self.snapshot else { return false };
        match snapshot.set.set_enabled(folder, on) {
            Ok(()) => true,
            Err(e) => {
                self.message = Some((false, format!("tu.toml not written: {e}")));
                false
            }
        }
    }

    pub fn remove(&mut self, tu_root: &Path, folder: &str, permanently: bool) -> bool {
        let path = tu_root.join(folder);
        let done = if permanently {
            std::fs::remove_dir_all(&path).map_err(|e| e.to_string())
        } else {
            crate::system_trash::delete(&path)
        };
        match done {
            Ok(()) => {
                let how = if permanently { "deleted" } else { "moved to the trash" };
                self.message = Some((true, format!("{folder}: {how}")));
                self.forget(folder)
            }
            Err(why) if !permanently => {
                self.confirm = Some(Confirm::Delete { folder: folder.to_string(), why });
                false
            }
            Err(e) => {
                self.message = Some((false, format!("{folder}: not deleted: {e}")));
                false
            }
        }
    }

    pub fn forget(&mut self, folder: &str) -> bool {
        let Some(snapshot) = &self.snapshot else { return false };
        match snapshot.set.forget(folder) {
            Ok(()) => true,
            Err(e) => {
                self.message = Some((false, format!("tu.toml not written: {e}")));
                false
            }
        }
    }

    pub fn start_install(
        &mut self,
        ctx: &egui::Context,
        dlc_root: PathBuf,
        big_root: Option<PathBuf>,
        source: PathBuf,
        replace: bool,
    ) {
        self.message = None;
        let Some(big_root) = big_root else {
            self.message = Some((
                false,
                "the game data must be set up first (it holds the retail XEX the header patch decodes against)".into(),
            ));
            return;
        };
        self.install = Some(Background::spawn(ctx, move || {
            let again = source.clone();
            let header = title_update::retail_header(&big_root);
            match title_update::install(&source, &dlc_root, header.as_deref(), replace) {
                Ok(report) => InstallEnd::Done(report),
                Err(InstallTuError::Exists(exists)) => {
                    InstallEnd::Exists { source: again, folder: exists.folder, name: exists.display }
                }
                Err(e) => InstallEnd::Failed(format!("{e}")),
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use ssx_assets::content::title_update::{BuildDate, EnabledUpdate, TuEntry, TuList};

    use super::*;

    fn entry(folder: &str, target_version: u32, enabled: bool) -> TuEntry {
        TuEntry {
            folder: folder.into(),
            root: PathBuf::from(folder),
            name: String::new(),
            enabled,
            target_version,
            id: [0; 32],
            identity: None,
            build_date: BuildDate::NotInHeader,
            has_patch: target_version == 0x0302,
            members: 1,
            bytes: 1,
            ready: true,
        }
    }

    #[test]
    fn an_installed_3_02_left_off_is_switched_on() {
        let root = std::env::temp_dir().join(format!("ssx-tu-switch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let listed = |folder: &str, enabled| EnabledUpdate { folder: folder.into(), name: String::new(), enabled };
        TuList { entries: vec![listed("tu_one", true), listed("tu_three", false)] }.write(&root).unwrap();
        let set = TuSet {
            root: root.clone(),
            entries: vec![entry("tu_one", 0x0102, true), entry("tu_three", 0x0302, false)],
            applied: Some(0),
            ..TuSet::default()
        };
        let mut page = TuPage { snapshot: Some(Snapshot { set, seconds: 0.0 }), ..TuPage::default() };
        assert_eq!(page.has_3_02(), Some(false));
        assert!(page.switch_on_3_02(), "tu.toml written");
        let list = TuList::read(&root).unwrap().unwrap();
        let on: Vec<_> = list.entries.iter().map(|e| (e.folder.as_str(), e.enabled)).collect();
        assert_eq!(on, [("tu_one", true), ("tu_three", true)]);
        let set = &mut page.snapshot.as_mut().unwrap().set;
        (set.entries[1].enabled, set.applied) = (true, Some(1));
        assert_eq!(page.has_3_02(), Some(true));
        assert!(!page.switch_on_3_02());
        assert_eq!(TuPage::default().has_3_02(), None, "not read yet");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
