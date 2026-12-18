use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use eframe::egui;
use ssx_install::machine::Real as ThisPc;
use ssx_install::place::{self, Asked, Kind, Place, Refusal};
use ssx_update::disk::Real;
use ssx_update::types::Platform;

use crate::app::Launcher;
use crate::data_folder::bytes_below;
use crate::data_folder::moving::{self, DISC_BYTES, Journal, LARGEST_FILE, LONGEST_PATH, Moved, Now, Plan, Planned};
use crate::jobs::Background;

enum Picked {
    Setup(Result<Place, Refusal>),
    Located(Result<PathBuf, String>),
    Move(Result<Plan, moving::Why>),
}

pub struct Moving {
    pub cancel: Arc<AtomicBool>,
    pub now: Arc<Mutex<Now>>,
    job: Background<Result<Moved, String>>,
}

#[derive(Default)]
pub struct DataPlace {
    pub verdict: Option<(PathBuf, Result<Place, Refusal>)>,
    judging: Option<(PathBuf, Background<Result<Place, Refusal>>)>,
    picking: Option<Background<Picked>>,
    pub warned: Option<Place>,
    pub planned: Option<Planned>,
    pub found: Option<PathBuf>,
    pub moving: Option<Moving>,
    pub pending: Option<Result<Journal, String>>,
    pub message: Option<(bool, String)>,
}

impl DataPlace {
    pub fn busy(&self) -> bool {
        self.picking.is_some() || self.moving.is_some()
    }
}

fn asked_for_setup<'a>(folder: &Path, player: &'a Path) -> Option<Asked<'a>> {
    Some(Asked {
        kind: Kind::GameData,
        platform: Platform::this()?,
        bytes: DISC_BYTES.saturating_sub(bytes_below(folder)),
        largest_file: LARGEST_FILE,
        longest_path: LONGEST_PATH,
        player_folder: Some(player),
    })
}

fn judge_for_setup(folder: &Path, player: &Path) -> Result<Place, Refusal> {
    let asked = asked_for_setup(folder, player).ok_or(Refusal::NotWhole)?;
    place::judge(folder, &asked, &ThisPc)
}

// PORT(choice): the player picks where the unpacked game data go: in his own folder (the default, as before 0.5),
// beside the game (<install>/GameData, only in a release build installed by Setup or unpacked from its archive), or a
// folder of his choice, each judged by the same folder rules as the program's folder. The console read its disc.
pub fn beside_the_game() -> Option<PathBuf> {
    if crate::update::managed_by_recomplauncher() || !crate::update::install::release_build() {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let root = ssx_install::found::install_above(&exe, Platform::this()?)?;
    Some(root.join(ssx_install::GAME_DATA))
}

fn locate(picked: &Path) -> Result<PathBuf, String> {
    for folder in [picked.to_path_buf(), picked.join(ssx_install::GAME_DATA)] {
        if ssx_assets::folder::state(&folder).playable() {
            return Ok(std::fs::canonicalize(&folder).map(place::without_mark).unwrap_or(folder));
        }
    }
    Err(format!("{}: no game data that the game can play are in this folder.", picked.display()))
}

impl Launcher {
    fn player_folder(&self) -> PathBuf {
        moving::base(&self.app_dir)
    }

    pub fn judge_data_folder(&mut self, ctx: &egui::Context) {
        let folder = self.settings.game_data();
        let judged = self.data_place.verdict.as_ref().is_some_and(|(at, _)| *at == folder);
        let judging = self.data_place.judging.as_ref().is_some_and(|(at, _)| *at == folder);
        if !judged && !judging {
            let (at, player) = (folder.clone(), self.player_folder());
            let job = Background::spawn(ctx, move || judge_for_setup(&at, &player));
            self.data_place.judging = Some((folder, job));
        }
    }

    pub fn pick_data_dir(&mut self, ctx: &egui::Context) {
        let start = self.settings.game_data();
        let dialog = rfd::FileDialog::new().set_title("Folder for the game data (about 4.7 GB)");
        let dialog = match start.parent().filter(|p| p.is_dir()) {
            Some(p) => dialog.set_directory(p),
            None => dialog,
        };
        if let Some(dir) = dialog.pick_folder() {
            self.judge_picked_for_setup(ctx, dir);
        }
    }

    pub fn judge_picked_for_setup(&mut self, ctx: &egui::Context, dir: PathBuf) {
        let player = self.player_folder();
        self.data_place.message = None;
        self.data_place.picking = Some(Background::spawn(ctx, move || Picked::Setup(judge_for_setup(&dir, &player))));
    }

    pub fn locate_data_dir(&mut self, ctx: &egui::Context) {
        if let Some(dir) = rfd::FileDialog::new().set_title("Where are your game data now?").pick_folder() {
            self.data_place.message = None;
            self.data_place.picking = Some(Background::spawn(ctx, move || Picked::Located(locate(&dir))));
        }
    }

    pub fn move_data_dir(&mut self, ctx: &egui::Context) {
        let Some(dir) = rfd::FileDialog::new().set_title("Move the game data to which folder?").pick_folder() else {
            return;
        };
        let (app, from) = (self.app_dir.clone(), self.settings.game_data());
        self.data_place.message = None;
        self.data_place.picking =
            Some(Background::spawn(ctx, move || Picked::Move(moving::plan(&app, &from, &dir, &ThisPc))));
    }

    pub fn use_data_folder(&mut self, folder: PathBuf) {
        let default = ssx_assets::setup::default_data_dir();
        let same = |a: &Path, b: &Path| place::is_below(a, b) && place::is_below(b, a);
        let default = std::fs::canonicalize(&default).map(place::without_mark).unwrap_or(default);
        self.settings.game_data = (!same(&folder, &default)).then_some(folder);
        self.data_place.warned = None;
        self.data_changed();
    }

    pub fn start_move(&mut self, ctx: &egui::Context, planned: Option<Planned>) {
        let (cancel, now) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(Now::default())));
        let (stop, shown, app, repaint) = (cancel.clone(), now.clone(), self.app_dir.clone(), ctx.clone());
        let job = Background::spawn(ctx, move || {
            let mut told = |step: &Now| {
                if let Ok(mut now) = shown.lock() {
                    *now = step.clone();
                }
                repaint.request_repaint();
            };
            match planned {
                Some(planned) => moving::start(&app, &planned, &Real, &stop, &mut told),
                None => moving::go_on(&app, &Real, &stop, &mut told),
            }
        });
        self.data_place.planned = None;
        self.data_place.message = None;
        self.data_place.moving = Some(Moving { cancel, now, job });
    }

    pub fn undo_move(&mut self) {
        self.data_place.message = Some(match moving::undo(&self.app_dir, &Real) {
            Ok(()) => (true, "The move was undone: the game data are where they were.".into()),
            Err(why) => (false, why),
        });
        self.data_place.pending = moving::pending(&self.app_dir).transpose();
    }

    pub fn forget_move(&mut self) {
        if let Err(why) = moving::forget(&self.app_dir, &Real) {
            self.data_place.message = Some((false, why));
        }
        self.data_place.pending = moving::pending(&self.app_dir).transpose();
    }

    pub fn take_up_move(&mut self, ctx: &egui::Context) {
        self.data_place.pending = moving::pending(&self.app_dir).transpose();
        if let Some(Ok(journal)) = &self.data_place.pending
            && ssx_assets::folder::state(&journal.to).is_complete()
        {
            self.start_move(ctx, None);
        }
    }
}

impl Launcher {
    pub fn poll_data_place(&mut self) {
        if let Some((at, job)) = &self.data_place.judging
            && let Some(verdict) = job.take()
        {
            self.data_place.verdict = Some((at.clone(), verdict));
            self.data_place.judging = None;
        }
        if let Some(picked) = self.data_place.picking.as_ref().and_then(Background::take) {
            self.data_place.picking = None;
            let said = |good: bool, text: String| Some((good, text));
            match picked {
                Picked::Setup(Ok(place)) if place.warnings.iter().any(|warning| warning.is_strong()) => {
                    self.data_place.warned = Some(place);
                }
                Picked::Setup(Ok(place)) => self.use_data_folder(place.folder),
                Picked::Setup(Err(refusal)) => {
                    self.data_place.message = said(false, crate::folder_words::refusal(&refusal, Kind::GameData));
                }
                Picked::Located(Ok(folder)) => {
                    self.data_place.message = said(true, format!("The game data in {} are used.", folder.display()));
                    self.use_data_folder(folder);
                }
                Picked::Located(Err(why)) => self.data_place.message = said(false, why),
                Picked::Move(Ok(Plan::Move(planned))) => self.data_place.planned = Some(planned),
                Picked::Move(Ok(Plan::Use(folder))) => self.data_place.found = Some(folder),
                Picked::Move(Err(why)) => self.data_place.message = said(false, why.words()),
            }
        }
        if let Some(result) = self.data_place.moving.as_ref().and_then(|moving| moving.job.take()) {
            self.data_place.moving = None;
            self.data_place.message = Some(match result {
                Ok(moved) => {
                    let default = ssx_assets::setup::default_data_dir();
                    let default = std::fs::canonicalize(&default).map(place::without_mark).unwrap_or(default);
                    let named = (!(place::is_below(&moved.to, &default) && place::is_below(&default, &moved.to)))
                        .then(|| moved.to.clone());
                    (self.settings.game_data, self.saved.game_data) = (named.clone(), named);
                    match moved.left {
                        None => (true, format!("The game data are in {} now.", moved.to.display())),
                        Some(why) => (false, why),
                    }
                }
                Err(why) => (false, why),
            });
            self.data_place.pending = moving::pending(&self.app_dir).transpose();
            self.data_changed();
        }
    }
}

pub fn wants_frames(place: &DataPlace) -> bool {
    place.judging.is_some() || place.picking.is_some() || place.moving.is_some()
}

#[cfg(test)]
mod tests;
