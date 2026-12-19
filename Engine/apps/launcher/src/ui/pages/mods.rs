use std::path::Path;

use eframe::egui::{self, RichText, Ui};
use ssx_assets::content::mods::{MODS_DIR, ModFolder};

use crate::app::Launcher;
use crate::mod_list::{self, Confirm};
use crate::ui::ModsView;
use crate::ui::details::{self, Detail};
use crate::ui::rows::{self, Item};
use crate::ui::theme;
use crate::ui::widgets::{self, Kind};

pub const INTRO: &str = "Switched-on mods load in this order: a higher priority wins on the same id; on equal \
     priority, the lower one in this list.";

enum RowAction {
    Enable(usize, bool),
    Move(usize, isize),
    Remove(String, String),
    Reset(String, String),
    Forget(String),
    Update(String, String),
}

fn title_of(row: &ModFolder) -> String {
    let title = match &row.package {
        Ok(m) if m.resource.title.is_empty() => m.resource.name.clone(),
        Ok(m) => m.resource.title.clone(),
        Err(_) => row.folder.clone(),
    };
    ssx_core::text::shown_max(&title, 256).to_string()
}

impl Launcher {
    pub fn refresh_mods(&mut self, ctx: &egui::Context) {
        let big = self.data_ready.then(|| self.settings.big_root());
        self.mods.refresh(ctx, self.app_dir.clone(), big);
    }

    pub fn mods_section(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let installed_now = self.browse.poll(&ctx);
        if installed_now {
            self.refresh_mods(&ctx);
        }
        if matches!(self.mods_view, ModsView::Browse) {
            self.mods_ask(ui);
            self.mods_browse(ui);
            return;
        }
        if self.mods_view == ModsView::Mount {
            rows::buttons(ui, |ui| {
                if widgets::button(ui, "Back to the installed mods", Kind::Plain, true).clicked() {
                    self.mods_view = ModsView::Installed;
                }
            });
            self.mods_report(ui);
            return;
        }
        if self.mods_ask(ui) {
            self.refresh_mods(&ctx);
        }
        self.mods_installed(ui);
    }

    fn mods_ask(&mut self, ui: &mut Ui) -> bool {
        let ctx = ui.ctx().clone();
        let asked_text = self.browse.ask.as_ref().map(|a| (a.title.clone(), a.lines.join("\n"), a.yes));
        let asked = asked_text.as_ref().map(|(title, text, yes)| widgets::Question {
            title,
            text,
            yes,
            yes_enabled: self.browse.job.is_none(),
        });
        let answer = widgets::question(&ctx, egui::Id::new("mods-index-confirm"), asked);
        match answer {
            Some(true) => {
                let app = self.app_dir.clone();
                self.browse.confirm(&ctx, app);
                true
            }
            Some(false) => {
                self.browse.cancel();
                false
            }
            None => false,
        }
    }

    fn mods_installed(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let app = self.app_dir.clone();
        let installing = self.mods.install.is_some() || self.browse.job.is_some();
        ui.spacing_mut().item_spacing.y = 6.0;
        if let Some((ok, text)) = &self.mods.message {
            widgets::status(ui, if *ok { theme::GOOD } else { theme::ERROR }, text.clone());
        }
        if let Some((ok, text)) = self.browse.message.clone() {
            widgets::status(ui, if ok { theme::GOOD } else { theme::ERROR }, text);
        }
        if self.browse.job.is_some() {
            widgets::busy(ui, &super::mods_browse::install_line(&self.browse));
            super::mods_browse::install_progress(ui, &self.browse);
        }
        if self.mods.remarks.count > mod_list::INLINE_REMARKS {
            remarks(ui, &self.mods.remarks);
        }
        if self.mods_confirm(ui) {
            self.refresh_mods(&ctx);
        }
        let mut action = None;
        match &self.mods.snapshot {
            None => {
                widgets::busy(ui, "Reading the mods folder…");
            }
            Some(snapshot) => {
                if let Err(e) = &snapshot.list {
                    let then = match snapshot.newer {
                        true => format!("no change here is saved. {}", crate::backup::HINT),
                        false => "a change here rewrites it.".to_owned(),
                    };
                    widgets::status(
                        ui,
                        theme::ERROR,
                        format!("mods.toml cannot be read: {e}. The game mounts no mod until it can; {then}"),
                    );
                }
                if snapshot.rows.is_empty() {
                    widgets::heading(ui, "No mods installed");
                    widgets::paragraph(
                        ui,
                        "A mod is a package — a folder or a .zip with a resource.toml — made of your own files: \
                         textures, models, skies, sounds, music, riders, screens, strings, maps, gamemodes, scripts and \
                         more. Install one with the buttons below: it is checked as it is installed. To make one, see \
                         \"Making a Mod\" in the Project Avalanche wiki; the game's --mod-dev <folder> shows your \
                         package live while you edit it.",
                    );
                    if let Some(hint) = super::updates::tools_hint(&self.program_missing) {
                        widgets::note(ui, &hint);
                    }
                    if self.updates.as_ref().is_some_and(|updates| updates.lacks_part("tools")) {
                        widgets::note(ui, "The mod tools aren't part of this installation: Extras, Updates adds them.");
                    }
                    widgets::path(ui, &app.join(MODS_DIR));
                } else {
                    let skipped = |folder: &str| {
                        snapshot
                            .report
                            .as_ref()
                            .and_then(|r| r.skipped.iter().find(|s| s.folder == folder))
                            .map(|s| s.reason.clone())
                    };
                    ui.spacing_mut().item_spacing.y = 0.0;
                    rows::group(ui, "Installed", Some("in load order"));
                    for (i, row) in snapshot.rows.iter().enumerate() {
                        let reason = if row.enabled { skipped(&row.folder) } else { None };
                        let selected = self.selected_mod.as_deref() == Some(row.folder.as_str());
                        let update = self.mod_update(snapshot, row);
                        let id = ui.id().with(("mod", &row.folder));
                        let shown = ModItem {
                            app: &app,
                            row,
                            skipped: reason,
                            update: update.is_some(),
                            busy: installing,
                            selected,
                        };
                        let item = mod_item(ui, id, shown);
                        if item.response.clicked() || item.toggle {
                            self.selected_mod = Some(row.folder.clone());
                        }
                        if item.toggle {
                            action = Some(RowAction::Enable(i, !row.enabled));
                        }
                    }
                    ui.spacing_mut().item_spacing.y = 6.0;
                    if let Some(note) = &snapshot.record_note {
                        widgets::status(
                            ui,
                            theme::WARN,
                            format!(
                                "Where the installed mods came from cannot be read, so no update is offered: {note}"
                            ),
                        );
                    } else if !snapshot.records.is_empty() && self.browse.index().is_none() {
                        widgets::note(
                            ui,
                            "Some installed mods came from the mod index: open Browse to check for updates.",
                        );
                    }
                    let at = snapshot.rows.iter().position(|r| self.selected_mod.as_deref() == Some(r.folder.as_str()));
                    let n = snapshot.rows.len();
                    rows::buttons(ui, |ui| {
                        let chosen = at.filter(|_| !installing);
                        if widgets::button(ui, "Move up", Kind::Plain, chosen.is_some_and(|i| i > 0)).clicked()
                            && let Some(i) = chosen
                        {
                            action = Some(RowAction::Move(i, -1));
                        }
                        if widgets::button(ui, "Move down", Kind::Plain, chosen.is_some_and(|i| i + 1 < n)).clicked()
                            && let Some(i) = chosen
                        {
                            action = Some(RowAction::Move(i, 1));
                        }
                        let offer =
                            chosen.and_then(|i| snapshot.rows.get(i).and_then(|row| self.mod_update(snapshot, row)));
                        if let Some((name, version)) = &offer
                            && widgets::button(ui, &format!("Update to {version}"), Kind::Primary, true).clicked()
                        {
                            action = Some(RowAction::Update(name.clone(), version.clone()));
                        }
                        let row = chosen.map(|i| &snapshot.rows[i]);
                        match row {
                            Some(row) if row.package.is_err() && !row.present => {
                                if widgets::button(ui, "Forget", Kind::Plain, true).clicked() {
                                    action = Some(RowAction::Forget(row.folder.clone()));
                                }
                            }
                            _ => {
                                let readable = row.is_some_and(|r| r.package.is_ok());
                                if widgets::button(ui, "Reset progress…", Kind::Plain, readable).clicked()
                                    && let Some(row) = row
                                {
                                    action = Some(RowAction::Reset(row.folder.clone(), title_of(row)));
                                }
                                if widgets::button(ui, "Remove…", Kind::Plain, row.is_some()).clicked()
                                    && let Some(row) = row
                                {
                                    let title = if row.package.is_ok() { title_of(row) } else { row.folder.clone() };
                                    action = Some(RowAction::Remove(row.folder.clone(), title));
                                }
                            }
                        }
                    });
                }
            }
        }
        let summary = self.mods.snapshot.as_ref().and_then(|s| s.report.as_ref()).map(super::mods_report::summary);
        rows::buttons(ui, |ui| {
            if widgets::button(ui, "Install .zip…", Kind::Primary, !installing).clicked()
                && let Some(zip) = rfd::FileDialog::new()
                    .set_title("Install a mod package (.zip)")
                    .add_filter("Mod package", &["zip", "ZIP"])
                    .pick_file()
            {
                self.mods.start_install(&ctx, app.clone(), zip, false);
            }
            if widgets::button(ui, "Install folder…", Kind::Plain, !installing).clicked()
                && let Some(dir) = rfd::FileDialog::new().set_title("Install a mod package folder").pick_folder()
            {
                self.mods.start_install(&ctx, app.clone(), dir, false);
            }
            if widgets::button(ui, "Browse the mod index", Kind::Plain, !installing).clicked() {
                self.mods_view = ModsView::Browse;
            }
            if widgets::button(ui, "Open the mods folder", Kind::Plain, true).clicked()
                && let Err(e) = ssx_assets::setup::open_folder(&app.join(MODS_DIR))
            {
                self.mods.message = Some((false, e));
            }
            let mount = widgets::button(ui, "What the game will mount", Kind::Plain, true);
            details::offer(ui, &mount, || {
                let d = Detail::new("What the game will mount").text(
                    "The game's own mount, worked out now: skipped packages, conflicts, unknown ids and what each \
                     package replaces.",
                );
                match &summary {
                    Some(line) => d.fact("NOW", line.clone()),
                    None => d,
                }
            });
            if mount.clicked() {
                self.mods_view = ModsView::Mount;
            }
        });
        if installing {
            widgets::busy(ui, "Installing and checking…");
        }
        let changed =
            match action {
                Some(RowAction::Enable(i, on)) => self.mods.set_enabled(&app, i, on),
                Some(RowAction::Move(i, step)) => self.mods.move_row(&app, i, step),
                Some(RowAction::Forget(folder)) => self.mods.forget(&app, &folder),
                Some(RowAction::Remove(folder, title)) => {
                    let manifest =
                        self.mods.snapshot.as_ref().and_then(|s| {
                            s.rows.iter().find(|r| r.folder == folder).and_then(|r| r.package.as_ref().ok())
                        });
                    let owner = manifest.map(ssx_assets::profiles::reset::Owner::of);
                    self.mods.confirm = Some(Confirm::Remove { folder, title, owner, reset: false });
                    false
                }
                Some(RowAction::Reset(folder, title)) => {
                    let manifest =
                        self.mods.snapshot.as_ref().and_then(|s| {
                            s.rows.iter().find(|r| r.folder == folder).and_then(|r| r.package.as_ref().ok())
                        });
                    match manifest.map(|m| crate::mods_reset::ask(&app, &title, m)) {
                        Some(Ok(asked)) => self.mods.confirm = Some(Confirm::Reset(Box::new(asked))),
                        Some(Err(why)) => self.mods.message = Some((false, format!("{title}: {why}"))),
                        None => self.mods.message = Some((false, format!("{folder}: its manifest does not read"))),
                    }
                    false
                }
                Some(RowAction::Update(name, version)) => {
                    let installed = self.mods.installed();
                    let records = self.mods.records().cloned().unwrap_or_default();
                    if let Err(e) = self.browse.request_install(&name, &version, &installed, &records) {
                        self.browse.message = Some((false, e));
                    }
                    false
                }
                None => false,
            };
        if changed {
            self.refresh_mods(&ctx);
        }
    }

    fn mods_confirm(&mut self, ui: &mut Ui) -> bool {
        let question = self.mods.confirm.as_ref().map(question_texts);
        let can_go = match &self.mods.confirm {
            Some(Confirm::Reset(a)) => crate::mods_reset::can_go(a),
            _ => true,
        };
        let asked = question.as_ref().map(|(title, text, yes)| widgets::Question {
            title,
            text,
            yes,
            yes_enabled: self.mods.install.is_none() && can_go,
        });
        let ctx = ui.ctx().clone();
        let confirm = &mut self.mods.confirm;
        let body = |ui: &mut Ui| match confirm {
            Some(Confirm::Remove { owner, reset, .. }) => {
                let label = "Also reset its progress in every profile";
                let r = widgets::check(ui, egui::Id::new("mods-remove-reset"), label, reset, owner.is_some());
                let note = match owner {
                    Some(_) => {
                        "Its progress only (scores, medals, records, opener marks, script values): its unlocks and \
                         items stay. Refused while the game plays a profile."
                    }
                    None => "Its manifest does not read: nothing tells which of a profile's entries are its own.",
                };
                widgets::note(ui, note);
                vec![r.id]
            }
            Some(Confirm::Reset(a)) => crate::mods_reset::body(ui, a),
            _ => Vec::new(),
        };
        let Some(yes) = widgets::question_with(&ctx, egui::Id::new("mods-confirm"), asked, body) else {
            return false;
        };
        let app = self.app_dir.clone();
        match self.mods.confirm.take().filter(|_| yes) {
            Some(Confirm::Remove { folder, owner: Some(owner), reset: true, .. }) => {
                self.mods.remove_resetting(&app, &folder, &owner)
            }
            Some(Confirm::Remove { folder, .. }) => self.mods.remove(&app, &folder, false),
            Some(Confirm::Reset(a)) => {
                self.mods.message = Some(crate::mods_reset::run(&app, &a));
                false
            }
            Some(Confirm::Delete { folder, .. }) => self.mods.remove(&app, &folder, true),
            Some(Confirm::Replace { package, .. }) => {
                self.mods.start_install(&ctx, app, package, true);
                false
            }
            None => false,
        }
    }

    fn mod_update(&self, snapshot: &mod_list::Snapshot, row: &ModFolder) -> Option<(String, String)> {
        let record = snapshot.records.get(&row.folder)?;
        let project = self.browse.index()?.project(&record.name)?;
        let manifest = row.package.as_ref().ok()?;
        let installed = (manifest.resource.name.as_str(), manifest.resource.version);
        let version = self.browse.offer(project, record, Some(installed))?;
        Some((project.name.clone(), version.version.clone()))
    }
}

fn question_texts(confirm: &Confirm) -> (String, String, &'static str) {
    match confirm {
        Confirm::Remove { folder, title, .. } => (
            format!("Remove {title}?"),
            format!("The folder {folder} goes to the system's trash, and its entry leaves the list."),
            "Move to the trash",
        ),
        Confirm::Reset(a) => crate::mods_reset::texts(a),
        Confirm::Delete { folder, why } => (
            format!("Delete {folder} for good?"),
            format!("The system's trash is not available here ({why}). Deleting cannot be undone."),
            "Delete permanently",
        ),
        Confirm::Replace { name, installed, .. } => (
            format!("Replace {name} {installed}?"),
            "A package of this name is installed. The installed version goes to the system's trash (where there is \
             none, it is deleted), the new one takes its place in the list."
                .to_string(),
            "Replace",
        ),
    }
}

fn remarks(ui: &mut Ui, remarks: &mod_list::Remarks) {
    egui::CollapsingHeader::new(format!("Remarks of the install ({})", remarks.count)).id_salt("install-remarks").show(
        ui,
        |ui| {
            egui::ScrollArea::vertical().id_salt("install-remarks-list").max_height(220.0).show(ui, |ui| {
                for r in &remarks.kept {
                    ui.label(RichText::new(ssx_core::text::Text::new(r).into_string()).color(theme::TEXT_SOFT));
                }
                if remarks.count > remarks.kept.len() {
                    widgets::note(ui, &format!("… and {} more", remarks.count - remarks.kept.len()));
                }
            });
        },
    );
}

pub(super) fn below_mods(app: &Path, text: &str) -> String {
    let mods = format!("{}{}", app.join(MODS_DIR).display(), std::path::MAIN_SEPARATOR);
    text.replace(&mods, "")
}

struct ModItem<'a> {
    app: &'a Path,
    row: &'a ModFolder,
    skipped: Option<String>,
    update: bool,
    busy: bool,
    selected: bool,
}

fn mod_item(ui: &mut Ui, id: egui::Id, item: ModItem<'_>) -> rows::ItemResponse {
    let ModItem { app, row, skipped, update, busy, selected } = item;
    let title = title_of(row);
    let usable = row.package.is_ok();
    let meta = match &row.package {
        Ok(m) => {
            let r = &m.resource;
            let kind = format!("{:?}", r.kind).to_lowercase();
            format!("{}  ·  {kind}  ·  priority {}", r.version, r.priority)
        }
        Err(_) => "cannot be used".to_owned(),
    };
    let chip = match (&row.package, row.enabled, &skipped, update) {
        (Err(_), _, _, _) => ("UNUSABLE", theme::ERROR),
        (_, true, _, true) => ("UPDATE", theme::WARN),
        (Ok(_), true, Some(_), _) => ("SKIPPED", theme::WARN),
        (Ok(_), true, None, _) => ("ON", theme::GOOD),
        (Ok(_), false, _, _) => ("OFF", theme::TEXT_DIM),
    };
    let item = Item {
        switch: Some(row.enabled),
        name: &title,
        meta: &meta,
        line: None,
        icon: None,
        chip: Some(chip),
        enabled: !busy && (usable || row.enabled),
        selected,
    };
    rows::item(ui, id, item, || mod_detail(app, row, &title, skipped))
}

fn mod_detail(app: &Path, row: &ModFolder, title: &str, skipped: Option<String>) -> Detail {
    let mut d = Detail::new(title);
    match &row.package {
        Ok(m) => {
            let r = &m.resource;
            if !r.description.is_empty() {
                d = d.text(ssx_core::text::shown_max(&r.description.replace(['\n', '\t'], " "), 512).to_string());
            }
            let mut kinds = std::collections::BTreeMap::new();
            for id in m.content_ids() {
                *kinds.entry(id.kind()).or_insert(0usize) += 1;
            }
            let content: Vec<String> = kinds.iter().map(|(k, n)| format!("{k} ×{n}")).collect();
            let authors = match r.authors.is_empty() {
                true => "no authors named".to_string(),
                false => ssx_core::text::shown_max(&r.authors.join(", "), 512).to_string(),
            };
            d = d
                .fact("VERSION", r.version.to_string())
                .fact("BY", authors)
                .fact("TYPE", format!("{:?}", r.kind).to_lowercase())
                .fact("PRIORITY", r.priority.to_string())
                .fact("FOLDER", ssx_core::text::shown_max(&row.folder, 256).to_string());
            if !content.is_empty() {
                d = d.fact("CONTENT", content.join(", "));
            }
            if !m.patches.is_empty() {
                d = d.fact("PATCHES", m.patches.len().to_string());
            }
            if let Some(told) = m.told() {
                d = d.text(format!("What it can do: {told}"));
            }
            if !row.listed {
                d = d.text("New: off until switched on.");
            }
            let mut warnings = Vec::new();
            if m.gpu_code() {
                warnings.push(
                    "Contains GPU code: shader hooks run on your graphics card (client mods only; servers refuse \
                     them)."
                        .to_owned(),
                );
            }
            if m.actionscript() {
                warnings.push(
                    "Contains ActionScript: its screens run code in the game's menus, within the sandbox's caps \
                     (client mods only; servers refuse them)."
                        .to_owned(),
                );
            }
            if m.frontend_scripts() {
                warnings.push(
                    "Contains front-end Lua: it runs the menus' navigation, within the sandbox's caps (client mods \
                     only; servers refuse them)."
                        .to_owned(),
                );
            }
            if let Some(reason) = skipped {
                warnings.push(format!("Skipped by the game: {}", below_mods(app, &reason)));
            }
            if !warnings.is_empty() {
                d = d.warn(Some(warnings.join(" ")));
            }
        }
        Err(e) => {
            d = d
                .warn(Some(format!("Cannot be used: {}", below_mods(app, e))))
                .fact("FOLDER", ssx_core::text::shown_max(&row.folder, 256).to_string());
        }
    }
    d.applies(
        "Left / Right (a pad's D-pad) or a click on its switch turns it on or off; a click or Enter (a pad's A) \
         chooses it for the buttons under the list. The game reads the list at its next start.",
    )
}
