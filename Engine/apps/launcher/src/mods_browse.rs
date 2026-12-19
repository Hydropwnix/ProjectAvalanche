use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui;
use ssx_modindex::{Channel, Contains, Media, Project, ProjectType};

use crate::jobs::Background;
use crate::markdown::{self, Markdown};
use crate::mod_list::{self, InstallFail};
use crate::mods_entries::{self, Counts, Entry, Query, Sort, View};
use crate::mods_index::{self, Loaded, Queue, Textures};
use crate::mods_plan::{Installed, Plan};
use crate::mods_record::{Record, Records};
use crate::update::Progress;
use crate::update::download::{self, Source};

pub const MOD_MAX_BYTES: u64 = 1 << 31;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub title: String,
    pub lines: Vec<String>,
    pub yes: &'static str,
}

pub enum Outcome {
    Done(Vec<String>),
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct ListState {
    pub kind: Option<ProjectType>,
    pub query: Query,
    pub sort: Option<Sort>,
    pub view: View,
    pub page: usize,
    pub show_more: bool,
    version: u64,
}

impl Default for ListState {
    fn default() -> Self {
        ListState {
            kind: None,
            query: Query::default(),
            sort: None,
            view: View::List,
            page: 1,
            show_more: false,
            version: 0,
        }
    }
}

impl ListState {
    pub fn sort(&self) -> Sort {
        Sort::used(self.sort, &self.query)
    }

    pub fn noun(&self) -> String {
        match self.kind {
            None => "mods".to_string(),
            Some(kind) => mods_entries::type_info(kind).1.to_lowercase(),
        }
    }

    fn changed(&mut self) {
        self.version = self.version.wrapping_add(1);
        self.page = 1;
    }

    pub fn set_kind(&mut self, kind: Option<ProjectType>) {
        if self.kind != kind {
            self.kind = kind;
            self.changed();
        }
    }

    pub fn set_view(&mut self, view: View) {
        self.view = view;
    }

    pub fn set_sort(&mut self, sort: Option<Sort>) {
        self.sort = sort;
        self.changed();
    }

    pub fn set_q(&mut self, q: String) {
        let q = q.trim().chars().take(100).collect::<String>();
        if self.query.q != q {
            self.query.q = q;
            self.changed();
        }
    }

    pub fn toggle_contains(&mut self, c: Contains) {
        toggled(&mut self.query.contains, c);
        self.changed();
    }

    pub fn set_online(&mut self, online: Option<ssx_modindex::Online>) {
        self.query.online = online;
        self.changed();
    }

    pub fn toggle_without(&mut self, n: ssx_modindex::Need) {
        toggled(&mut self.query.without, n);
        self.changed();
    }

    pub fn toggle_category(&mut self, c: ssx_modindex::Category) {
        toggled(&mut self.query.categories, c);
        self.changed();
    }

    pub fn set_open(&mut self, open: bool) {
        self.query.open = open;
        self.changed();
    }

    pub fn clear_filters(&mut self) {
        self.query.clear();
        self.changed();
    }

    pub fn set_page(&mut self, page: usize) {
        self.page = page.max(1);
    }

    pub fn toggle_more(&mut self) {
        self.show_more = !self.show_more;
    }
}

fn toggled<T: PartialEq>(list: &mut Vec<T>, value: T) {
    match list.iter().position(|v| *v == value) {
        Some(at) => {
            list.remove(at);
        }
        None => list.push(value),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProjectTab {
    #[default]
    Overview,
    Gallery,
    Versions,
    Changelog,
}

impl ProjectTab {
    pub fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Gallery => "Gallery",
            Self::Versions => "Versions",
            Self::Changelog => "Changelog",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ProjectState {
    pub name: String,
    pub tab: ProjectTab,
    pub lightbox: Option<usize>,
    pub readme: Option<Markdown>,
    pub notes: Vec<(String, Markdown)>,
    pub opener: Option<egui::Id>,
    pub lightbox_opened: bool,
}

struct Computed {
    version: u64,
    hits: Vec<usize>,
    counts: Counts,
}

#[derive(Default)]
pub struct Browse {
    pub loaded: Option<Loaded>,
    loading: Option<Background<Result<Loaded, String>>>,
    pub error: Option<String>,
    entries: Vec<Entry>,
    pub list: ListState,
    pub project: Option<ProjectState>,
    pub sort_menu: bool,
    pub sort_menu_opened: bool,
    pub sort_id: Option<egui::Id>,
    pub channel: BTreeMap<String, Channel>,
    pub textures: Textures,
    queue: Queue,
    pub message: Option<(bool, String)>,
    pub job: Option<Background<Outcome>>,
    pub progress: Arc<Mutex<Progress>>,
    pub ask: Option<Ask>,
    pending: Option<Plan>,
    lookup: Option<String>,
    computed: Option<Computed>,
}

impl Browse {
    pub fn ensure_started(&mut self, ctx: &egui::Context) {
        if self.loaded.is_some() || self.loading.is_some() || self.error.is_some() {
            return;
        }
        self.loading = Some(mods_index::start_load(ctx));
    }

    pub fn refresh(&mut self, ctx: &egui::Context) {
        self.loaded = None;
        self.entries.clear();
        self.computed = None;
        self.project = None;
        self.error = None;
        self.loading = Some(mods_index::start_load(ctx));
        self.message = None;
    }

    pub fn busy(&self) -> bool {
        self.loading.is_some() || self.job.is_some()
    }

    pub fn loading(&self) -> bool {
        self.loading.is_some()
    }

    pub fn working(&self) -> bool {
        self.busy() || self.pictures_waiting()
    }

    pub fn pictures_waiting(&self) -> bool {
        self.queue.busy() || self.queue.waiting() > 0
    }

    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        let mut installed = false;
        if let Some(result) = self.loading.as_ref().and_then(Background::take) {
            self.loading = None;
            match result {
                Ok(loaded) => {
                    self.entries = mods_entries::entries(&loaded.index);
                    self.loaded = Some(loaded);
                    self.computed = None;
                    self.error = None;
                    if let Some(name) = self.lookup.take() {
                        self.open(name);
                    }
                }
                Err(e) => self.error = Some(e),
            }
        }
        if let Some(outcome) = self.job.as_ref().and_then(Background::take) {
            self.job = None;
            installed = true;
            match outcome {
                Outcome::Done(lines) => self.message = Some((true, lines.join("\n"))),
                Outcome::Failed(e) => self.message = Some((false, e)),
            }
        }
        if let Some((file, result)) = self.queue.poll() {
            match result {
                Ok(picture) => self.textures.insert(ctx, &file, picture),
                Err(e) => {
                    self.textures.refuse(&file);
                    if self.message.is_none() {
                        self.message = Some((false, format!("A picture of the index was not used: {e}")));
                    }
                }
            }
        }
        if let Some(loaded) = &self.loaded {
            let addresses = loaded.addresses.clone();
            self.queue.start_next(ctx, &addresses);
        }
        installed
    }

    pub fn want_picture(&mut self, media: &Media) {
        self.queue.want(&self.textures, &media.file, media);
    }

    pub fn index(&self) -> Option<&ssx_modindex::Index> {
        self.loaded.as_ref().map(|l| &l.index)
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn site_note(&self) -> Option<&str> {
        self.loaded.as_ref().and_then(|l| l.site_note.as_deref())
    }

    pub fn hit_count(&self) -> usize {
        self.computed.as_ref().map_or(0, |c| c.hits.len())
    }

    pub fn counts(&self) -> Counts {
        self.computed.as_ref().map(|c| c.counts.clone()).unwrap_or_default()
    }

    pub fn refresh_list(&mut self) {
        let version = self.list.version;
        if self.computed.as_ref().is_some_and(|c| c.version == version) {
            return;
        }
        if self.entries.is_empty() {
            self.computed = None;
            return;
        }
        let computed = self.compute(version);
        self.computed = Some(computed);
    }

    fn compute(&self, version: u64) -> Computed {
        let type_entries: Vec<usize> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| self.list.kind.is_none_or(|k| e.kind == k))
            .map(|(i, _)| i)
            .collect();
        let scored: Vec<usize> = type_entries
            .iter()
            .copied()
            .filter(|&i| mods_entries::score(&self.entries[i], &self.list.query.q) > 0)
            .collect();
        let mut hits: Vec<(usize, u64)> = scored
            .iter()
            .copied()
            .filter(|&i| mods_entries::passes(&self.entries[i], &self.list.query, None))
            .map(|i| (i, mods_entries::score(&self.entries[i], &self.list.query.q)))
            .collect();
        mods_entries::sort_hits(&mut hits, &self.entries, self.list.sort());
        let all: Vec<&Entry> = type_entries.iter().map(|&i| &self.entries[i]).collect();
        let hits_now: Vec<&Entry> = scored.iter().map(|&i| &self.entries[i]).collect();
        let counts = mods_entries::counts(&all, &hits_now, &self.list.query);
        Computed { version, hits: hits.into_iter().map(|(i, _)| i).collect(), counts }
    }

    pub fn page_count(&self) -> usize {
        self.computed.as_ref().map_or(1, |c| c.hits.len().div_ceil(mods_entries::PAGE_SIZE).max(1))
    }

    pub fn page_hits(&self) -> Vec<usize> {
        let Some(c) = &self.computed else { return Vec::new() };
        let page = self.list.page.min(self.page_count());
        let from = (page - 1) * mods_entries::PAGE_SIZE;
        c.hits.iter().copied().skip(from).take(mods_entries::PAGE_SIZE).collect()
    }

    pub fn type_counts(&self) -> Vec<(Option<ProjectType>, usize)> {
        let mut out = vec![(None, self.entries.len())];
        for (kind, _) in mods_entries::type_tabs() {
            out.push((Some(kind), self.entries.iter().filter(|e| e.kind == kind).count()));
        }
        out
    }

    pub fn open_project(&mut self, name: &str) {
        let state = {
            let Some(loaded) = &self.loaded else { return };
            let Some(p) = loaded.index.project(name) else { return };
            let repo = markdown::Repo { full_name: &p.repo.full_name, branch: &p.repo.default_branch };
            let text = loaded.site.as_ref().and_then(|s| s.get(name));
            let readme = text.and_then(|t| t.readme.as_deref()).map(|md| markdown::render(md, repo, 2));
            let mut notes = Vec::new();
            if let Some(t) = text {
                for v in &p.versions {
                    if let Some(md) = t.notes.get(&v.version) {
                        notes.push((v.version.clone(), markdown::render(md, repo, 4)));
                    }
                }
            }
            ProjectState {
                name: name.to_string(),
                tab: ProjectTab::default(),
                lightbox: None,
                readme,
                notes,
                opener: None,
                lightbox_opened: false,
            }
        };
        self.project = Some(state);
    }

    pub fn close_project(&mut self) -> bool {
        self.project.take().is_some()
    }

    pub fn project(&self) -> Option<&ProjectState> {
        self.project.as_ref()
    }

    pub fn project_tabs(&self) -> Vec<ProjectTab> {
        let mut out = vec![ProjectTab::Overview];
        if self.current_project().is_some_and(|p| !p.gallery.is_empty()) {
            out.push(ProjectTab::Gallery);
        }
        out.push(ProjectTab::Versions);
        if self.project.as_ref().is_some_and(|s| !s.notes.is_empty()) {
            out.push(ProjectTab::Changelog);
        }
        out
    }

    pub fn current_project(&self) -> Option<&Project> {
        let name = &self.project.as_ref()?.name;
        self.index()?.project(name)
    }

    pub fn open(&mut self, name: String) {
        let listed = self.index().and_then(|i| i.project(&name)).map(|p| p.name.clone());
        match listed {
            Some(listed) => self.open_project(&listed),
            None => {
                self.project = None;
                self.message = Some((
                    false,
                    format!(
                        "No mod named {} is listed in the index.",
                        ssx_core::text::quoted_max(&name, ssx_core::text::VALUE_CHARS)
                    ),
                ));
            }
        }
    }

    pub fn open_link(&mut self, ctx: &egui::Context, name: &str) {
        let listed = self.index().and_then(|i| i.project(name)).map(|p| p.name.clone());
        if let Some(listed) = listed {
            self.open_project(&listed);
            return;
        }
        self.lookup = Some(name.to_string());
        if self.error.is_some() {
            self.message = Some((false, format!("{name} cannot be looked up: the index could not be read.")));
            return;
        }
        self.ensure_started(ctx);
    }

    pub fn follow(&self, project: &Project, record: Option<&Record>) -> Channel {
        if let Some(channel) = self.channel.get(&project.name) {
            return *channel;
        }
        match record.map(|r| r.channel.as_str()) {
            Some("beta") => Channel::Beta,
            _ => Channel::Release,
        }
    }

    pub fn set_channel(&mut self, project: &str, channel: Channel) {
        self.channel.insert(project.to_string(), channel);
    }

    pub fn chosen_version<'a>(
        &self,
        project: &'a Project,
        record: Option<&Record>,
    ) -> Option<&'a ssx_modindex::Version> {
        project.newest(self.follow(project, record)).or_else(|| project.versions.first())
    }

    pub fn installed_state(&self, mods: &crate::mod_list::ModsPage, project: &Project) -> InstalledState {
        let Some(records) = mods.records() else { return InstalledState::No };
        let Some(record) = records.of_project(&project.name) else { return InstalledState::No };
        let manifest = mods
            .snapshot
            .as_ref()
            .and_then(|s| s.rows.iter().find(|r| r.folder.eq_ignore_ascii_case(&record.folder)))
            .and_then(|r| r.package.as_ref().ok());
        let Some(manifest) = manifest else { return InstalledState::No };
        let installed = (manifest.resource.name.as_str(), manifest.resource.version);
        if installed.0 != record.name || installed.1.to_string() != record.version {
            return InstalledState::No;
        }
        match self.offer(project, record, Some(installed)) {
            Some(v) => InstalledState::Update(v.version.clone()),
            None => InstalledState::Version(record.version.clone()),
        }
    }

    pub fn offer<'a>(
        &self,
        project: &'a Project,
        record: &Record,
        installed: Option<(&str, ssx_content::version::Version)>,
    ) -> Option<&'a ssx_modindex::Version> {
        if project.repo.id != record.repo_id {
            return None;
        }
        let (name, version) = installed?;
        if name != record.name || version.to_string() != record.version {
            return None;
        }
        let candidate = project.newest(self.follow(project, Some(record)))?;
        let newer: ssx_content::version::Version = candidate.version.parse().ok()?;
        (newer > version).then_some(candidate)
    }

    pub fn request_install(
        &mut self,
        project: &str,
        version: &str,
        installed: &Installed,
        records: &Records,
    ) -> Result<(), String> {
        let (project, version) = {
            let index = self.index().ok_or("the index is not loaded")?;
            let p = index.project(project).ok_or("the project is not in the index")?;
            let v = p.versions.iter().find(|v| v.version == version).ok_or("the version is not in the index")?;
            (p.clone(), v.clone())
        };
        let plan = match self.index() {
            Some(index) => crate::mods_plan::resolve(index, &project, &version, installed),
            None => Err(vec!["the index is not loaded".to_string()]),
        }
        .map_err(|problems| {
            format!("{} {} is not installed:\n{}", project.title, version.version, problems.join("\n"))
        })?;
        let mut lines = Vec::new();
        for item in &plan.items {
            let v = &item.version;
            let mut facts = Vec::new();
            facts.push(format!("Contains: {}", names_of(&v.contains)));
            facts.push(format!("The ride: {}", ride_of(v)));
            facts.push(format!("Needs: {}", needs_of(v)));
            if let Some(old) = installed.version(&item.project) {
                facts.push(format!("Replaces {old}, installed now"));
            }
            lines.push(format!(
                "{} {} — {}\n  {}",
                item.project,
                v.version,
                size_text(v.asset.size),
                facts.join("\n  ")
            ));
        }
        let deps = plan.items.len().saturating_sub(1);
        let mut text = lines.join("\n\n");
        text.push_str("\n\n");
        if deps == 0 {
            text.push_str("Nothing else is needed. ");
        } else {
            text.push_str(&format!("{} ", more_packages(deps)));
        }
        text.push_str(&format!(
            "{} in all, downloaded from GitHub and checked against the index.",
            size_text(plan.bytes())
        ));
        if let Some(record) = records.get(&project.name)
            && record.repo_id == project.repo.id
        {
            text.push_str(&format!("\nThe installed {} is replaced; it goes to the trash.", record.version));
        }
        self.ask = Some(Ask {
            title: format!("Install {} {}?", project.title, version.version),
            lines: vec![text],
            yes: if deps == 0 { "Install" } else { "Install the set" },
        });
        self.pending = Some(plan);
        Ok(())
    }

    pub fn confirm(&mut self, ctx: &egui::Context, app_dir: PathBuf) {
        let (Some(plan), Some(loaded)) = (self.pending.take(), self.loaded.clone()) else {
            self.ask = None;
            return;
        };
        self.ask = None;
        self.message = None;
        if let Ok(mut p) = self.progress.lock() {
            *p = Progress { fraction: 0.0, detail: "Starting the downloads…".into() };
        }
        let progress = self.progress.clone();
        let c = ctx.clone();
        let source = match download::source() {
            Ok(source) => source,
            Err(e) => {
                self.message = Some((false, e));
                return;
            }
        };
        self.job = Some(Background::spawn(ctx, move || {
            run_install((&source, &mods_index::Ureq), &app_dir, &loaded, &plan, &progress, &c)
        }));
    }

    pub fn cancel(&mut self) {
        self.ask = None;
        self.pending = None;
    }

    pub fn progress(&self) -> Progress {
        self.progress.lock().map(|p| p.clone()).unwrap_or_default()
    }
}

pub fn names_of<T: std::fmt::Display>(items: &[T]) -> String {
    if items.is_empty() {
        return "nothing named".to_string();
    }
    items.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
}

pub fn ride_of(v: &ssx_modindex::Version) -> &'static str {
    match v.online {
        ssx_modindex::Online::Looks => "looks only",
        ssx_modindex::Online::Ride => "changes the ride",
    }
}

pub fn needs_of(v: &ssx_modindex::Version) -> String {
    if v.needs.is_empty() {
        return "nothing that runs on your computer".to_string();
    }
    let mut out = Vec::new();
    for need in &v.needs {
        out.push(match need {
            ssx_modindex::Need::ClientScripts => "client scripts (its own code runs in the game)",
            ssx_modindex::Need::ShaderCode => "shader code (it runs on your graphics card)",
            ssx_modindex::Need::Actionscript => "ActionScript menus (its screens run code in the game's menus)",
        });
    }
    out.join("; ").to_string()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstalledState {
    No,
    Version(String),
    Update(String),
}

pub fn size_text(bytes: u64) -> String {
    let kb = bytes as f64 / 1e3;
    if bytes < 1_000_000 {
        if kb < 10.0 {
            return format!("{kb:.1} kB");
        }
        let whole = kb.round();
        if whole < 1000.0 {
            return format!("{whole:.0} kB");
        }
    }
    format!("{:.1} MB", bytes as f64 / 1e6)
}

pub fn more_packages(n: usize) -> String {
    match n {
        1 => "1 more package comes with it, in dependency order.".to_string(),
        n => format!("{n} more packages come with it, in dependency order."),
    }
}

fn fresh_dir(app_dir: &Path) -> Result<PathBuf, String> {
    for n in 0..1_000u32 {
        let dir = app_dir.join(format!(".mods-index-{}-{n}", std::process::id()));
        match crate::update::private_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("cannot make a folder in {}: {e}", app_dir.display())),
        }
    }
    Err(format!("cannot make a folder in {}: too many leftovers", app_dir.display()))
}

pub fn run_install(
    (source, media): (&dyn Source, &dyn mods_index::Http),
    app_dir: &Path,
    loaded: &Loaded,
    plan: &Plan,
    progress: &Arc<Mutex<Progress>>,
    ctx: &egui::Context,
) -> Outcome {
    let dir = match fresh_dir(app_dir) {
        Ok(dir) => dir,
        Err(e) => return Outcome::Failed(e),
    };
    let outcome = install_in(source, app_dir, loaded, plan, progress, ctx, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    let notes = keep_icons(media, app_dir, loaded, plan);
    match outcome {
        Outcome::Done(mut lines) => {
            lines.extend(notes);
            Outcome::Done(lines)
        }
        Outcome::Failed(e) => {
            for note in notes {
                ssx_core::eprintln!("mod icons: {note}");
            }
            Outcome::Failed(e)
        }
    }
}

fn keep_icons(http: &dyn mods_index::Http, app_dir: &Path, loaded: &Loaded, plan: &Plan) -> Vec<String> {
    let (records, _why) = Records::read(app_dir);
    let keep = records.repo_ids();
    let mut notes = Vec::new();
    for item in &plan.items {
        let Some(project) = loaded.index.project(&item.project) else { continue };
        let Some(icon) = &project.icon else { continue };
        let recorded = records
            .of_project(&project.name)
            .is_some_and(|r| r.repo_id == project.repo.id && r.version == item.version.version);
        if !recorded {
            continue;
        }
        let kept = crate::mod_icons::fetch_and_keep(http, &loaded.addresses, app_dir, (project.repo.id, icon), &keep);
        match kept {
            Ok((_, None)) => {}
            Ok((_, Some(why))) | Err(why) => {
                notes.push(format!("(the icon of {} is not kept: {why})", ssx_core::text::quoted(&project.title)));
            }
        }
    }
    notes
}

fn install_in(
    source: &dyn Source,
    app_dir: &Path,
    loaded: &Loaded,
    plan: &Plan,
    progress: &Arc<Mutex<Progress>>,
    ctx: &egui::Context,
    dir: &Path,
) -> Outcome {
    let mut zips = Vec::with_capacity(plan.items.len());
    for (i, item) in plan.items.iter().enumerate() {
        if let Ok(mut p) = progress.lock() {
            p.detail = format!("{} {}: downloading…", item.project, item.version.version);
        }
        let file = format!("{i}.zip");
        let wanted = download::Wanted {
            url: &item.version.asset.url,
            size: item.version.asset.size,
            sha256: item.version.asset.sha256,
            cap: MOD_MAX_BYTES,
            dir,
            file: &file,
        };
        let zip = match download::fetch_checked(source, wanted, progress, ctx) {
            Ok(zip) => zip,
            Err(e) => return Outcome::Failed(format!("{} {}: {e}", item.project, item.version.version)),
        };
        zips.push(zip);
    }
    let check_mods = dir.join("check");
    if let Ok(mut p) = progress.lock() {
        p.detail = "Checking the packages…".into();
    }
    ctx.request_repaint();
    for (item, zip) in plan.items.iter().zip(&zips) {
        match ssx_content::install::install_zip(zip, &check_mods, false) {
            Ok(done) => {
                let got = &done.manifest.resource;
                if got.name != item.project || got.version.to_string() != item.version.version {
                    return Outcome::Failed(format!(
                        "{} {}: the archive holds {} {} instead; nothing was installed",
                        item.project, item.version.version, got.name, got.version
                    ));
                }
            }
            Err(e) => {
                return Outcome::Failed(format!(
                    "{} {}: the package does not pass its check: {e}\nNothing was installed.",
                    item.project, item.version.version
                ));
            }
        }
    }
    let (mut records, record_note) = Records::read(app_dir);
    let mut lines = Vec::new();
    let mut failure = None;
    let mut done = 0usize;
    let mut folders: Vec<String> = Vec::new();
    for (item, zip) in plan.items.iter().zip(&zips) {
        if let Ok(mut p) = progress.lock() {
            p.detail = format!("{} {}: installing…", item.project, item.version.version);
        }
        ctx.request_repaint();
        match mod_list::install_now(zip, app_dir, item.replace) {
            Ok(done_now) => {
                lines.extend(done_now.lines);
                folders.push(done_now.folder);
                done += 1;
            }
            Err(InstallFail::Failed(e)) => {
                failure = Some(format!("{} {}: {e}", item.project, item.version.version));
                break;
            }
            Err(InstallFail::Exists { name, installed, .. }) => {
                failure = Some(format!("{name} {installed} is installed, and the set did not ask to replace it"));
                break;
            }
        }
        if let (Some(project), Some(folder)) = (loaded.index.project(&item.project), folders.last()) {
            records.insert(Record {
                folder: folder.clone(),
                name: project.name.clone(),
                repo_id: project.repo.id,
                repo: project.repo.full_name.clone(),
                version: item.version.version.clone(),
                sha256: mods_index::hex(&item.version.asset.sha256),
                channel: item.version.channel.as_str().to_string(),
            });
        }
    }
    match (records.write(app_dir), record_note) {
        (Ok(()), Some(note)) => {
            lines.push(format!("(the origin file could not be read, so it was written anew: {note})"));
        }
        (Ok(()), None) => {}
        (Err(e), _) => lines.push(format!("(where these came from is not remembered, so no update is offered: {e})")),
    }
    if let Ok(mut p) = progress.lock() {
        *p = Progress { fraction: 1.0, detail: "Done.".into() };
    }
    ctx.request_repaint();
    if let Some(why) = failure {
        let not = plan.items.iter().skip(done).map(|i| format!("{} {}", i.project, i.version.version));
        let not = not.collect::<Vec<_>>();
        let left = if not.is_empty() {
            "Nothing was installed after it.".to_string()
        } else {
            format!("Not installed: {}.", not.join(", "))
        };
        let was = if done == 0 { String::new() } else { format!("\n{} package(s) before it are installed.", done) };
        return Outcome::Failed(format!("{why}\n{left}{was}"));
    }
    let n = plan.items.len();
    lines.push(if n == 1 {
        "1 package installed.".to_string()
    } else {
        format!("{n} packages installed, dependencies first.")
    });
    Outcome::Done(lines)
}

#[cfg(test)]
mod tests;
