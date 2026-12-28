use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use eframe::egui;
use ssx_assets::app_folder::AppFolder;
use ssx_install::install::{self, Stop};
use ssx_install::place::{self, Asked, Kind, Place, Refusal};
use ssx_update::disk::{Files, Folder, Patient, Real};
use ssx_update::error::Error;
use ssx_update::fetch::Watch;
use ssx_update::lock::Lock;
use ssx_update::types::{BuildId, Channel, Platform};
use ssx_update::updater::{Progress, Target, Updater};

use crate::jobs::Background;
use crate::menu_entry::{self, Places};
use crate::updater::words;

// PORT(choice): 10 s for the programs of an install in the chosen folder to end before the player is asked to close
// them (Linux' "Install…"); the console installed from its disc menu with nothing else running.
const WAIT: Duration = Duration::from_secs(10);

pub fn wanted(folder: &AppFolder, root: &Path, left: bool) -> bool {
    cfg!(target_os = "linux")
        && crate::updater::IN_USE
        && !crate::update::managed_by_recomplauncher()
        && crate::setup_offer::asks(folder.source, folder.recomplauncher, ssx_core::build::this().number(), left)
        && !crate::setup_offer::by_setup(root)
}

pub fn installed(root: &Path) -> bool {
    cfg!(target_os = "linux") && !crate::update::managed_by_recomplauncher() && crate::setup_offer::by_setup(root)
}

// PORT(choice): `~/Games/Project Avalanche` is the folder proposed: a folder of the player's own that is not his data
// (`~/.local/share/project-avalanche` holds the launcher's settings, saves and mods), as the design of 2026-12-17
// proposes. The console installed to its own drive.
pub fn proposed() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).filter(|home| home.is_absolute())?;
    Some(home.join("Games").join(ssx_install::NAME))
}

pub fn judge(folder: &Path, target: &Target, parts: &BTreeMap<String, bool>, player: &Path) -> Result<Place, Refusal> {
    let list = &target.list;
    let wanted =
        |part: &str| list.part(part).is_some_and(|p| p.required || parts.get(part).copied().unwrap_or(p.default));
    let files: Vec<_> = list.files.iter().filter(|file| wanted(&file.part)).collect();
    let asked = Asked {
        kind: Kind::Program,
        platform: list.platform,
        bytes: files.iter().map(|file| file.size).sum(),
        largest_file: files.iter().map(|file| file.size).max().unwrap_or(0),
        longest_path: place::PROGRAM_PATH,
        player_folder: Some(player),
    };
    place::judge(folder, &asked, &ssx_install::machine::Real)
}

fn told(why: Error) -> String {
    words::of(&why).text
}

pub fn stopped(stop: &Stop) -> String {
    match stop {
        Stop::Running(programs) => format!("Please close {} first.", programs.join(", ")),
        Stop::Busy => "A launcher is changing that folder right now. Please try again once it is done.".into(),
        Stop::Disk(path, _, why) => format!("{}: {why}", path.display()),
    }
}

pub fn this_build(updater: &Updater<'_>, me: BuildId) -> Result<Target, String> {
    let here = updater.here().map_err(told)?;
    if here.list.as_ref().is_some_and(|list| list.id == me) {
        return updater.itself(&here).map_err(told);
    }
    let mut channels: Vec<Channel> = here.channel.into_iter().collect();
    channels.extend(Channel::ALL.into_iter().filter(|channel| Some(*channel) != here.channel));
    let mut why = None;
    for channel in channels {
        if let Err(e) = updater.check(Some(channel)) {
            why = Some(told(e));
            continue;
        }
        let here = updater.here().map_err(told)?;
        if Updater::withdrawn(&here, &me) {
            return Err(format!("Build {} was withdrawn: it is not installed again.", me.build));
        }
        if let Some(news) = here.known.values().find(|news| news.pointer.id == me) {
            return updater.pointed(&here, news).map_err(told);
        }
    }
    Err(why
        .unwrap_or_else(|| format!("No signed pointer names build {}, so its list of files is not known.", me.build)))
}

#[derive(Clone, Debug)]
pub struct Chosen {
    pub place: Place,
    pub parts: BTreeMap<String, bool>,
    pub links: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Done {
    Elsewhere(PathBuf),
    Here,
}

#[derive(Debug, Default)]
pub struct Shared {
    pub written: AtomicU64,
    pub all: AtomicU64,
}

pub struct Waits<'a>(pub &'a Shared, pub Option<&'a egui::Context>);

impl Watch for Waits<'_> {
    fn stopped(&self) -> bool {
        false
    }

    fn received(&self, _: u64) {}

    fn lost(&self, _: u64) {}
}

impl Progress for Waits<'_> {
    fn written(&self, bytes: u64) {
        self.0.written.fetch_add(bytes, Ordering::Relaxed);
        if let Some(ctx) = self.1 {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn download(&self, _: u64) {}
}

pub type Links<'a> = &'a dyn Fn(&Path, bool) -> Result<(), String>;

pub fn install(
    from: &Updater<'_>,
    target: &Target,
    chosen: &Chosen,
    menu: &Places,
    links: Links<'_>,
    files: &dyn Files,
    watch: &Waits<'_>,
) -> Result<Done, String> {
    let root = from.folder.root();
    if place::is_below(&chosen.place.folder, root) && place::is_below(root, &chosen.place.folder) {
        return here(from, chosen, menu, links, files);
    }
    let platform = from.folder.platform();
    let into = Folder::new(&chosen.place.folder, platform);
    let prepared = install::prepare(&chosen.place, platform, &chosen.parts, files, WAIT).map_err(|s| stopped(&s))?;
    let put = || -> Result<(), String> {
        let disk = Patient::new(files);
        let staged = install::staged_launcher(&into);
        disk.run(|f| f.copy_new(&from.folder.launcher(), &staged)).map_err(|e| e.to_string())?;
        install::place_launcher(&into, files).map_err(|s| stopped(&s))?;
        let updater = Updater { folder: &into, disk, ..*from };
        let lock = Lock::take(&into).map_err(told)?;
        let here = updater.here().map_err(told)?;
        let plan = updater.plan_from(&here, target, from.folder).map_err(told)?;
        watch.0.all.store(plan.all().map(|comes| comes.file.size).sum(), Ordering::Relaxed);
        let change = updater.prepare(&lock, &here, target, &plan, watch).map_err(told)?;
        if let Some(said) = updater.perform(&lock, &change).map_err(told)? {
            ssx_core::eprintln!("install: {said}");
        }
        drop(lock);
        if prepared.flat {
            install::finish(&into, files).map_err(|s| stopped(&s))?;
        }
        entry_and_links(menu, &into.launcher(), chosen.links, links, files)
    };
    match put() {
        Ok(()) => Ok(Done::Elsewhere(into.launcher())),
        Err(why) => {
            if prepared.new
                && let Err(stop) = install::undo(&into, files)
            {
                ssx_core::eprintln!("install: not taken back: {}", stopped(&stop));
            }
            Err(why)
        }
    }
}

fn here(
    from: &Updater<'_>,
    chosen: &Chosen,
    menu: &Places,
    links: Links<'_>,
    files: &dyn Files,
) -> Result<Done, String> {
    entry_and_links(menu, &from.folder.launcher(), chosen.links, links, files)?;
    let mut install = from.here().map_err(told)?.install;
    install.set_how(ssx_update::record::SETUP);
    Patient::new(files).run(|f| install.save(f, &from.folder.install())).map_err(|e| e.to_string())?;
    Ok(Done::Here)
}

fn entry_and_links(
    menu: &Places,
    launcher: &Path,
    on: bool,
    links: Links<'_>,
    files: &dyn Files,
) -> Result<(), String> {
    menu_entry::write(menu, launcher, menu_entry::icons()?, files)?;
    if let Some(Err(why)) = menu_entry::validate(&menu.entry()) {
        menu_entry::remove(menu, launcher, files)?;
        return Err(format!("desktop-file-validate refused the menu entry: {why}"));
    }
    links(launcher, on)
}

pub fn leave_unpacked(from: &Path) -> Result<PathBuf, String> {
    let platform = Platform::this().ok_or("No version is published for this system.")?;
    let layout = ssx_core::layout::Layout::this().as_ref().map_err(|e| e.to_string())?;
    let from = place::resolve(from).map_err(|refusal| crate::folder_words::refusal(&refusal, Kind::Program))?;
    if place::is_below(&from, layout.root()) || place::is_below(layout.root(), &from) {
        return Err(format!("{} is this launcher's own folder: it stays.", from.display()));
    }
    if crate::setup_offer::by_setup(&from) {
        return Err(format!("{} was installed, not unpacked: it stays.", from.display()));
    }
    install::leave(&Folder::new(&from, platform), &Real).map_err(|s| stopped(&s))?;
    Ok(from)
}

#[derive(Default)]
pub enum Offer {
    #[default]
    Hidden,
    Asked(Option<String>),
    Reading(Background<Result<Target, String>>),
    Page(Box<Page>),
    Installing(Arc<Shared>, Background<Result<Done, String>>),
    Installed,
    Leaving(Background<Result<PathBuf, String>>),
    Left(Result<PathBuf, String>),
}

pub struct Judged {
    pub folder: PathBuf,
    pub parts: BTreeMap<String, bool>,
    pub answer: Result<Place, Refusal>,
}

pub struct Page {
    pub target: Arc<Target>,
    pub folder: Option<PathBuf>,
    pub judged: Option<Judged>,
    pub judging: Option<Background<Judged>>,
    pub parts: BTreeMap<String, bool>,
    pub links: bool,
}

impl Offer {
    pub fn at_start(ctx: &egui::Context, left: bool, installed_from: Option<PathBuf>) -> Self {
        if let Some(from) = installed_from {
            return Self::Leaving(Background::spawn(ctx, move || leave_unpacked(&from)));
        }
        let (Ok(folder), Ok(layout)) = (ssx_assets::app_folder::checked(), ssx_core::layout::Layout::this()) else {
            return Self::Hidden;
        };
        if wanted(folder, layout.root(), left) { Self::Asked(None) } else { Self::Hidden }
    }

    pub fn busy(&self) -> bool {
        match self {
            Self::Reading(_) | Self::Installing(..) | Self::Leaving(_) => true,
            Self::Page(page) => page.judging.is_some() || (page.folder.is_some() && page.verdict().is_none()),
            Self::Hidden | Self::Asked(_) | Self::Installed | Self::Left(_) => false,
        }
    }
}

impl Page {
    pub fn new(target: Target, links: bool) -> Self {
        let parts = target.list.parts.iter().filter(|part| !part.required);
        let parts = parts.map(|part| (part.id.clone(), part.default)).collect();
        Self { target: Arc::new(target), folder: proposed(), judged: None, judging: None, parts, links }
    }

    pub fn judge(&mut self, ctx: &egui::Context) {
        if let Some(job) = &self.judging
            && let Some(judged) = job.take()
        {
            self.judging = None;
            self.judged = Some(judged);
        }
        let Some(folder) = self.folder.clone() else { return };
        let asked = self.judged.as_ref().is_some_and(|judged| judged.folder == folder && judged.parts == self.parts);
        if asked || self.judging.is_some() {
            return;
        }
        let (target, parts) = (self.target.clone(), self.parts.clone());
        self.judging = Some(Background::spawn(ctx, move || {
            let player = ssx_assets::app_folder::checked().map(|app| app.path.clone()).unwrap_or_default();
            let answer = judge(&folder, &target, &parts, &player);
            Judged { folder, parts, answer }
        }));
    }

    pub fn verdict(&self) -> Option<&Result<Place, Refusal>> {
        let judged = self.judged.as_ref()?;
        (Some(&judged.folder) == self.folder.as_ref() && judged.parts == self.parts).then_some(&judged.answer)
    }
}

#[derive(Default)]
pub enum Removal {
    #[default]
    Closed,
    Asked {
        shown: crate::uninstall::Shown,
        delete_data: bool,
        delete_player: bool,
    },
    Removing(Background<Result<Vec<String>, String>>),
    Removed(Vec<String>),
    Failed(String),
}

impl Removal {
    pub fn gone(&self) -> bool {
        matches!(self, Self::Removed(_))
    }

    pub fn busy(&self) -> bool {
        matches!(self, Self::Removing(_))
    }
}

pub fn set_links(launcher: &Path, on: bool) -> Result<(), String> {
    use crate::link_handler::{DISCORD_JOIN, GAME_LINKS, Status};
    if DISCORD_JOIN.status() == Status::Ours {
        DISCORD_JOIN.register_for(launcher)?;
    }
    match GAME_LINKS.status() {
        _ if on => GAME_LINKS.take_for(launcher).map(drop),
        Status::Ours => GAME_LINKS.unregister().map(drop),
        _ => Ok(()),
    }
}

pub fn start(ctx: &egui::Context, target: Arc<Target>, chosen: Chosen) -> Offer {
    let shared = Arc::new(Shared::default());
    let (watch, wake) = (shared.clone(), ctx.clone());
    let job = Background::spawn(ctx, move || {
        let config = crate::updater::Config::this()?;
        let web = crate::updater::net::Web::new(config.trust.addresses)?;
        let menu = Places::this().ok_or("There is no home folder, so the menu entry has no place.")?;
        let updater = config.updater(&web, &Real);
        install(&updater, &target, &chosen, &menu, &set_links, &Real, &Waits(&watch, Some(&wake)))
    });
    Offer::Installing(shared, job)
}

pub fn read(ctx: &egui::Context) -> Offer {
    Offer::Reading(Background::spawn(ctx, || {
        let config = crate::updater::Config::this()?;
        let web = crate::updater::net::Web::new(config.trust.addresses)?;
        let build = config.me.build.ok_or("A local build has no list of its files.")?;
        this_build(&config.updater(&web, &Real), BuildId { version: config.me.version, build })
    }))
}

#[cfg(test)]
mod tests;
