use eframe::egui::{self, Id, RichText, Ui};
use ssx_update::types::Channel;

use crate::app::Launcher;
use crate::ui::details::Detail;
use crate::ui::footer;
use crate::ui::rows::{self, Row};
use crate::ui::theme::{self, Face, size};
use crate::ui::widgets::{self, Kind, Question};
use crate::updater::{Goal, Step, Updates, Work, words};

pub const INTRO: &str = "The launcher asks for news of its channel when it starts. Only the files that changed are \
     downloaded, and every one is checked before anything is replaced. Your saves and settings are copied before \
     another version gets them, and the version before stays here, so you can go back.";

pub const APPLIES: &str = "Nothing changes until you press a button.";

enum Ask {
    Look(Goal),
    Prepare,
    Pause,
    Install,
    Discard,
    Open(url::Url),
}

impl Launcher {
    pub fn channels_section(&mut self, ui: &mut Ui) {
        self.setup_offer_rows(ui);
        self.install_offer_rows(ui);
        let blocker = self.restart_blocker();
        let Some(updates) = &mut self.updates else { return };
        let asked = page(ui, updates, blocker);
        match asked {
            Some(Ask::Look(goal)) => updates.look(ui.ctx(), goal),
            Some(Ask::Prepare) => updates.prepare(ui.ctx()),
            Some(Ask::Pause) => updates.pause(),
            Some(Ask::Discard) => updates.discard(ui.ctx()),
            Some(Ask::Open(url)) => ui.ctx().open_url(egui::OpenUrl::new_tab(url)),
            Some(Ask::Install) if blocker.is_none() => {
                self.settings_save.flush(&mut self.settings, &mut self.saved);
                updates.install(ui.ctx());
            }
            Some(Ask::Install) | None => {}
        }
        self.uninstall_rows(ui);
    }
}

fn page(ui: &mut Ui, updates: &mut Updates, blocker: Option<&str>) -> Option<Ask> {
    let channel = updates.looked.as_ref().and_then(|looked| looked.here.channel);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Project Avalanche").font(Face::Title.id(size::TITLE)).color(theme::TEXT));
        ui.label(RichText::new(footer::version()).color(theme::TEXT_DIM));
        if let Some(channel) = channel {
            ui.label(RichText::new(format!("·  {}", words::channel(channel))).color(theme::CYAN_SOFT));
        }
    });
    ui.add_space(8.0);
    if let Some(why) = updates.none() {
        widgets::paragraph(ui, why);
        return None;
    }
    if let Some(told) = &updates.told {
        say(ui, told);
        ui.add_space(8.0);
    }
    let asked = now(ui, updates, blocker);
    if !matches!(updates.work, Work::Rest) {
        return asked;
    }
    let asked = asked.or(channels(ui, updates, channel));
    let asked = asked.or(parts(ui, updates));
    let asked = asked.or(installation(ui, updates));
    question(ui, updates).or(asked)
}

fn say(ui: &mut Ui, told: &words::Told) {
    widgets::status(ui, if told.good { theme::GOOD } else { theme::WARN }, &told.text);
    if let Some(detail) = &told.detail {
        widgets::note(ui, detail);
    }
}

fn now(ui: &mut Ui, updates: &mut Updates, blocker: Option<&str>) -> Option<Ask> {
    match &updates.work {
        Work::Looking { goal: Goal::News(_), .. } => widgets::busy(ui, "Asking what is new…"),
        Work::Looking { goal: Goal::Repair, .. } => widgets::busy(ui, "Checking every file…"),
        Work::Looking { .. } => widgets::busy(ui, "Looking at this installation…"),
        Work::Installing(_) => {
            widgets::busy(ui, "The new files are being put in place. Don't close the launcher.");
        }
        Work::Preparing { step, .. } => {
            let reached = updates.reached()?;
            let name = words::name(step.label.as_deref(), &step.id());
            widgets::status(ui, theme::CYAN_SOFT, format!("Getting {name} ready…"));
            widgets::progress(ui, reached.fraction);
            match reached.download {
                0 => widgets::note(ui, "The files are checked."),
                all => {
                    let (have, all) = (words::size(reached.received.min(all)), words::size(all));
                    widgets::note(ui, &format!("{have} of {all} downloaded."));
                }
            }
            ui.add_space(8.0);
            let pause = widgets::button(ui, "Pause", Kind::Plain, !updates.pausing());
            return pause.clicked().then_some(Ask::Pause);
        }
        Work::Rest => return waits(ui, updates, blocker),
    }
    None
}

fn waits(ui: &mut Ui, updates: &mut Updates, blocker: Option<&str>) -> Option<Ask> {
    let mut asked = None;
    if let Some(change) = &updates.ready {
        let restarts = change.launcher.is_some();
        widgets::status(ui, theme::GOOD, format!("{} is ready.", change.after.id));
        widgets::paragraph(
            ui,
            match restarts {
                true => "The launcher closes, the new files are put in place and it starts again.",
                false => "The new files only have to be put in place.",
            },
        );
        if let Some(why) = blocker {
            widgets::status(ui, theme::WARN, why);
        }
        ui.add_space(8.0);
        rows::buttons(ui, |ui| {
            let label = if restarts { "Restart and install" } else { "Install" };
            if widgets::button(ui, label, Kind::Primary, blocker.is_none()).clicked() {
                asked = Some(Ask::Install);
            }
            if widgets::button(ui, "Discard", Kind::Plain, true).clicked() {
                asked = Some(Ask::Discard);
            }
        });
        return asked;
    }
    let looked = updates.looked.as_ref();
    match looked.and_then(|looked| looked.step.clone()).filter(|step| !step.plan.nothing() || step.writes_a_list()) {
        Some(step) => {
            let confirm = offered(ui, &step, &mut asked);
            if confirm {
                updates.confirm = Some(step);
            }
        }
        None => {
            match looked.and_then(|looked| words::news(looked, crate::updater::pc())) {
                Some(told) => say(ui, &told),
                None if updates.told.is_none() => {
                    widgets::status(ui, theme::TEXT_DIM, "The launcher has not asked for news yet.");
                }
                None => {}
            }
            let lacks = looked.map_or(0, |looked| looked.lacks);
            if lacks > 0 {
                widgets::status(ui, theme::WARN, format!("This installation lacks {}.", words::files(lacks)));
            }
            ui.add_space(8.0);
            rows::buttons(ui, |ui| {
                if lacks > 0 && widgets::button(ui, "Repair", Kind::Primary, true).clicked() {
                    asked = Some(Ask::Look(Goal::Repair));
                }
                let kind = if lacks > 0 { Kind::Plain } else { Kind::Primary };
                if widgets::button(ui, "Check for updates", kind, true).clicked() {
                    asked = Some(Ask::Look(Goal::News(None)));
                }
            });
        }
    }
    asked
}

fn offered(ui: &mut Ui, step: &Step, asked: &mut Option<Ask>) -> bool {
    let colour = if step.kind == crate::updater::Kind::Withdrawn { theme::WARN } else { theme::CYAN };
    widgets::status(ui, colour, words::step(step));
    if let Some(notes) = &step.notes {
        ui.add_space(4.0);
        widgets::heading(ui, "What changed");
        ui.label(RichText::new(ssx_core::text::shown_lines(notes, 8192).to_string()).color(theme::TEXT_SOFT));
        ui.add_space(4.0);
    }
    widgets::note(ui, &words::weight(step));
    if let Some(online) = words::online(step) {
        widgets::note(ui, online);
    }
    let warnings = words::warnings(step);
    for warning in &warnings {
        widgets::status(ui, theme::WARN, warning);
    }
    ui.add_space(8.0);
    let mut confirm = false;
    rows::buttons(ui, |ui| {
        if widgets::button(ui, words::button(step.kind), Kind::Primary, true).clicked() {
            match warnings.is_empty() {
                true => *asked = Some(Ask::Prepare),
                false => confirm = true,
            }
        }
        if let Some(page) = &step.page {
            let host = page.host_str().unwrap_or_default();
            let label = format!("More at {}", ssx_core::text::shown_max(host, 40));
            if widgets::button(ui, &label, Kind::Plain, true).clicked() {
                *asked = Some(Ask::Open(page.clone()));
            }
        }
    });
    confirm
}

fn channels(ui: &mut Ui, updates: &mut Updates, here: Option<Channel>) -> Option<Ask> {
    rows::group(ui, "Channel", None);
    let mut pick = updates.pick.or(here).unwrap_or(Channel::Release);
    let detail = || {
        Channel::ALL.iter().fold(Detail::new("Channel"), |detail, channel| {
            detail.text(format!("{}: {}", words::channel(*channel), words::about(*channel)))
        })
    };
    if rows::pick(ui, Row::new("Versions from"), &mut pick, &Channel::ALL, |c| words::channel(*c).into(), detail) {
        updates.pick = Some(pick);
    }
    if here == Some(pick) {
        return None;
    }
    widgets::note(ui, words::about(pick));
    ui.add_space(4.0);
    let label = if here.is_none() { "Follow this channel" } else { "See what it has" };
    widgets::button(ui, label, Kind::Plain, true).clicked().then_some(Ask::Look(Goal::News(Some(pick))))
}

fn parts(ui: &mut Ui, updates: &mut Updates) -> Option<Ask> {
    let looked = updates.looked.as_ref()?;
    if looked.parts.is_empty() {
        return None;
    }
    rows::group(ui, "Parts", None);
    let mut changed = false;
    for part in &looked.parts {
        let on = updates.parts.entry(part.id.clone()).or_insert(part.wanted);
        let name = words::part(&part.id);
        let detail = || {
            let fact =
                Detail::new(name.clone()).text(words::about_part(&part.id)).fact("SIZE", words::size(part.bytes));
            fact.applies("When you press \"Change the parts\".")
        };
        rows::toggle(ui, Row::new(&name), on, detail);
        changed |= *on != part.wanted;
    }
    if !changed {
        return None;
    }
    ui.add_space(4.0);
    let parts = updates.parts.clone();
    widgets::button(ui, "Change the parts", Kind::Plain, true).clicked().then_some(Ask::Look(Goal::Parts(parts)))
}

fn installation(ui: &mut Ui, updates: &Updates) -> Option<Ask> {
    let looked = updates.looked.as_ref()?;
    let kept = looked.here.kept.as_ref().map(|(_, kept)| kept.id);
    if looked.here.list.is_none() && kept.is_none() {
        return None;
    }
    rows::group(ui, "This installation", None);
    let mut asked = None;
    rows::buttons(ui, |ui| {
        if looked.here.list.is_some() && widgets::button(ui, "Repair", Kind::Plain, true).clicked() {
            asked = Some(Ask::Look(Goal::Repair));
        }
        if let Some(kept) = kept
            && widgets::button(ui, &format!("Back to {kept}"), Kind::Plain, true).clicked()
        {
            asked = Some(Ask::Look(Goal::Back));
        }
    });
    widgets::note(
        ui,
        "Repair checks every file of this version and replaces what is missing or damaged. Your saves, settings and \
         mods are not touched.",
    );
    asked
}

fn question(ui: &mut Ui, updates: &mut Updates) -> Option<Ask> {
    let id = Id::new("update-question");
    let texts = updates.confirm.as_ref().map(|step| {
        let name = words::name(step.label.as_deref(), &step.id());
        (format!("Change to {name}?"), words::warnings(step).join("\n\n"), words::button(step.kind))
    });
    let asked = texts.as_ref().map(|(title, text, yes)| Question { title, text, yes, yes_enabled: true });
    let answer = widgets::question(ui.ctx(), id, asked)?;
    updates.confirm = None;
    answer.then_some(Ask::Prepare)
}
