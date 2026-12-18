use eframe::egui::Ui;

use crate::app::Launcher;
use crate::setup_offer::{How, SetupOffer};
use crate::ui::widgets::{self, Kind as Button};
use crate::ui::{rows, theme};

impl Launcher {
    pub(super) fn setup_offer_rows(&mut self, ui: &mut Ui) {
        let mut chosen = None;
        let mut left = false;
        match &self.setup_offer {
            SetupOffer::Hidden => return,
            SetupOffer::Fetching { .. } => {
                let now = self.setup_offer.progress().unwrap_or_default();
                widgets::progress(ui, now.fraction);
                widgets::note(ui, &format!("Setup: {}", now.detail));
                return;
            }
            SetupOffer::Asked | SetupOffer::Failed(_) => {
                widgets::status(
                    ui,
                    theme::CYAN_SOFT,
                    "This copy of Project Avalanche is not in the start menu or in the list of installed apps. Add it \
                     there? Setup runs on this folder and the launcher starts again; your saves, settings and game \
                     data stay where they are.",
                );
                if let SetupOffer::Failed(why) = &self.setup_offer {
                    widgets::status(ui, theme::ERROR, why.clone());
                }
                rows::buttons(ui, |ui| {
                    if widgets::button(ui, "Add to the start menu and installed apps", Button::Primary, true).clicked()
                    {
                        chosen = Some(How::Here);
                    }
                    if widgets::button(ui, "Move to another folder…", Button::Plain, true).clicked() {
                        chosen = Some(How::Elsewhere);
                    }
                    if widgets::button(ui, "Leave as it is", Button::Plain, true).clicked() {
                        left = true;
                    }
                });
                ui.add_space(8.0);
            }
        }
        if let Some(how) = chosen {
            self.setup_offer.start(ui.ctx(), how);
        } else if left {
            self.settings.setup_offer_left = true;
            self.setup_offer = SetupOffer::Hidden;
        }
    }
}
