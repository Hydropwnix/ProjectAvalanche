use std::sync::atomic::Ordering;

use eframe::egui::{self, Id, Ui};
use ssx_install::place::Kind;

use crate::app::Launcher;
use crate::folder_words;
use crate::install_offer::{self, Chosen, Done, Offer, Page, Removal};
use crate::jobs::Background;
use crate::setup_flow::gb;
use crate::ui::layout::Layout;
use crate::ui::widgets::{self, Kind as Button};
use crate::ui::{panel, rows, theme};
use crate::updater::words;

impl Launcher {
    pub(super) fn install_offer_rows(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let next = match &mut self.install_offer {
            Offer::Hidden => return,
            Offer::Asked(failed) => asked(ui, failed.as_deref(), &mut self.settings.setup_offer_left, &ctx),
            Offer::Reading(job) => match job.take() {
                Some(Ok(target)) => Some(Offer::Page(Box::new(Page::new(target, links_are_ours())))),
                Some(Err(why)) => Some(Offer::Asked(Some(why))),
                None => {
                    widgets::busy(ui, "Reading the list of this version's files…");
                    None
                }
            },
            Offer::Page(page) => page_rows(ui, page, &ctx),
            Offer::Installing(shared, job) => match job.take() {
                Some(Ok(Done::Elsewhere(launcher))) => {
                    self.settings_save.flush(&mut self.settings, &mut self.saved);
                    let root = ssx_core::layout::Layout::this().as_ref().map(|l| l.root().to_path_buf());
                    let started = root.map_err(|e| e.to_string()).and_then(|root| {
                        let mut new = std::process::Command::new(&launcher);
                        new.arg("--installed-from").arg(root);
                        if let Some(folder) = launcher.parent() {
                            new.current_dir(folder);
                        }
                        #[cfg(ssx_update_test_server)]
                        crate::updater::test_run::started_again(&mut new);
                        new.spawn().map_err(|e| format!("The new launcher did not start: {e}"))
                    });
                    match started {
                        Ok(_) => std::process::exit(0),
                        Err(why) => Some(Offer::Asked(Some(why))),
                    }
                }
                Some(Ok(Done::Here)) => Some(Offer::Installed),
                Some(Err(why)) => Some(Offer::Asked(Some(why))),
                None => {
                    let (written, all) = (shared.written.load(Ordering::Relaxed), shared.all.load(Ordering::Relaxed));
                    widgets::progress(ui, written as f32 / all.max(1) as f32);
                    widgets::note(ui, &format!("Installing: {} of {}", gb(written), gb(all)));
                    None
                }
            },
            Offer::Installed => {
                widgets::status(ui, theme::CYAN_SOFT, "Project Avalanche is in your menu now, with its icon.");
                None
            }
            Offer::Leaving(job) => match job.take() {
                Some(left) => Some(Offer::Left(left)),
                None => {
                    widgets::busy(ui, "Removing the unpacked copy this install came from…");
                    None
                }
            },
            Offer::Left(Ok(folder)) => {
                let said = format!("Installed. The unpacked copy in {} was removed.", folder.display());
                widgets::status(ui, theme::CYAN_SOFT, said);
                None
            }
            Offer::Left(Err(why)) => {
                widgets::status(ui, theme::WARN, format!("Installed. The unpacked copy stayed: {why}"));
                None
            }
        };
        if let Some(next) = next {
            self.install_offer = next;
            ctx.request_repaint();
        }
        ui.add_space(8.0);
    }

    pub(super) fn uninstall_rows(&mut self, ui: &mut Ui) {
        let Ok(layout) = ssx_core::layout::Layout::this() else { return };
        if !install_offer::installed(layout.root()) && matches!(self.removal, Removal::Closed) {
            return;
        }
        let ctx = ui.ctx().clone();
        ui.add_space(12.0);
        if let Removal::Failed(why) = &self.removal {
            widgets::status(ui, theme::ERROR, why.clone());
        }
        let next = match &mut self.removal {
            Removal::Closed | Removal::Failed(_) => rows::buttons(ui, |ui| {
                widgets::button(ui, "Uninstall…", Button::Plain, true).clicked()
            })
            .then(|| match crate::uninstall::shown() {
                Ok(shown) => Removal::Asked { shown, delete_data: false, delete_player: false },
                Err(why) => Removal::Failed(why),
            }),
            Removal::Asked { shown, delete_data, delete_player } => {
                widgets::heading(ui, "Uninstall Project Avalanche");
                widgets::paragraph(
                    ui,
                    &format!(
                        "The program is removed from {}, with its menu entry and icon. What is ticked below goes too.",
                        layout.root().display()
                    ),
                );
                if !shown.data.is_empty() {
                    let folders: Vec<String> =
                        shown.data.iter().map(|(folder, _)| folder.display().to_string()).collect();
                    let bytes: u64 = shown.data.iter().map(|(_, bytes)| bytes).sum();
                    let label = format!("Delete the unpacked game data ({}, {})", gb(bytes), folders.join("; "));
                    widgets::check(ui, Id::new("uninstall data"), &label, delete_data, true);
                }
                let (folder, bytes) = (shown.player_folder.display(), gb(shown.player_bytes));
                let label = format!("Delete saves, settings and mods ({bytes}, {folder})");
                widgets::check(ui, Id::new("uninstall player"), &label, delete_player, true);
                let (data, player) = (*delete_data, *delete_player);
                let mut next = None;
                rows::buttons(ui, |ui| {
                    if widgets::button(ui, "Uninstall", Button::Primary, true).clicked() {
                        let job = Background::spawn(&ctx, move || crate::uninstall::remove_this(data, player));
                        next = Some(Removal::Removing(job));
                    }
                    if widgets::button(ui, "Cancel", Button::Plain, true).clicked() {
                        next = Some(Removal::Closed);
                    }
                });
                next
            }
            Removal::Removing(job) => match job.take() {
                Some(Ok(stayed)) => Some(Removal::Removed(stayed)),
                Some(Err(why)) => Some(Removal::Failed(why)),
                None => {
                    widgets::busy(ui, "Uninstalling…");
                    None
                }
            },
            Removal::Removed(_) => None,
        };
        if let Some(next) = next {
            self.removal = next;
            ctx.request_repaint();
        }
    }
}

impl Launcher {
    pub fn removed_page(&mut self, ui: &mut Ui, l: &Layout) {
        let Removal::Removed(stayed) = &self.removal else { return };
        panel::frame_in(ui.painter(), l, l.content, "UNINSTALLED");
        panel::body(ui, l.body_wide, "uninstalled", |ui| {
            widgets::heading(ui, "Project Avalanche was uninstalled");
            widgets::paragraph(ui, "The program, its menu entry and its icon are gone.");
            for line in stayed {
                widgets::paragraph(ui, line);
            }
            if rows::buttons(ui, |ui| widgets::button(ui, "Close", Button::Primary, true).clicked()) {
                std::process::exit(0);
            }
        });
    }
}

fn links_are_ours() -> bool {
    crate::link_handler::status() == crate::link_handler::Status::Ours
}

fn asked(ui: &mut Ui, failed: Option<&str>, left: &mut bool, ctx: &egui::Context) -> Option<Offer> {
    widgets::status(
        ui,
        theme::CYAN_SOFT,
        "This copy of Project Avalanche is not in your menu. Install it? It is copied to a folder you choose (or stays \
         in this one) and gets a menu entry with its icon; this unpacked copy is removed afterwards. Your saves, \
         settings and game data stay where they are.",
    );
    if let Some(why) = failed {
        widgets::status(ui, theme::ERROR, why);
    }
    let mut next = None;
    rows::buttons(ui, |ui| {
        if widgets::button(ui, "Install…", Button::Primary, true).clicked() {
            next = Some(install_offer::read(ctx));
        }
        if widgets::button(ui, "Leave as it is", Button::Plain, true).clicked() {
            *left = true;
            next = Some(Offer::Hidden);
        }
    });
    next
}

fn page_rows(ui: &mut Ui, page: &mut Page, ctx: &egui::Context) -> Option<Offer> {
    page.judge(ctx);
    widgets::heading(ui, "Install Project Avalanche");
    match &page.folder {
        Some(folder) => widgets::path(ui, folder),
        None => widgets::note(ui, "Please choose a folder."),
    }
    let this = ssx_core::layout::Layout::this().as_ref().ok().map(|layout| layout.root().to_path_buf());
    rows::buttons(ui, |ui| {
        if widgets::button(ui, "Change…", Button::Plain, true).clicked() {
            let dialog = rfd::FileDialog::new().set_title("Folder for Project Avalanche");
            let dialog = match page.folder.as_ref().and_then(|f| f.parent()).filter(|p| p.is_dir()) {
                Some(parent) => dialog.set_directory(parent),
                None => dialog,
            };
            if let Some(folder) = dialog.pick_folder() {
                page.folder = Some(folder);
            }
        }
        if let Some(proposed) = install_offer::proposed()
            && widgets::button(ui, "Proposed folder", Button::Plain, page.folder.as_ref() != Some(&proposed)).clicked()
        {
            page.folder = Some(proposed);
        }
        if let Some(this) = &this
            && widgets::button(ui, "This folder", Button::Plain, page.folder.as_ref() != Some(this)).clicked()
        {
            page.folder = Some(this.clone());
        }
    });
    let verdict = page.verdict().cloned();
    let here = verdict.as_ref().and_then(|v| v.as_ref().ok()).zip(this.as_ref()).is_some_and(|(place, this)| {
        ssx_install::place::is_below(&place.folder, this) && ssx_install::place::is_below(this, &place.folder)
    });
    match &verdict {
        Some(Ok(place)) => {
            if place.folder.as_path() != page.folder.as_deref().unwrap_or(place.folder.as_path()) {
                widgets::note(ui, &format!("It goes into a folder of its own: {}", place.folder.display()));
            }
            widgets::note(ui, &format!("{} free on this drive.", gb(place.free)));
            for warning in &place.warnings {
                widgets::status(ui, theme::WARN, folder_words::warning(*warning));
            }
        }
        Some(Err(refusal)) => widgets::status(ui, theme::ERROR, folder_words::refusal(refusal, Kind::Program)),
        None if page.folder.is_some() => widgets::busy(ui, "Looking at the folder…"),
        None => {}
    }
    if here {
        widgets::note(ui, "This folder stays as it is; the optional parts are changed under Updates.");
    } else {
        for (id, on) in page.parts.iter_mut() {
            let label = format!("{}: {}", words::part(id), words::about_part(id));
            widgets::check(ui, Id::new(("install part", id.as_str())), &label, on, true);
        }
    }
    widgets::check(ui, Id::new("install links"), "Open avalanche:// server links with it", &mut page.links, true);
    let mut next = None;
    rows::buttons(ui, |ui| {
        let ready = matches!(&verdict, Some(Ok(_)));
        let strong = matches!(&verdict, Some(Ok(place)) if place.warnings.iter().any(|w| w.is_strong()));
        let label = if strong { "Install there anyway" } else { "Install" };
        if widgets::button(ui, label, Button::Primary, ready).clicked()
            && let Some(Ok(place)) = verdict.clone()
        {
            let chosen = Chosen { place, parts: page.parts.clone(), links: page.links };
            next = Some(install_offer::start(ctx, page.target.clone(), chosen));
        }
        if widgets::button(ui, "Cancel", Button::Plain, true).clicked() {
            next = Some(Offer::Asked(None));
        }
    });
    next
}
