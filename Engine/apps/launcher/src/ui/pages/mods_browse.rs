#[path = "browse/list.rs"]
mod list;
#[path = "browse/parts.rs"]
mod parts;
#[path = "browse/project.rs"]
mod project;

use eframe::egui::Ui;

use crate::app::Launcher;
use crate::mods_browse::Browse;
use crate::ui::widgets::{self, Kind};
use crate::ui::{ModsView, theme};

impl Launcher {
    pub fn mods_browse(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.browse.ensure_started(&ctx);
        ui.spacing_mut().item_spacing.y = 5.0;
        if let Some((ok, text)) = self.browse.message.clone() {
            widgets::status(ui, if ok { theme::GOOD } else { theme::ERROR }, text);
        }
        if let Some(e) = &self.browse.error {
            widgets::status(ui, theme::ERROR, format!("The mod index cannot be read, so no mods are shown: {e}"));
            widgets::note(
                ui,
                "The index is signed; a launcher that cannot check the signature shows nothing from it rather than \
                 something it cannot vouch for.",
            );
        }
        if self.browse.loaded.is_none() {
            if self.browse.loading() {
                widgets::busy(ui, "Reading the mod index…");
            }
            if widgets::button(ui, "Refresh", Kind::Plain, !self.browse.busy()).clicked() {
                self.browse.refresh(&ctx);
            }
            if widgets::button(ui, "Back to the installed mods", Kind::Plain, true).clicked() {
                self.mods_view = ModsView::Installed;
            }
            return;
        }
        if self.browse.job.is_some() {
            widgets::busy(ui, &install_line(&self.browse));
            install_progress(ui, &self.browse);
        }
        if self.browse.project().is_some() {
            self.browse_project(ui);
        } else {
            self.browse_list(ui);
        }
        self.browse_lightbox(ui);
    }
}

pub fn install_line(browse: &Browse) -> String {
    let p = browse.progress();
    if p.detail.is_empty() {
        "Installing from the index…".to_string()
    } else {
        format!("Installing from the index… {}", p.detail)
    }
}

pub fn install_progress(ui: &mut Ui, browse: &Browse) {
    widgets::progress(ui, browse.progress().fraction);
}
