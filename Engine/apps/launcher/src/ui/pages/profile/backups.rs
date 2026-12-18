use eframe::egui::{self, Ui};
use ssx_assets::app_folder::backup;

use crate::app::Launcher;
use crate::ui::details::Detail;
use crate::ui::rows::{self, Item};
use crate::ui::theme;
use crate::ui::widgets::{self, Kind};

const BACKUP_TEXT: &str = "Before a version of Project Avalanche other than the last one uses your files, it copies your \
     profiles with their progress, your settings and your list of mods. The newest five copies are kept. Mods and the \
     game data are not in them.";

impl Launcher {
    pub(super) fn backups_section(&mut self, ui: &mut Ui) {
        let app = self.app_dir.clone();
        let list = self.backups.list.get_or_insert_with(|| backup::list(&app)).clone();
        let note = format!("{} of {}", list.len().min(backup::KEPT), backup::KEPT);
        rows::group(ui, "Backups", Some(&note));
        if list.is_empty() {
            widgets::note(ui, "None yet: the first is made when another version starts with your files.");
            return;
        }
        for b in &list {
            let meta = format!("version {}, {}", b.version(), size(b.bytes()));
            let time = b.time();
            let selected = self.backups.selected.as_ref() == Some(&b.name);
            let item = Item {
                switch: None,
                name: &time,
                meta: &meta,
                line: None,
                icon: None,
                chip: None,
                enabled: true,
                selected,
            };
            let detail = || {
                let why = match b.reason {
                    backup::Reason::NewBuild => "Made before another version's first start",
                    backup::Reason::Restore => "Made before an older backup was put back",
                };
                Detail::new("Backup").text(BACKUP_TEXT).text(format!("{why}: {}/{}.", backup::BACKUPS_DIR, b.name))
            };
            let id = ui.id().with(("backup", b.name.as_str()));
            if rows::item(ui, id, item, detail).response.clicked() {
                self.backups.selected = Some(b.name.clone());
            }
        }
        ui.spacing_mut().item_spacing.y = 6.0;
        let chosen = list.iter().find(|b| Some(&b.name) == self.backups.selected.as_ref());
        let blocker = self.restart_blocker();
        rows::buttons(ui, |ui| {
            if widgets::button(ui, "Put back…", Kind::Plain, chosen.is_some() && blocker.is_none()).clicked() {
                self.backups.confirm = chosen.cloned();
            }
        });
        if let Some(why) = blocker.filter(|_| chosen.is_some()) {
            widgets::note(ui, why);
        }
        if let Some(e) = &self.backups.error {
            widgets::status(ui, theme::ERROR, e.clone());
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        self.backups_confirm(ui);
    }

    fn backups_confirm(&mut self, ui: &mut Ui) {
        let texts = self.backups.confirm.as_ref().map(|b| {
            (
                format!("Put back the files of {}?", b.time()),
                format!(
                    "Your profiles with their progress, your settings and your list of mods become what they were then \
                     (version {}). What they are now is copied to a backup of its own first. The launcher starts again \
                     for it.",
                    b.version()
                ),
            )
        });
        let asked = texts.as_ref().map(|(title, text)| widgets::Question {
            title,
            text,
            yes: "Put them back",
            yes_enabled: self.restart_blocker().is_none(),
        });
        let ctx = ui.ctx().clone();
        let Some(yes) = widgets::question(&ctx, egui::Id::new("backups-confirm"), asked) else { return };
        if let Some(b) = self.backups.confirm.take().filter(|_| yes) {
            self.settings_save.flush(&mut self.settings, &mut self.saved);
            self.backups.error = Some(crate::backup::restart_with(&b.name));
        }
    }
}

fn size(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}
