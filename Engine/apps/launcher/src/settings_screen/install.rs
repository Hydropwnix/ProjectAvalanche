use std::sync::atomic::Ordering;

use eframe::egui;

use crate::app::Launcher;
use crate::install_offer::{self, Done, Offer, Page, Removal};
use crate::jobs::Background;
use crate::setup_flow::gb;
use crate::setup_offer::{How, SetupOffer};
use crate::ui::settings::table::{Button, Control, Input, Key, Row};

const SETUP_ASKED: &str = "This copy of Project Avalanche is not in the start menu or in the list of installed apps. \
     Setup runs on this folder and the launcher starts again; your saves, settings and game data stay where they are.";
const INSTALL_ASKED: &str = "This copy of Project Avalanche is not in your menu. It is copied to a folder you choose (or \
     stays in this one) and gets a menu entry with its icon; this unpacked copy is removed afterwards. Your saves, \
     settings and game data stay where they are.";
const UNINSTALL: &str = "Removes the program with its menu entry and icon; you choose what else goes";

fn percent(fraction: f32) -> Control {
    Control::Mono(format!("{:.0} %", fraction.clamp(0.0, 1.0) * 100.0))
}

impl Launcher {
    pub(super) fn install_rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        match &self.setup_offer {
            SetupOffer::Hidden => {}
            SetupOffer::Fetching { .. } => {
                let now = self.setup_offer.progress().unwrap_or_default();
                let line = format!("Setup: {}", now.detail);
                rows.push(Row::new(Key::SetupOffer, "Start menu and installed apps", line, percent(now.fraction)));
            }
            SetupOffer::Asked | SetupOffer::Failed(_) => {
                let line = match &self.setup_offer {
                    SetupOffer::Failed(why) => format!("{SETUP_ASKED} {why}"),
                    _ => SETUP_ASKED.to_owned(),
                };
                let buttons = vec![
                    Button::new("Add").primary(),
                    Button::new("Move to another folder\u{2026}"),
                    Button::new("Leave as it is"),
                ];
                rows.push(Row::new(Key::SetupOffer, "Start menu and installed apps", line, Control::Buttons(buttons)));
            }
        }
        let install = |line: String, control: Control| Row::new(Key::InstallOffer, "Install", line, control);
        match &self.install_offer {
            Offer::Hidden => {}
            Offer::Asked(failed) => {
                let line =
                    failed.as_ref().map_or_else(|| INSTALL_ASKED.to_owned(), |why| format!("{INSTALL_ASKED} {why}"));
                let buttons = vec![Button::new("Install\u{2026}").primary(), Button::new("Leave as it is")];
                rows.push(install(line, Control::Buttons(buttons)));
            }
            Offer::Reading(_) => {
                rows.push(install("Reading the list of this version's files\u{2026}".into(), Control::None))
            }
            Offer::Page(_) => rows.push(install("Choose its folder in the dialog.".into(), Control::None)),
            Offer::Installing(shared, _) => {
                let (written, all) = (shared.written.load(Ordering::Relaxed), shared.all.load(Ordering::Relaxed));
                let line = format!("Installing: {} of {}", gb(written), gb(all));
                rows.push(install(line, percent(written as f32 / all.max(1) as f32)));
            }
            Offer::Installed => {
                rows.push(install("Project Avalanche is in your menu now, with its icon.".into(), Control::None));
            }
            Offer::Leaving(_) => {
                rows.push(install("Removing the unpacked copy this install came from\u{2026}".into(), Control::None));
            }
            Offer::Left(Ok(folder)) => {
                let line = format!("Installed. The unpacked copy in {} was removed.", folder.display());
                rows.push(install(line, Control::None));
            }
            Offer::Left(Err(why)) => {
                rows.push(install(format!("Installed. The unpacked copy stayed: {why}"), Control::None))
            }
        }
        let installed = ssx_core::layout::Layout::this().as_ref().is_ok_and(|l| install_offer::installed(l.root()));
        let line = match &self.removal {
            Removal::Failed(why) => Some(format!("{UNINSTALL}. {why}")),
            Removal::Removing(_) => Some("Uninstalling\u{2026}".to_owned()),
            _ if installed => Some(UNINSTALL.to_owned()),
            _ => None,
        };
        if let Some(line) = line {
            let can = matches!(self.removal, Removal::Closed | Removal::Failed(_));
            let button = Control::Buttons(vec![Button::new("Uninstall\u{2026}").enabled(can)]);
            rows.push(Row::new(Key::Uninstall, "Uninstall", line, button));
        }
        rows
    }

    pub(super) fn apply_install(&mut self, ctx: &egui::Context, key: Key, input: &Input) {
        let Input::Press(i) = input else { return };
        match (key, *i) {
            (Key::SetupOffer, 0) => self.setup_offer.start(ctx, How::Here),
            (Key::SetupOffer, 1) => self.setup_offer.start(ctx, How::Elsewhere),
            (Key::SetupOffer, _) => {
                self.settings.setup_offer_left = true;
                self.setup_offer = SetupOffer::Hidden;
            }
            (Key::InstallOffer, 0) => self.install_offer = install_offer::read(ctx),
            (Key::InstallOffer, _) => {
                self.settings.setup_offer_left = true;
                self.install_offer = Offer::Hidden;
            }
            (Key::Uninstall, _) => {
                self.removal = match crate::uninstall::shown() {
                    Ok(shown) => Removal::Asked { shown, delete_data: false, delete_player: false },
                    Err(why) => Removal::Failed(why),
                };
            }
            _ => {}
        }
    }
}

impl Launcher {
    pub fn install_overlays(&mut self, ctx: &egui::Context) {
        let next = match &mut self.install_offer {
            Offer::Reading(job) => match job.take() {
                Some(Ok(target)) => {
                    Some(Offer::Page(Box::new(Page::new(target, self.settings.game_links != Some(false)))))
                }
                Some(Err(why)) => Some(Offer::Asked(Some(why))),
                None => None,
            },
            Offer::Page(page) => {
                let next = install_dialog(ctx, page);
                if matches!(next, Some(Offer::Installing(..)))
                    && page.links != (self.settings.game_links != Some(false))
                {
                    self.settings.game_links = Some(page.links);
                }
                next
            }
            Offer::Installing(_, job) => match job.take() {
                Some(Ok(Done::Elsewhere(launcher))) => {
                    self.settings_save.flush(&mut self.settings, &mut self.saved);
                    Some(start_installed(&launcher))
                }
                Some(Ok(Done::Here)) => Some(Offer::Installed),
                Some(Err(why)) => Some(Offer::Asked(Some(why))),
                None => None,
            },
            Offer::Leaving(job) => job.take().map(Offer::Left),
            Offer::Hidden | Offer::Asked(_) | Offer::Installed | Offer::Left(_) => None,
        };
        if let Some(next) = next {
            self.install_offer = next;
            ctx.request_repaint();
        }
        let next = match &mut self.removal {
            Removal::Asked { shown, delete_data, delete_player } => {
                uninstall_dialog(ctx, shown, delete_data, delete_player)
            }
            Removal::Removing(job) => match job.take() {
                Some(Ok(stayed)) => Some(Removal::Removed(stayed)),
                Some(Err(why)) => Some(Removal::Failed(why)),
                None => None,
            },
            Removal::Closed | Removal::Failed(_) | Removal::Removed(_) => None,
        };
        if let Some(next) = next {
            self.removal = next;
            ctx.request_repaint();
        }
    }

    pub fn removed_page(&mut self, ui: &mut egui::Ui) {
        let Removal::Removed(stayed) = &self.removal else { return };
        let mut text = "The program, its menu entry and its icon are gone.".to_owned();
        for line in stayed {
            text = format!("{text}\n\n{line}");
        }
        let buttons = [(Button::new("Close").primary(), egui::Id::new("uninstalled close"))];
        let title = "Project Avalanche was uninstalled";
        let out = crate::ui::dialog::show(ui.ctx(), egui::Id::new("uninstalled"), title, &text, &buttons, |_, _| ());
        if out.clicked.is_some() {
            std::process::exit(0);
        }
    }
}

fn start_installed(launcher: &std::path::Path) -> Offer {
    let root = ssx_core::layout::Layout::this().as_ref().map(|l| l.root().to_path_buf());
    let started = root.map_err(|e| e.to_string()).and_then(|root| {
        let mut new = std::process::Command::new(launcher);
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
        Err(why) => Offer::Asked(Some(why)),
    }
}

fn install_dialog(ctx: &egui::Context, page: &mut Page) -> Option<Offer> {
    use crate::ui::dialog;
    page.judge(ctx);
    let this = ssx_core::layout::Layout::this().as_ref().ok().map(|layout| layout.root().to_path_buf());
    let verdict = page.verdict().cloned();
    let here = verdict.as_ref().and_then(|v| v.as_ref().ok()).zip(this.as_ref()).is_some_and(|(place, this)| {
        ssx_install::place::is_below(&place.folder, this) && ssx_install::place::is_below(this, &place.folder)
    });
    let ready = matches!(&verdict, Some(Ok(_)));
    let strong = matches!(&verdict, Some(Ok(place)) if place.warnings.iter().any(|w| w.is_strong()));
    let label = if strong { "Install there anyway" } else { "Install" };
    let (cancel, go) = (egui::Id::new("install cancel"), egui::Id::new("install go"));
    let buttons = [(Button::new("Cancel"), cancel), (Button::new(label).primary().enabled(ready), go)];
    let title = "Install Project Avalanche";
    let out = dialog::show(ctx, egui::Id::new("install dialog"), title, "", &buttons, |ui, _| {
        match &page.folder {
            Some(folder) => dialog::path(ui, folder),
            None => dialog::line(ui, "Please choose a folder.", false),
        }
        let proposed = install_offer::proposed();
        let choices = [
            Button::new("Change\u{2026}"),
            Button::new("Proposed folder").enabled(proposed.is_some() && page.folder != proposed),
            Button::new("This folder").enabled(this.is_some() && page.folder != this),
        ];
        match dialog::buttons(ui, egui::Id::new("install folder"), &choices) {
            Some(0) => {
                let picker = rfd::FileDialog::new().set_title("Folder for Project Avalanche");
                let picker = match page.folder.as_ref().and_then(|f| f.parent()).filter(|p| p.is_dir()) {
                    Some(parent) => picker.set_directory(parent),
                    None => picker,
                };
                if let Some(folder) = picker.pick_folder() {
                    page.folder = Some(folder);
                }
            }
            Some(1) => page.folder = proposed.clone(),
            Some(_) => page.folder = this.clone(),
            None => {}
        }
        match &verdict {
            Some(Ok(place)) => {
                if place.folder.as_path() != page.folder.as_deref().unwrap_or(place.folder.as_path()) {
                    dialog::line(ui, &format!("It goes into a folder of its own: {}", place.folder.display()), false);
                }
                dialog::line(ui, &format!("{} free on this drive.", gb(place.free)), false);
                for warning in &place.warnings {
                    dialog::line(ui, crate::folder_words::warning(*warning), true);
                }
            }
            Some(Err(refusal)) => {
                let kind = ssx_install::place::Kind::Program;
                dialog::line(ui, &crate::folder_words::refusal(refusal, kind), true);
            }
            None if page.folder.is_some() => dialog::line(ui, "Looking at the folder\u{2026}", false),
            None => {}
        }
        ui.add_space(12.0);
        if here {
            dialog::line(ui, "This folder stays as it is; the optional parts are changed in Settings, Updates.", false);
        } else {
            for (id, on) in page.parts.iter_mut() {
                let label = format!("{}: {}", crate::updater::words::part(id), crate::updater::words::about_part(id));
                dialog::switch_row(ui, egui::Id::new(("install part", id.as_str())), &label, on, true);
            }
        }
        dialog::switch_row(
            ui,
            egui::Id::new("install links"),
            "Open avalanche:// links with it: servers, live events, mods",
            &mut page.links,
            true,
        );
    });
    match out.clicked {
        Some(1) => match verdict {
            Some(Ok(place)) => {
                let chosen = install_offer::Chosen { place, parts: page.parts.clone(), links: page.links };
                Some(install_offer::start(ctx, page.target.clone(), chosen))
            }
            _ => None,
        },
        Some(_) => Some(Offer::Asked(None)),
        None if out.closed => Some(Offer::Asked(None)),
        None => None,
    }
}

fn uninstall_dialog(
    ctx: &egui::Context,
    shown: &crate::uninstall::Shown,
    delete_data: &mut bool,
    delete_player: &mut bool,
) -> Option<Removal> {
    use crate::ui::dialog;
    let root = ssx_core::layout::Layout::this().as_ref().map(|l| l.root().display().to_string()).unwrap_or_default();
    let text = format!(
        "The program is removed from {root}, with its menu entry and icon. What is switched on below goes too."
    );
    let (cancel, go) = (egui::Id::new("uninstall cancel"), egui::Id::new("uninstall go"));
    let buttons = [(Button::new("Cancel"), cancel), (Button::new("Uninstall").primary(), go)];
    let out = dialog::show(
        ctx,
        egui::Id::new("uninstall dialog"),
        "Uninstall Project Avalanche",
        &text,
        &buttons,
        |ui, _| {
            ui.add_space(12.0);
            if !shown.data.is_empty() {
                let folders: Vec<String> = shown.data.iter().map(|(folder, _)| folder.display().to_string()).collect();
                let bytes: u64 = shown.data.iter().map(|(_, bytes)| bytes).sum();
                let label = format!("Delete the unpacked game data ({}, {})", gb(bytes), folders.join("; "));
                dialog::switch_row(ui, egui::Id::new("uninstall data"), &label, delete_data, true);
            }
            let (folder, bytes) = (shown.player_folder.display(), gb(shown.player_bytes));
            let label = format!("Delete saves, settings and mods ({bytes}, {folder})");
            dialog::switch_row(ui, egui::Id::new("uninstall player"), &label, delete_player, true);
        },
    );
    let (data, player) = (*delete_data, *delete_player);
    match (out.clicked, out.closed) {
        (Some(1), _) => {
            Some(Removal::Removing(Background::spawn(ctx, move || crate::uninstall::remove_this(data, player))))
        }
        (Some(_), _) | (None, true) => Some(Removal::Closed),
        (None, false) => None,
    }
}
