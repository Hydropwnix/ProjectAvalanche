use eframe::egui::Ui;
use ssx_install::place::Kind;

use crate::app::Launcher;
use crate::data_folder::moving::Way;
use crate::data_place::beside_the_game;
use crate::folder_words;
use crate::setup_flow::gb;
use crate::ui::rows;
use crate::ui::theme;
use crate::ui::widgets::{self, Kind as Button};

impl Launcher {
    pub(super) fn data_folder_verdict(&mut self, ui: &mut Ui) {
        self.judge_data_folder(ui.ctx());
        let folder = self.settings.game_data();
        match &self.data_place.verdict {
            Some((at, Ok(place))) if *at == folder => {
                widgets::note(ui, &format!("About 4.7 GB. {} free on this drive.", gb(place.free)));
                for warning in &place.warnings {
                    widgets::status(ui, theme::WARN, folder_words::warning(*warning));
                }
            }
            Some((at, Err(refusal))) if *at == folder => {
                widgets::status(ui, theme::ERROR, folder_words::refusal(refusal, Kind::GameData));
            }
            _ => widgets::busy(ui, "Looking at the folder…"),
        }
    }

    pub(super) fn data_folder_refused(&self) -> bool {
        let folder = self.settings.game_data();
        matches!(&self.data_place.verdict, Some((at, Err(_))) if *at == folder)
    }

    pub(super) fn data_folder_choices(&mut self, ui: &mut Ui, busy: bool) {
        let ctx = ui.ctx().clone();
        let busy = busy || self.data_place.busy();
        let beside = beside_the_game().filter(|folder| *folder != self.settings.game_data());
        rows::buttons(ui, |ui| {
            if widgets::button(ui, "Change…", Button::Plain, !busy).clicked() {
                self.pick_data_dir(&ctx);
            }
            if let Some(folder) = beside.clone()
                && widgets::button(ui, "Beside the game", Button::Plain, !busy).clicked()
            {
                self.judge_picked_for_setup(&ctx, folder);
            }
            let custom = self.settings.game_data.is_some();
            if widgets::button(ui, "In your folder (default)", Button::Plain, !busy && custom).clicked() {
                self.settings.game_data = None;
                self.data_changed();
            }
        });
        if let Some(place) = self.data_place.warned.clone() {
            widgets::status(
                ui,
                theme::WARN,
                format!("Another folder would be better than {}:", place.folder.display()),
            );
            for warning in &place.warnings {
                widgets::note(ui, folder_words::warning(*warning));
            }
            rows::buttons(ui, |ui| {
                if widgets::button(ui, "Choose another folder…", Button::Primary, !busy).clicked() {
                    self.data_place.warned = None;
                    self.pick_data_dir(&ctx);
                }
                if widgets::button(ui, "Use this folder anyway", Button::Plain, !busy).clicked() {
                    self.use_data_folder(place.folder.clone());
                }
            });
        }
        self.data_place_message(ui);
    }

    pub(super) fn data_gone_notice(&mut self, ui: &mut Ui) {
        if !self.settings.game_data_gone(&self.data_state) {
            return;
        }
        let ctx = ui.ctx().clone();
        let text = format!(
            "Your game data were in {}, and that folder is not there now. If it is on a drive that is not connected, \
             connect it and look again; if you moved the folder, locate it. Set up anew only if they are gone.",
            self.settings.game_data().display()
        );
        widgets::status(ui, theme::WARN, text);
        rows::buttons(ui, |ui| {
            if widgets::button(ui, "Look again", Button::Primary, !self.data_place.busy()).clicked() {
                self.data_changed();
            }
            if widgets::button(ui, "Locate folder…", Button::Plain, !self.data_place.busy()).clicked() {
                self.locate_data_dir(&ctx);
            }
        });
    }

    pub(super) fn data_move_rows(&mut self, ui: &mut Ui, busy: bool) {
        use std::sync::atomic::Ordering;
        let ctx = ui.ctx().clone();
        if let Some(moving) = &self.data_place.moving {
            let now = moving.now.lock().map(|now| now.clone()).unwrap_or_default();
            if now.total > 0 {
                widgets::progress(ui, now.done as f32 / now.total as f32);
                widgets::note(
                    ui,
                    &format!("Moving the game data: {} ({} of {})", now.step, gb(now.done), gb(now.total)),
                );
            } else {
                widgets::busy(ui, "Moving the game data…");
            }
            let stopping = moving.cancel.load(Ordering::Acquire);
            rows::buttons(ui, |ui| {
                if widgets::button(ui, if stopping { "Stopping…" } else { "Stop" }, Button::Plain, !stopping).clicked()
                {
                    moving.cancel.store(true, Ordering::Release);
                }
            });
            return;
        }
        let busy = busy || self.data_place.busy();
        match self.data_place.pending.clone() {
            Some(Ok(journal)) => {
                let text = format!(
                    "A move of the game data from {} to {} has not ended. Until it has, the game plays them where they \
                     were.",
                    journal.from.display(),
                    journal.to.display()
                );
                widgets::status(ui, theme::WARN, text);
                let whole = ssx_assets::folder::state(&journal.to).is_complete();
                rows::buttons(ui, |ui| {
                    if widgets::button(ui, "Go on", Button::Primary, !busy).clicked() {
                        self.start_move(&ctx, None);
                    }
                    if !whole && widgets::button(ui, "Undo", Button::Plain, !busy).clicked() {
                        self.undo_move();
                    }
                    if whole && widgets::button(ui, "Leave the old files", Button::Plain, !busy).clicked() {
                        self.forget_move();
                    }
                });
            }
            Some(Err(why)) => widgets::status(ui, theme::ERROR, format!("A move of the game data cannot go on: {why}")),
            None => {}
        }
        if let Some(planned) = self.data_place.planned.clone() {
            let text = match planned.way {
                Way::Rename => format!(
                    "Move the game data to {}? On this drive the folder is renamed, in a moment.",
                    planned.to.display()
                ),
                Way::Copy => format!(
                    "Move the game data ({}) to {}? They are copied and read back, then the old files are deleted. \
                     {} free there.",
                    gb(planned.bytes),
                    planned.to.display(),
                    gb(planned.free)
                ),
            };
            widgets::status(ui, theme::WARN, text);
            if planned.others {
                widgets::note(ui, &format!("Your own files in {} stay there.", planned.from.display()));
            }
            for warning in &planned.warnings {
                widgets::note(ui, folder_words::warning(*warning));
            }
            rows::buttons(ui, |ui| {
                if widgets::button(ui, "Move", Button::Primary, !busy && self.viewer_closed()).clicked() {
                    self.start_move(&ctx, Some(planned.clone()));
                }
                if widgets::button(ui, "Cancel", Button::Plain, true).clicked() {
                    self.data_place.planned = None;
                }
            });
        }
        if let Some(found) = self.data_place.found.clone() {
            let text = format!(
                "There are game data in {} already. Use them instead? The ones in {} stay where they are.",
                found.display(),
                self.settings.game_data().display()
            );
            widgets::status(ui, theme::WARN, text);
            rows::buttons(ui, |ui| {
                if widgets::button(ui, "Use them", Button::Primary, !busy).clicked() {
                    self.data_place.found = None;
                    self.use_data_folder(found.clone());
                }
                if widgets::button(ui, "Cancel", Button::Plain, true).clicked() {
                    self.data_place.found = None;
                }
            });
        }
        let can_move = !busy && self.data_place.pending.is_none() && self.viewer_closed();
        rows::buttons(ui, |ui| {
            if widgets::button(ui, "Move…", Button::Plain, can_move).clicked() {
                self.move_data_dir(&ctx);
            }
        });
        if !self.viewer_closed() {
            widgets::note(ui, "The game data move once the game (or a tool) has closed.");
        }
    }

    fn viewer_closed(&self) -> bool {
        !self.running()
    }

    fn data_place_message(&self, ui: &mut Ui) {
        if self.data_place.busy() && self.data_place.moving.is_none() {
            widgets::busy(ui, "Looking at the folder…");
        }
        if let Some((good, text)) = &self.data_place.message {
            widgets::status(ui, if *good { theme::GOOD } else { theme::ERROR }, text.clone());
        }
    }
}
