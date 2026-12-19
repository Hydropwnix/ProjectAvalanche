mod channel;

use std::sync::Arc;

use eframe::egui;

use crate::app::Launcher;
use crate::ui::drawer::{self, Drawer, Note};
use crate::ui::frame::Frame;
use crate::ui::settings::table::Button;
use crate::update::Update;
use crate::updater::{Goal, Kind, Step, Updates, Work, words};

#[derive(Clone, Debug)]
enum Act {
    Close,
    Look(Goal),
    Prepare,
    Confirm(Arc<Step>),
    Pause,
    Install,
    Discard,
    OldCheck,
    OldDownload,
    OldApply,
    OldDiscard,
}

struct Shown {
    drawer: Drawer,
    acts: Vec<Act>,
    page: Option<String>,
}

// PORT(choice): the drawer of a `--state` run shows the approved mockup's sample (index.html `#notes`: "Release · 112
// MB", "What's new in v0.4.5", its four items, its paragraph, Update now / Not now, "Full release notes on the website
// →"; its date line is left out as the drawer of the updater's real data has none), for checks without hands against
// the mockup's `open=notes` references; test tooling, never shown without `--state`. The console had no launcher.
const SAMPLE_LABEL: &str = "Release \u{b7} 112 MB";
const SAMPLE_TITLE: &str = "What's new in v0.4.5";
const SAMPLE_ITEMS: [&str; 4] = [
    "Online: honest players are no longer dropped when their PC stalls.",
    "Graphics: SMAA levels and supersampling (from community pull requests).",
    "HUD: move, size and fade the HUD's parts from the pause menu.",
    "Launcher: a new look, and updates from the Play button.",
];
const SAMPLE_STAYS: &str =
    "Your settings, saves and game data stay. You can go back to v0.4.4 afterwards in Settings, Updates.";
const SAMPLE_LINK: &str = "Full release notes on the website \u{2192}";

fn sample_drawer() -> Shown {
    let drawer = Drawer {
        label: SAMPLE_LABEL.to_owned(),
        title: SAMPLE_TITLE.to_owned(),
        notes: SAMPLE_ITEMS.iter().map(|i| Note::Item((*i).to_owned())).collect(),
        lines: vec![(SAMPLE_STAYS.to_owned(), false)],
        progress: None,
        buttons: vec![Button::new("Update now").primary(), Button::new("Not now")],
        link: Some(SAMPLE_LINK.to_owned()),
    };
    Shown { drawer, acts: vec![Act::Close, Act::Close], page: None }
}

fn link(page: &str) -> String {
    let host = url::Url::parse(page).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_default();
    format!("Full release notes on {} \u{2192}", ssx_core::text::shown_max(&host, 40))
}

fn step_title(step: &Step) -> String {
    let name = words::name(step.label.as_deref(), &step.id());
    match step.kind {
        Kind::Update | Kind::Switch | Kind::Complete => format!("What's new in {name}"),
        Kind::Back | Kind::Withdrawn => format!("Go back to {name}"),
        Kind::Repair => "Repair this installation".to_owned(),
        Kind::Parts => "Change the parts".to_owned(),
    }
}

fn label(channel: &str, download: u64) -> String {
    match download {
        0 => channel.to_owned(),
        bytes => format!("{channel} \u{b7} {}", words::size(bytes)),
    }
}

impl Launcher {
    pub fn show_update(&mut self) {
        self.redesign.drawer = true;
        self.redesign.pop = None;
        self.redesign.content_pop = None;
    }

    pub fn open_at_start(&mut self, ctx: &egui::Context, open: crate::ui::shell::Open) {
        use crate::ui::shell::Open;
        match open {
            Open::Pop(pop) => self.redesign.pop = Some(pop),
            Open::Notes => self.show_update(),
            Open::Channel(i) => self.ask_channel(ctx, i),
            Open::RowMenu | Open::InstallMenu | Open::Remove => self.redesign.open_menu = Some(open),
        }
    }

    pub fn update_overlays(&mut self, ui: &mut egui::Ui, f: &Frame) {
        let ctx = ui.ctx().clone();
        let blocker = self.restart_blocker();
        let shown = match (&self.redesign.forced, &self.updates) {
            (Some(_), _) => sample_drawer(),
            (None, Some(u)) => new_drawer(u, blocker, self.flow.updated_from.is_some()),
            (None, None) => self.old_drawer(blocker),
        };
        let out = drawer::show(&ctx, f, &shown.drawer, self.redesign.drawer);
        if out.closed {
            self.redesign.drawer = false;
        }
        if out.link
            && let Some(page) = &shown.page
        {
            ctx.open_url(egui::OpenUrl::new_tab(page));
        }
        if let Some(act) = out.clicked.and_then(|i| shown.acts.get(i).cloned()) {
            self.drawer_act(&ctx, act, blocker);
        }
        self.update_question(&ctx);
        self.channel_dialog(&ctx);
        self.link_dialog(&ctx);
    }

    fn drawer_act(&mut self, ctx: &egui::Context, act: Act, blocker: Option<&str>) {
        match act {
            Act::Close => self.redesign.drawer = false,
            Act::OldCheck => self.update = Update::start_check(ctx),
            Act::OldDownload => {
                self.begin_update(ctx);
                self.redesign.drawer = false;
            }
            Act::OldApply if blocker.is_none() => {
                self.settings_save.flush(&mut self.settings, &mut self.saved);
                if let Err(e) = self.update.apply() {
                    self.update = Update::Failed(e);
                }
            }
            Act::OldDiscard => self.update.discard(),
            Act::Install if blocker.is_none() => {
                self.settings_save.flush(&mut self.settings, &mut self.saved);
                if let Some(u) = &mut self.updates {
                    u.install(ctx);
                }
            }
            Act::OldApply | Act::Install => {}
            Act::Look(goal) => self.updates.iter_mut().for_each(|u| u.look(ctx, goal.clone())),
            Act::Prepare => {
                self.updates.iter_mut().for_each(|u| u.prepare(ctx));
                self.redesign.drawer = false;
            }
            Act::Confirm(step) => self.updates.iter_mut().for_each(|u| u.confirm = Some(step.clone())),
            Act::Pause => self.updates.iter_mut().for_each(Updates::pause),
            Act::Discard => self.updates.iter_mut().for_each(|u| u.discard(ctx)),
        }
    }

    fn update_question(&mut self, ctx: &egui::Context) {
        let Some(updates) = &mut self.updates else { return };
        let texts = updates.confirm.as_ref().map(|step| {
            let name = words::name(step.label.as_deref(), &step.id());
            (format!("Change to {name}?"), words::warnings(step).join("\n\n"), words::button(step.kind))
        });
        let asked = texts.as_ref().map(|(title, text, yes)| crate::ui::widgets::Question {
            title,
            text,
            yes,
            yes_enabled: true,
        });
        let Some(answer) = crate::ui::widgets::question(ctx, egui::Id::new("update-question"), asked) else { return };
        updates.confirm = None;
        if answer {
            updates.prepare(ctx);
            self.redesign.drawer = false;
        }
    }
}

fn new_drawer(updates: &Updates, blocker: Option<&str>, updated: bool) -> Shown {
    let here = updates.looked.as_ref().and_then(|l| l.here.channel);
    let channel = here.map_or("Updates", words::channel);
    let not_now = || Button::new("Not now");
    let mut d = Drawer { label: channel.to_owned(), title: "Updates".to_owned(), ..Drawer::default() };
    let mut acts = Vec::new();
    if let Some(told) = &updates.told {
        d.lines.push((told.text.clone(), !told.good));
        if let Some(detail) = &told.detail {
            d.lines.push((detail.clone(), false));
        }
    }
    if let Some(why) = updates.none() {
        d.lines.push((why.to_owned(), false));
        d.buttons.push(not_now());
        return Shown { drawer: d, acts: vec![Act::Close], page: None };
    }
    match &updates.work {
        Work::Looking { goal, .. } => {
            let text = match goal {
                Goal::News(_) => "Asking what is new\u{2026}",
                Goal::Repair => "Checking every file\u{2026}",
                _ => "Looking at this installation\u{2026}",
            };
            d.lines.push((text.to_owned(), false));
        }
        Work::Installing(_) => {
            d.lines.push(("The new files are being put in place. Don't close the launcher.".to_owned(), false));
        }
        Work::Preparing { step, .. } => {
            let name = words::name(step.label.as_deref(), &step.id());
            d.label = label(channel, step.download);
            d.title = step_title(step);
            d.notes = step
                .notes
                .as_deref()
                .map(|n| drawer::notes(&ssx_core::text::shown_lines(n, 8192).to_string()))
                .unwrap_or_default();
            d.lines.push((format!("Getting {name} ready\u{2026}"), false));
            if let Some(reached) = updates.reached() {
                d.progress = Some(reached.fraction);
                d.lines.push(match reached.download {
                    0 => ("The files are checked.".to_owned(), false),
                    all => {
                        let (have, all) = (words::size(reached.received.min(all)), words::size(all));
                        (format!("{have} of {all} downloaded."), false)
                    }
                });
            }
            d.buttons.push(Button::new("Pause").enabled(!updates.pausing()));
            acts.push(Act::Pause);
        }
        Work::Rest => return rest(updates, d, channel, blocker, updated),
    }
    d.buttons.push(not_now());
    acts.push(Act::Close);
    Shown { drawer: d, acts, page: None }
}

fn rest(updates: &Updates, mut d: Drawer, channel: &str, blocker: Option<&str>, updated: bool) -> Shown {
    let mut acts = Vec::new();
    let mut page = None;
    if let Some(change) = &updates.ready {
        let restarts = change.launcher.is_some();
        d.title = format!("{} is ready", change.after.id);
        d.lines.push(match restarts {
            true => ("The launcher closes, the new files are put in place and it starts again.".to_owned(), false),
            false => ("The new files only have to be put in place.".to_owned(), false),
        });
        if let Some(why) = blocker {
            d.lines.push((why.to_owned(), true));
        }
        let label = if restarts { "Restart and install" } else { "Install" };
        d.buttons = vec![Button::new(label).primary().enabled(blocker.is_none()), Button::new("Discard")];
        return Shown { drawer: d, acts: vec![Act::Install, Act::Discard], page };
    }
    let looked = updates.looked.as_ref();
    let step = looked.and_then(|l| l.step.clone()).filter(|s| !s.plan.nothing() || s.writes_a_list());
    if let Some(step) = step {
        d.label = label(channel, step.download);
        d.title = step_title(&step);
        d.notes = step
            .notes
            .as_deref()
            .map(|n| drawer::notes(&ssx_core::text::shown_lines(n, 8192).to_string()))
            .unwrap_or_default();
        d.lines.push((words::step(&step), step.kind == Kind::Withdrawn));
        let mut weight = words::weight(&step);
        if let Some(online) = words::online(&step) {
            weight = format!("{weight} {online}");
        }
        d.lines.push((weight, false));
        if matches!(step.kind, Kind::Update | Kind::Switch | Kind::Complete) {
            let now = crate::ui::footer::version();
            d.lines.push((
                format!(
                    "Your settings, saves and game data stay. You can go back to {now} afterwards in Settings, Updates."
                ),
                false,
            ));
        }
        let warnings = words::warnings(&step);
        d.lines.extend(warnings.iter().map(|w| (w.clone(), true)));
        let label = if step.kind == Kind::Update { "Update now" } else { words::button(step.kind) };
        d.buttons = vec![Button::new(label).primary(), Button::new("Not now")];
        acts = vec![if warnings.is_empty() { Act::Prepare } else { Act::Confirm(step.clone()) }, Act::Close];
        if let Some(p) = &step.page {
            d.link = Some(link(p.as_str()));
            page = Some(p.to_string());
        }
        return Shown { drawer: d, acts, page };
    }
    if let Some(pointer) = looked.filter(|_| updated).and_then(|l| l.installed_pointer()) {
        d.title = format!("What's new in {}", words::name(Some(&pointer.label), &pointer.id));
        d.notes = pointer
            .notes
            .as_deref()
            .map(|n| drawer::notes(&ssx_core::text::shown_lines(n, 8192).to_string()))
            .unwrap_or_default();
        if let Some(p) = &pointer.page {
            d.link = Some(link(p.as_str()));
            page = Some(p.to_string());
        }
    }
    match looked.and_then(|l| words::news(l, crate::updater::pc())) {
        Some(told) => d.lines.push((told.text, !told.good)),
        None if updates.told.is_none() => d.lines.push(("The launcher has not asked for news yet.".to_owned(), false)),
        None => {}
    }
    let lacks = looked.map_or(0, |l| l.lacks);
    if lacks > 0 {
        d.lines.push((format!("This installation lacks {}.", words::files(lacks)), true));
        d.buttons.push(Button::new("Repair").primary());
        acts.push(Act::Look(Goal::Repair));
    }
    let check = Button::new("Check for updates");
    d.buttons.push(if lacks > 0 { check } else { check.primary() });
    acts.push(Act::Look(Goal::News(None)));
    d.buttons.push(Button::new("Not now"));
    acts.push(Act::Close);
    Shown { drawer: d, acts, page }
}

impl Launcher {
    fn old_drawer(&self, blocker: Option<&str>) -> Shown {
        let shown = ssx_core::build::shown();
        let mut d = Drawer { label: "Release".to_owned(), title: "Updates".to_owned(), ..Drawer::default() };
        let not_now = || Button::new("Not now");
        let mut page = None;
        let release_of = |r: &crate::update::Release, d: &mut Drawer| {
            d.label = label("Release", r.asset.size);
            d.title = format!("What's new in v{}", r.version);
            if !r.title.is_empty() && r.title != r.tag {
                d.notes.push(Note::Para(r.title.clone()));
            }
            d.notes.extend(drawer::notes(&crate::words::truncate(
                &ssx_core::text::shown_lines(&r.notes, 8192).to_string(),
                4000,
            )));
        };
        let acts = match &self.update {
            Update::Idle => {
                d.lines.push(("Automatic checks are off.".to_owned(), false));
                d.buttons = vec![Button::new("Check for updates").primary(), not_now()];
                vec![Act::OldCheck, Act::Close]
            }
            Update::Checking(_) => {
                d.lines.push(("Asking GitHub for the latest release\u{2026}".to_owned(), false));
                d.buttons = vec![not_now()];
                vec![Act::Close]
            }
            Update::UpToDate => {
                d.lines.push((format!("This is the latest version (v{shown})."), false));
                d.buttons = vec![Button::new("Check again"), not_now()];
                vec![Act::OldCheck, Act::Close]
            }
            Update::Failed(e) => {
                d.lines.push((e.clone(), true));
                d.buttons = vec![Button::new("Try again").primary(), not_now()];
                vec![Act::OldCheck, Act::Close]
            }
            Update::Available(r) if !r.reinstall.is_empty() => {
                d.label = label("Release", r.asset.size);
                d.title = format!("Repair v{}", r.version);
                d.lines.push((
                    format!(
                        "The release of v{} holds the missing files: it is downloaded again, checked against its SHA-256 \
                         and installed as an update is.",
                        r.version
                    ),
                    false,
                ));
                d.buttons = vec![Button::new("Download and repair").primary(), not_now()];
                vec![Act::OldDownload, Act::Close]
            }
            Update::Available(r) if crate::update::managed_by_recomplauncher() => {
                release_of(r, &mut d);
                d.lines.push((
                    format!(
                        "v{} is out (this is v{shown}): update it in RecompLauncher, on Project Avalanche's page.",
                        r.version
                    ),
                    false,
                ));
                d.buttons = vec![not_now()];
                if !r.page.is_empty() {
                    page = Some(r.page.clone());
                }
                vec![Act::Close]
            }
            Update::Available(r) => {
                release_of(r, &mut d);
                d.lines.push((format!("Version v{} is available (this is v{shown}).", r.version), false));
                d.lines.push(("Your settings, saves and game data stay.".to_owned(), false));
                d.buttons = vec![Button::new("Update now").primary(), not_now()];
                if !r.page.is_empty() {
                    page = Some(r.page.clone());
                }
                vec![Act::OldDownload, Act::Close]
            }
            Update::Downloading { release, progress, .. } => {
                release_of(release, &mut d);
                let p = progress.lock().map(|p| p.clone()).unwrap_or_default();
                d.lines.push((format!("Downloading v{}\u{2026}", release.version), false));
                d.lines.push((p.detail.clone(), false));
                d.progress = Some(p.fraction);
                d.buttons = vec![not_now()];
                vec![Act::Close]
            }
            Update::Ready(staged) => {
                release_of(&staged.release, &mut d);
                d.lines.push((format!("v{} is downloaded and verified.", staged.release.version), false));
                d.lines.push((
                    "Restart the launcher to finish the update. It closes, the new files are put in place and it starts \
                     again."
                        .to_owned(),
                    false,
                ));
                if let Some(why) = blocker {
                    d.lines.push((why.to_owned(), true));
                }
                d.buttons = vec![
                    Button::new("Restart and install").primary().enabled(blocker.is_none()),
                    Button::new("Cancel"),
                ];
                vec![Act::OldApply, Act::OldDiscard]
            }
        };
        d.link = page.as_deref().map(link);
        d.lines.retain(|(t, _)| !t.is_empty());
        Shown { drawer: d, acts, page }
    }
}
