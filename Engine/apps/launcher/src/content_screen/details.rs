use std::path::Path;

use eframe::egui;
use ssx_assets::content::mods::{MODS_DIR, ModFolder};

use super::rows::{DLC, DLC_SKIPPED, MOD, TU, TU_SKIPPED, shown, title_of};
use super::{Pick, Pop, open_folder, picked};
use crate::app::Launcher;
use crate::mod_list::Confirm;
use crate::ui::ContentTab;
use crate::ui::shell::{self, Anchor, Opt};

// PORT(choice): the `⋯` and Install from file menus in the approved mockup's popover style (styles.css `.pop` / `.opt`,
// as the gear's quick actions: 250 wide), hung 6 below their button and right-aligned with it as the profile menu is;
// the mockup draws the `⋯` without a menu and its toolbar button without one. The console had no launcher.
const MENU_W: f32 = 250.0;
const MENU_GAP: f32 = 6.0;

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Move(usize, isize),
    Update(String, String),
    Reset(String),
    Remove(String),
    Forget(String),
    Open(std::path::PathBuf),
    Details(String),
    Install(Pick),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Details {
    pub title: String,
    pub tile: String,
    pub picture: Option<crate::ui::parts::Picture>,
    pub text: String,
    pub facts: Vec<(String, String)>,
    pub warnings: Vec<String>,
}

pub fn below_mods(app: &Path, text: &str) -> String {
    let mods = format!("{}{}", app.join(MODS_DIR).display(), std::path::MAIN_SEPARATOR);
    text.replace(&mods, "")
}

impl Launcher {
    pub(super) fn content_switch(&mut self, ctx: &egui::Context, id: &str, on: bool) {
        let app = self.app_dir.clone();
        if let Some(folder) = id.strip_prefix(MOD) {
            let at = self.mods.snapshot.as_ref().and_then(|s| s.rows.iter().position(|r| r.folder == folder));
            if let Some(i) = at
                && self.mods.set_enabled(&app, i, on)
            {
                self.refresh_mods(ctx);
            }
        } else if let Some(folder) = id.strip_prefix(DLC) {
            self.dlc.set_enabled(&self.dlc_root.clone(), folder, on);
            self.refresh_dlc(ctx);
        } else if let Some(folder) = id.strip_prefix(TU) {
            self.tu.set_enabled(folder, on);
            self.refresh_tu(ctx);
        }
    }

    pub(super) fn mod_update(&self, snapshot: &crate::mod_list::Snapshot, row: &ModFolder) -> Option<(String, String)> {
        let record = snapshot.records.get(&row.folder)?;
        let project = self.browse.index()?.project(&record.name)?;
        let manifest = row.package.as_ref().ok()?;
        let installed = (manifest.resource.name.as_str(), manifest.resource.version);
        let version = self.browse.offer(project, record, Some(installed))?;
        Some((project.name.clone(), version.version.clone()))
    }

    fn row_menu(&self, id: &str) -> Vec<(Opt, Act)> {
        let mut out = Vec::new();
        let details = |out: &mut Vec<(Opt, Act)>| out.push((Opt::new("Details").sep(), Act::Details(id.to_owned())));
        if let Some(folder) = id.strip_prefix(MOD) {
            let Some(s) = &self.mods.snapshot else { return out };
            let Some(i) = s.rows.iter().position(|r| r.folder == folder) else { return out };
            let row = &s.rows[i];
            let busy = self.mods.install.is_some() || self.browse.job.is_some();
            if !busy {
                if i > 0 {
                    out.push((Opt::new("Move up"), Act::Move(i, -1)));
                }
                if i + 1 < s.rows.len() {
                    out.push((Opt::new("Move down"), Act::Move(i, 1)));
                }
                if let Some((name, version)) = self.mod_update(s, row) {
                    out.push((Opt::new(format!("Update to {}", shown(&version, 64))), Act::Update(name, version)));
                }
                if row.package.is_err() && !row.present {
                    out.push((Opt::new("Forget"), Act::Forget(folder.to_owned())));
                } else {
                    if row.package.is_ok() {
                        out.push((Opt::new("Reset progress\u{2026}"), Act::Reset(folder.to_owned())));
                    }
                    out.push((Opt::new("Remove\u{2026}"), Act::Remove(id.to_owned())));
                }
            }
            if row.present {
                out.push((Opt::new("Open folder"), Act::Open(self.app_dir.join(MODS_DIR).join(folder))));
            }
            details(&mut out);
        } else if let Some(folder) = id.strip_prefix(DLC) {
            if self.dlc.install.is_none() {
                out.push((Opt::new("Remove"), Act::Remove(id.to_owned())));
            }
            out.push((Opt::new("Open folder"), Act::Open(self.dlc_root.join(folder))));
            details(&mut out);
        } else if let Some(folder) = id.strip_prefix(TU) {
            if self.tu.install.is_none() {
                out.push((Opt::new("Remove"), Act::Remove(id.to_owned())));
            }
            out.push((Opt::new("Open folder"), Act::Open(self.tu_root.join(folder))));
            details(&mut out);
        } else if id.starts_with(DLC_SKIPPED) || id.starts_with(TU_SKIPPED) {
            out.push((Opt::new("Forget"), Act::Forget(id.to_owned())));
        }
        out
    }

    fn install_menu(&self) -> Vec<(Opt, Act)> {
        match self.content_tab {
            ContentTab::Dlc => vec![
                (Opt::new("DLC .zip\u{2026}"), Act::Install(Pick::DlcZip)),
                (Opt::new("DLC folder\u{2026}"), Act::Install(Pick::DlcFolder)),
                (Opt::new("Title update .zip\u{2026}").sep(), Act::Install(Pick::TuZip)),
                (Opt::new("Title update folder\u{2026}"), Act::Install(Pick::TuFolder)),
                (Opt::new("Title update package\u{2026}"), Act::Install(Pick::TuPackage)),
            ],
            _ => vec![
                (Opt::new("Mod package (.zip)\u{2026}"), Act::Install(Pick::ModZip)),
                (Opt::new("Mod package folder\u{2026}"), Act::Install(Pick::ModFolder)),
            ],
        }
    }

    pub(super) fn content_pops(&mut self, ui: &egui::Ui) {
        let Some(pop) = self.redesign.content_pop.clone() else { return };
        let (menu, at, name) = match &pop {
            Pop::Row(id, at) => (self.row_menu(id), *at, "morepop"),
            Pop::Install(at) => (self.install_menu(), *at, "installpop"),
        };
        if menu.is_empty() {
            self.redesign.content_pop = None;
            return;
        }
        let opts: Vec<Opt> = menu.iter().map(|(o, _)| o.clone()).collect();
        let anchor = Anchor::TopRight(egui::pos2(at.max.x, at.max.y + MENU_GAP));
        let (chosen, closed) = shell::popover(ui, name, anchor, MENU_W, &opts, at);
        if chosen.is_some() || closed {
            self.redesign.content_pop = None;
        }
        if let Some((_, act)) = chosen.and_then(|i| menu.into_iter().nth(i)) {
            self.content_act(ui.ctx(), act);
        }
    }
}

impl Launcher {
    pub(super) fn remove_row(&mut self, ctx: &egui::Context, id: String) {
        self.content_act(ctx, Act::Remove(id));
    }

    fn content_act(&mut self, ctx: &egui::Context, act: Act) {
        let app = self.app_dir.clone();
        let big = self.data_ready.then(|| self.settings.big_root());
        let manifest = |s: &Self, folder: &str| {
            s.mods
                .snapshot
                .as_ref()
                .and_then(|s| s.rows.iter().find(|r| r.folder == folder))
                .and_then(|r| r.package.as_ref().ok())
                .cloned()
        };
        match act {
            Act::Move(i, step) => {
                if self.mods.move_row(&app, i, step) {
                    self.refresh_mods(ctx);
                }
            }
            Act::Update(name, version) => {
                let installed = self.mods.installed();
                let records = self.mods.records().cloned().unwrap_or_default();
                if let Err(e) = self.browse.request_install(&name, &version, &installed, &records) {
                    self.browse.message = Some((false, e));
                }
            }
            Act::Reset(folder) => {
                let row = self.mods.snapshot.as_ref().and_then(|s| s.rows.iter().find(|r| r.folder == folder));
                let title = row.map_or_else(|| folder.clone(), title_of);
                match manifest(self, &folder).map(|m| crate::mods_reset::ask(&app, &title, &m)) {
                    Some(Ok(asked)) => self.mods.confirm = Some(Confirm::Reset(Box::new(asked))),
                    Some(Err(why)) => self.mods.message = Some((false, format!("{title}: {why}"))),
                    None => self.mods.message = Some((false, format!("{folder}: its manifest does not read"))),
                }
            }
            Act::Remove(id) => {
                if let Some(folder) = id.strip_prefix(MOD) {
                    let row = self.mods.snapshot.as_ref().and_then(|s| s.rows.iter().find(|r| r.folder == folder));
                    let title = row.map_or_else(|| folder.to_owned(), title_of);
                    let owner = manifest(self, folder).as_ref().map(ssx_assets::profiles::reset::Owner::of);
                    self.mods.confirm = Some(Confirm::Remove { folder: folder.to_owned(), title, owner, reset: false });
                } else if let Some(folder) = id.strip_prefix(DLC) {
                    if self.dlc.remove(&self.dlc_root.clone(), folder, false) {
                        self.refresh_dlc(ctx);
                    }
                } else if let Some(folder) = id.strip_prefix(TU)
                    && self.tu.remove(&self.tu_root.clone(), folder, false)
                {
                    self.refresh_tu(ctx);
                }
            }
            Act::Forget(id) => {
                if let Some(folder) = id.strip_prefix(DLC_SKIPPED) {
                    if self.dlc.forget(&self.dlc_root.clone(), folder) {
                        self.refresh_dlc(ctx);
                    }
                } else if let Some(folder) = id.strip_prefix(TU_SKIPPED) {
                    if self.tu.forget(folder) {
                        self.refresh_tu(ctx);
                    }
                } else if self.mods.forget(&app, &id) {
                    self.refresh_mods(ctx);
                }
            }
            Act::Open(dir) => {
                if let Err(e) = open_folder(&dir) {
                    match self.content_tab {
                        ContentTab::Dlc => self.dlc.message = Some((false, e)),
                        _ => self.mods.message = Some((false, e)),
                    }
                }
            }
            Act::Details(id) => self.redesign.details = self.row_details(&id),
            Act::Install(pick) => {
                let Some(path) = picked(pick) else { return };
                match pick {
                    Pick::ModZip | Pick::ModFolder => self.mods.start_install(ctx, app, path, false),
                    Pick::DlcZip | Pick::DlcFolder => {
                        self.dlc.start_install(ctx, self.dlc_root.clone(), big, path, false);
                    }
                    Pick::TuZip | Pick::TuFolder | Pick::TuPackage => {
                        self.tu.start_install(ctx, self.dlc_root.clone(), big, path, false);
                    }
                }
            }
        }
    }

    pub(super) fn content_questions(&mut self, ui: &egui::Ui) {
        let ctx = ui.ctx().clone();
        if self.index_question(&ctx) {
            self.refresh_mods(&ctx);
        }
        if self.mods_question(&ctx) {
            self.refresh_mods(&ctx);
        }
        if self.dlc_question(&ctx, false) {
            self.refresh_dlc(&ctx);
        }
        if self.dlc_question(&ctx, true) {
            self.refresh_tu(&ctx);
        }
        self.details_dialog(&ctx);
    }

    fn index_question(&mut self, ctx: &egui::Context) -> bool {
        let asked_text = self.browse.ask.as_ref().map(|a| (a.title.clone(), a.lines.join("\n"), a.yes));
        let asked = asked_text.as_ref().map(|(title, text, yes)| crate::ui::widgets::Question {
            title,
            text,
            yes,
            yes_enabled: self.browse.job.is_none(),
        });
        match crate::ui::widgets::question(ctx, egui::Id::new("mods-index-confirm"), asked) {
            Some(true) => {
                let app = self.app_dir.clone();
                self.browse.confirm(ctx, app);
                true
            }
            Some(false) => {
                self.browse.cancel();
                false
            }
            None => false,
        }
    }
}

impl Launcher {
    fn mods_question(&mut self, ctx: &egui::Context) -> bool {
        use crate::ui::widgets;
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
        let confirm = &mut self.mods.confirm;
        let body = |ui: &mut egui::Ui| match confirm {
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
                crate::ui::dialog::line(ui, note, false);
                vec![r.id]
            }
            Some(Confirm::Reset(a)) => crate::mods_reset::body(ui, a),
            _ => Vec::new(),
        };
        let Some(yes) = widgets::question_with(ctx, egui::Id::new("mods-confirm"), asked, body) else {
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
                self.mods.start_install(ctx, app, package, true);
                false
            }
            None => false,
        }
    }

    fn dlc_question(&mut self, ctx: &egui::Context, tu: bool) -> bool {
        use crate::dlc_list::Confirm as C;
        let (confirm, busy) = match tu {
            true => (&self.tu.confirm, self.tu.install.is_some()),
            false => (&self.dlc.confirm, self.dlc.install.is_some()),
        };
        let what = if tu { "title update" } else { "package" };
        let texts = confirm.as_ref().map(|c| match c {
            C::Replace { name, folder, .. } => (
                format!("Replace {}?", shown(name, 256)),
                format!("The installed {what} {} is replaced by this one.", shown(folder, 256)),
                "Replace",
            ),
            C::Delete { folder, why } => (
                format!("Delete {} for good?", shown(folder, 256)),
                format!("The system's trash is not available here ({}). Deleting cannot be undone.", shown(why, 256)),
                "Delete permanently",
            ),
        });
        let asked = texts.as_ref().map(|(title, text, yes)| crate::ui::widgets::Question {
            title,
            text,
            yes,
            yes_enabled: !busy,
        });
        let id = egui::Id::new(if tu { "tu-confirm" } else { "dlc-confirm" });
        let Some(answer) = crate::ui::widgets::question(ctx, id, asked) else { return false };
        let (dlc_root, tu_root) = (self.dlc_root.clone(), self.tu_root.clone());
        let big = self.data_ready.then(|| self.settings.big_root());
        let page_confirm = if tu { self.tu.confirm.take() } else { self.dlc.confirm.take() };
        match (page_confirm.filter(|_| answer), tu) {
            (Some(C::Replace { source, .. }), false) => {
                self.dlc.start_install(ctx, dlc_root, big, source, true);
                false
            }
            (Some(C::Replace { source, .. }), true) => {
                self.tu.start_install(ctx, dlc_root, big, source, true);
                false
            }
            (Some(C::Delete { folder, .. }), false) => self.dlc.remove(&dlc_root, &folder, true),
            (Some(C::Delete { folder, .. }), true) => self.tu.remove(&tu_root, &folder, true),
            (None, _) => false,
        }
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

impl Launcher {
    fn row_details(&self, id: &str) -> Option<Details> {
        if let Some(folder) = id.strip_prefix(MOD) {
            let s = self.mods.snapshot.as_ref()?;
            let row = s.rows.iter().find(|r| r.folder == folder)?;
            let skipped =
                row.enabled.then(|| s.report.as_ref()?.skipped.iter().find(|k| k.folder == row.folder)).flatten();
            let title = title_of(row);
            let tile = super::rows::tile(&title);
            let mut d = Details { title, tile, picture: self.mod_picture(s, row), ..Details::default() };
            match &row.package {
                Ok(m) => {
                    let r = &m.resource;
                    d.text = shown(&r.description, 512);
                    let mut kinds = std::collections::BTreeMap::new();
                    for id in m.content_ids() {
                        *kinds.entry(id.kind()).or_insert(0usize) += 1;
                    }
                    let authors = match r.authors.is_empty() {
                        true => "no authors named".to_owned(),
                        false => shown(&r.authors.join(", "), 512),
                    };
                    d.facts.push(("Version".into(), r.version.to_string()));
                    d.facts.push(("By".into(), authors));
                    d.facts.push(("Type".into(), super::rows::kind_name(r.kind).to_owned()));
                    d.facts.push(("Priority".into(), r.priority.to_string()));
                    d.facts.push(("Folder".into(), shown(&row.folder, 256)));
                    if !kinds.is_empty() {
                        let content: Vec<String> = kinds.iter().map(|(k, n)| format!("{k} \u{d7}{n}")).collect();
                        d.facts.push(("Content".into(), content.join(", ")));
                    }
                    if !m.patches.is_empty() {
                        d.facts.push(("Patches".into(), m.patches.len().to_string()));
                    }
                    if let Some(told) = m.told() {
                        d.facts.push(("Can".into(), told));
                    }
                    if !row.listed {
                        d.facts.push(("State".into(), "New: off until switched on.".into()));
                    }
                    if m.gpu_code() {
                        d.warnings.push("Contains GPU code: shader hooks run on your graphics card (client mods only; servers refuse them).".into());
                    }
                    if m.actionscript() {
                        d.warnings.push("Contains ActionScript: its screens run code in the game's menus, within the sandbox's caps (client mods only; servers refuse them).".into());
                    }
                    if m.frontend_scripts() {
                        d.warnings.push("Contains front-end Lua: it runs the menus' navigation, within the sandbox's caps (client mods only; servers refuse them).".into());
                    }
                    if let Some(k) = skipped {
                        d.warnings.push(format!(
                            "Skipped by the game: {}",
                            shown(&below_mods(&self.app_dir, &k.reason), 1024)
                        ));
                    }
                }
                Err(e) => {
                    d.facts.push(("Folder".into(), shown(&row.folder, 256)));
                    d.warnings.push(format!("Cannot be used: {}", shown(&below_mods(&self.app_dir, e), 1024)));
                }
            }
            return Some(d);
        }
        if let Some(folder) = id.strip_prefix(DLC) {
            let s = self.dlc.snapshot.as_ref()?;
            let p = s.set.packages.iter().find(|p| p.folder == folder)?;
            let version = p.content_version.map_or_else(|| "-".to_owned(), |v| v.to_string());
            let mount = p.mount_version().map_or_else(|| "-".to_owned(), |v| v.to_string());
            let mut d = Details {
                title: shown(p.display_name(), 256),
                text: format!(
                    "Read in {:.2} s. The packages load oldest first \u{2014} contentVersion, then mountversion \u{2014} so the newer \
                     one wins a path two provide (the Japan Pack over the Presell Pack). A package is the game's base \
                     content: it is not a mod.",
                    s.seconds
                ),
                ..Details::default()
            };
            d.facts.push(("Package".into(), shown(&p.info.name, 128)));
            d.facts.push(("Version".into(), format!("contentVersion {version}, mountversion {mount}")));
            d.facts.push(("Folder".into(), shown(&p.folder, 128)));
            if let Some(unique) = &p.unique_dlc_id {
                d.facts.push(("Id".into(), format!("uniqueDlcId {}", shown(unique, 32))));
            }
            match (&p.damaged, p.ready) {
                (Some(why), _) => d
                    .warnings
                    .push(format!("Damaged, not loaded: its vaults do not decode ({why}); install the package again.")),
                (None, false) => d.warnings.push("Its data folder is missing: install the package again.".into()),
                (None, true) => {}
            }
            return Some(d);
        }
        let folder = id.strip_prefix(TU)?;
        let s = self.tu.snapshot.as_ref()?;
        let e = s.set.entries.iter().find(|e| e.folder == folder)?;
        let applied = s.set.mounted().is_some_and(|m| m.folder == e.folder);
        let mut text = format!(
            "Read in {:.2} s. One update applies: the newest switched on. Its files answer before the DLC packages and \
             the disc; the other installed updates stay off. 3.02 (July 2012) brings a patch of the front end, the \
             objective scripts, the localisation databases and a New Zealand track fix; 1.02 (February 2012) is a \
             code-only build.",
            s.seconds
        );
        if applied {
            text += " Applied: its files answer before the DLC packages and the disc.";
        } else if !e.enabled {
            text += " Off: the switched-on update applies instead.";
        }
        let patch = match e.has_patch {
            true => format!("patch0.big, {} members", e.members),
            false => "no patch0.big (code-only)".to_owned(),
        };
        let mut d = Details { title: shown(e.display_name(), 256), text, ..Details::default() };
        d.facts.push(("XEX".into(), e.version_text()));
        d.facts.push(("Build".into(), e.build_date.to_string()));
        d.facts.push(("Patch".into(), patch));
        d.facts.push(("Folder".into(), shown(&e.folder, 128)));
        if !e.ready {
            d.warnings.push("Its extracted data is missing: install the package again.".into());
        }
        Some(d)
    }

    fn details_dialog(&mut self, ctx: &egui::Context) {
        let Some(d) = &self.redesign.details else { return };
        let close = egui::Id::new("details close");
        let buttons = [(crate::ui::settings::table::Button::new("Close"), close)];
        let out = crate::ui::dialog::show(ctx, egui::Id::new("details"), &d.title, &d.text, &buttons, |ui, _room| {
            tile(ui, &d.tile, d.picture);
            facts(ui, &d.facts, &d.warnings);
        });
        if out.clicked.is_some() || out.closed {
            self.redesign.details = None;
        }
    }
}

// PORT(choice): a row's facts in its details dialog, each name a `.label` (500 11 px Geist Mono, .09em, upper case,
// --fg-3) 96 wide beside its value (13 px / 1.5 --fg-2), a warning 13 px / 1.5 --gold, 10 above them; the mockup has
// no such dialog (the facts stood in the details panel before the redesign). The console had no launcher.
const FACT_LABEL: crate::ui::css::Type = crate::ui::css::Type::mono(500, 11.0).spacing(0.99).upper();
const FACT_TEXT: crate::ui::css::Type = crate::ui::css::Type::sans(400, 13.0).line(19.5);
const FACT_LABEL_W: f32 = 96.0;
const FACTS_TOP: f32 = 10.0;

// PORT(choice): a mod's details dialog shows the row's `.tile` (44 × 44, r 8: its project's icon, or its initials) 10
// below the text, above the facts; the mockup has no such dialog. The console had no launcher.
const TILE_TOP: f32 = 10.0;

fn tile(ui: &mut egui::Ui, initials: &str, picture: Option<crate::ui::parts::Picture>) {
    if initials.is_empty() && picture.is_none() {
        return;
    }
    use crate::ui::parts::{TILE_SIDE, tile};
    ui.add_space(TILE_TOP);
    let (r, _) = ui.allocate_exact_size(egui::vec2(TILE_SIDE, TILE_SIDE), egui::Sense::hover());
    tile(ui.painter(), r.min, initials, picture);
}

fn facts(ui: &mut egui::Ui, facts: &[(String, String)], warnings: &[String]) {
    use crate::ui::css::{self, Block};
    use crate::ui::style::{FG_2, FG_3, GOLD};
    let ctx = ui.ctx().clone();
    let w = crate::ui::dialog::INNER_W;
    if !facts.is_empty() || !warnings.is_empty() {
        ui.add_space(FACTS_TOP);
    }
    for (label, value) in facts {
        let h = css::paragraph_height(&ctx, value, &FACT_TEXT, w - FACT_LABEL_W, None);
        let (r, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
        let painter = ui.painter().clone();
        let top = r.min.y + (FACT_TEXT.line_height() - css::line_height(&ctx, label, &FACT_LABEL)) / 2.0;
        css::text(&painter, "fact.label", egui::pos2(r.min.x, top), label, &FACT_LABEL, FG_3);
        let block = Block { at: egui::pos2(r.min.x + FACT_LABEL_W, r.min.y), width: w - FACT_LABEL_W, max_lines: None };
        css::paragraph(&painter, "fact.value", block, value, &FACT_TEXT, FG_2);
    }
    for warning in warnings {
        let h = css::paragraph_height(&ctx, warning, &FACT_TEXT, w, None);
        let (r, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
        css::paragraph(
            ui.painter(),
            "fact.warn",
            Block { at: r.min, width: w, max_lines: None },
            warning,
            &FACT_TEXT,
            GOLD,
        );
    }
}
