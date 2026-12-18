use eframe::egui::{self, Ui};
use ssx_assets::profiles::{List, MAX_PROFILES, ProfileError, ProfileId};

use crate::app::Launcher;
use crate::profile_list::{Confirm, shown_name};
use crate::ui::details::{APPLIES_NEXT_START, Detail};
use crate::ui::rows::{self, Field, Item, Row};
use crate::ui::theme;
use crate::ui::widgets::{self, Kind};

const PROFILE_TEXT: &str = "Each profile keeps its own progress: the save, the ghosts of its own runs and the mods' \
     records beside them, in a folder of its own. Its name is the one the game shows and servers show over your \
     rider. Play starts the active profile; while the game plays one, it is neither renamed nor deleted here. A click \
     or Enter (a pad's A) on a profile chooses it for the buttons and the name under the list.";

const NAME_RULE: &str = "1 to 20 characters the game's fonts can draw; spaces at the ends are dropped and runs of \
     spaces become one. No two profiles share a name (case aside).";

fn name_check(list: Option<&List>, text: &str, except: Option<&ProfileId>) -> Result<String, String> {
    let name = ssx_core::name::player_name(text).map_err(|r| r.to_string())?;
    if let Some(other) = list.and_then(|l| l.named_like(&name, except)).and_then(|e| e.name.as_deref()) {
        return Err(format!("another profile is named {}", widgets::shown(other)));
    }
    Ok(name)
}

impl Launcher {
    pub(super) fn profiles_section(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let app = self.app_dir.clone();
        let busy = self.profiles.busy();
        let p = &mut self.profiles;
        let list = match p.snapshot.as_ref().map(|s| &s.list) {
            None => {
                rows::group(ui, "Profiles", None);
                widgets::busy(ui, "Reading the profiles…");
                return;
            }
            Some(Err(e)) => {
                let repairable = matches!(e, ProfileError::List(_) | ProfileError::NoList);
                rows::group(ui, "Profiles", None);
                widgets::status(ui, theme::ERROR, format!("The profiles cannot be used: {e}"));
                widgets::note(
                    ui,
                    if repairable {
                        "Nothing was changed. Repair makes a new list from the profile folders there (their progress \
                         stays; their names are asked again) and keeps the unreadable file beside it."
                    } else {
                        "Nothing was changed. Put right what is said above, then read again: a link or another kind \
                         of file where the profiles' own belong is never followed or replaced."
                    },
                );
                rows::buttons(ui, |ui| {
                    if repairable && widgets::button(ui, "Repair the list", Kind::Primary, !busy).clicked() {
                        p.repair(&ctx, &app);
                    }
                    if widgets::button(ui, "Read again", Kind::Plain, !busy).clicked() {
                        p.refresh(&ctx, &app);
                    }
                });
                message(ui, p.message.as_ref());
                return;
            }
            Some(Ok(list)) => list.clone(),
        };
        let playing: Vec<ProfileId> = p.snapshot.as_ref().map(|s| s.playing.clone()).unwrap_or_default();
        let note = format!("{} of {MAX_PROFILES}", list.profiles.len());
        rows::group(ui, "Profiles", Some(&note));
        for entry in &list.profiles {
            let active = entry.id == list.active;
            let plays = playing.contains(&entry.id);
            let name = shown_name(entry.name.as_deref());
            let meta = match (active, entry.name.is_some()) {
                (true, true) => "Play starts this profile".to_owned(),
                (true, false) => "Play starts this profile; the game asks for its name".to_owned(),
                (false, _) => String::new(),
            };
            let chip = if plays {
                Some(("PLAYING", theme::CYAN))
            } else if active {
                Some(("ACTIVE", theme::GOOD))
            } else {
                None
            };
            let selected = p.selected.as_ref() == Some(&entry.id);
            let item =
                Item { switch: None, name: &name, meta: &meta, line: None, icon: None, chip, enabled: true, selected };
            let id = ui.id().with(("profile", entry.id.as_str()));
            let detail = || {
                let state = match (plays, active) {
                    (true, _) => "The game is playing it",
                    (false, true) => "Active: Play starts it",
                    (false, false) => "Not active",
                };
                Detail::new("Profile").text(PROFILE_TEXT).now(state, None).applies(APPLIES_NEXT_START)
            };
            let r = rows::item(ui, id, item, detail);
            // PORT(choice): a profile is chosen for the buttons and the Name under the list by a click or Enter /
            // Space / a pad's A on its row, not by the focus: chosen by the focus, the arrows on their way down to the
            // buttons chose every profile they passed, so the keys and a pad reached the buttons only for the last
            // one; the console had no profiles of its own (the dashboard's sign-in).
            if r.response.clicked() {
                p.selected = Some(entry.id.clone());
            }
        }
        ui.spacing_mut().item_spacing.y = 6.0;
        let chosen = p.selected.as_ref().and_then(|id| list.get(id)).cloned();
        let chosen_plays = chosen.as_ref().is_some_and(|e| playing.contains(&e.id));
        rows::buttons(ui, |ui| {
            let can_pick = chosen.as_ref().is_some_and(|e| e.id != list.active) && !busy;
            if widgets::button(ui, "Make active", Kind::Primary, can_pick).clicked()
                && let Some(e) = &chosen
            {
                p.set_active(&ctx, &app, e.id.clone());
            }
            let can_delete = chosen.is_some() && list.profiles.len() > 1 && !chosen_plays && !busy;
            if widgets::button(ui, "Delete…", Kind::Plain, can_delete).clicked()
                && let Some(e) = &chosen
            {
                p.confirm = Some(Confirm::Delete { id: e.id.clone(), name: shown_name(e.name.as_deref()) });
            }
        });
        if chosen_plays {
            widgets::note(ui, "The game is playing this profile: close it to rename or delete the profile.");
        } else if list.profiles.len() == 1 {
            widgets::note(ui, "The last profile is not deleted: the game always has one to play.");
        }
        ui.spacing_mut().item_spacing.y = 0.0;

        if let Some(e) = &chosen {
            rows::group(ui, "Name", None);
            let text = match &mut p.rename {
                Some((id, text)) if id == &e.id => text,
                other => &mut other.insert((e.id.clone(), e.name.clone().unwrap_or_default())).1,
            };
            let now = shown_name(e.name.as_deref());
            let field = Field { chars: ssx_core::name::MAX_PLAYER_NAME_CHARS * 2, password: false, hint: "a name" };
            let detail = || {
                Detail::new("Name").text(NAME_RULE).text(NAME_SHOWN).now(now.clone(), None).applies(APPLIES_NEXT_START)
            };
            let row = Row::new("Name").enabled(!chosen_plays && !busy);
            ui.push_id("rename", |ui| rows::text_field(ui, row, text, field, detail));
            let typed = text.clone();
            let check = name_check(Some(&list), &typed, Some(&e.id));
            let changed = check.as_ref().is_ok_and(|n| Some(n) != e.name.as_ref());
            ui.spacing_mut().item_spacing.y = 6.0;
            rows::buttons(ui, |ui| {
                let ok = changed && !chosen_plays && !busy;
                if widgets::button(ui, "Rename", Kind::Plain, ok).clicked() {
                    p.rename(&ctx, &app, e.id.clone(), typed.clone());
                }
            });
            if let Err(why) = &check
                && !typed.is_empty()
            {
                widgets::status(ui, theme::WARN, why.clone());
            }
            ui.spacing_mut().item_spacing.y = 0.0;
        }

        rows::group(ui, "New profile", None);
        let full = list.profiles.len() >= MAX_PROFILES;
        let field = Field { chars: ssx_core::name::MAX_PLAYER_NAME_CHARS * 2, password: false, hint: "its name" };
        let detail = || Detail::new("New profile").text(NEW_TEXT).text(NAME_RULE).applies(APPLIES_NEXT_START);
        let row = Row::new("Name").enabled(!full && !busy);
        ui.push_id("new", |ui| rows::text_field(ui, row, &mut p.new_name, field, detail));
        let typed = p.new_name.clone();
        let check = name_check(Some(&list), &typed, None);
        ui.spacing_mut().item_spacing.y = 6.0;
        rows::buttons(ui, |ui| {
            if widgets::button(ui, "Create", Kind::Plain, check.is_ok() && !full && !busy).clicked() {
                p.create(&ctx, &app, typed.clone());
                p.new_name.clear();
            }
        });
        if full {
            widgets::note(ui, &format!("The list holds {MAX_PROFILES} profiles, the most it can hold."));
        } else if let Err(why) = &check
            && !typed.is_empty()
        {
            widgets::status(ui, theme::WARN, why.clone());
        }
        if busy {
            widgets::busy(ui, "Changing the profiles…");
        }
        message(ui, p.message.as_ref());
        ui.spacing_mut().item_spacing.y = 0.0;
        self.profiles_confirm(ui);
    }

    fn profiles_confirm(&mut self, ui: &mut Ui) {
        let texts = self.profiles.confirm.as_ref().map(|c| match c {
            Confirm::Delete { name, .. } => (
                format!("Delete the profile {name}?"),
                "Its folder — the save with its progress, the ghosts of its runs and the mods' records — goes to the \
                 system's trash, and the profile leaves the list. The other profiles are not touched."
                    .to_owned(),
                "Move to the trash",
            ),
            Confirm::DeleteForGood { name, why, .. } => (
                format!("Delete the profile {name} for good?"),
                format!("The system's trash is not available here ({why}). Deleting cannot be undone."),
                "Delete permanently",
            ),
        });
        let asked = texts.as_ref().map(|(title, text, yes)| widgets::Question {
            title,
            text,
            yes,
            yes_enabled: !self.profiles.busy(),
        });
        let ctx = ui.ctx().clone();
        let Some(yes) = widgets::question(&ctx, egui::Id::new("profiles-confirm"), asked) else { return };
        let app = self.app_dir.clone();
        match self.profiles.confirm.take().filter(|_| yes) {
            Some(Confirm::Delete { id, name }) => self.profiles.delete(&ctx, &app, id, name, false),
            Some(Confirm::DeleteForGood { id, name, .. }) => self.profiles.delete(&ctx, &app, id, name, true),
            None => {}
        }
    }
}

const NAME_SHOWN: &str = "The game shows it where the console showed the gamertag (the dock, the leaderboards' own \
     row, the ghosts' headers); a server shows it over your rider. The game's Options, Player Name, changes it too.";

const NEW_TEXT: &str = "A profile of its own for another player: a new save (the game starts it from the beginning), \
     its own ghosts and name. It becomes the active one: Play starts it.";

fn message(ui: &mut Ui, message: Option<&(bool, String)>) {
    if let Some((ok, text)) = message {
        widgets::status(ui, if *ok { theme::GOOD } else { theme::ERROR }, text.clone());
    }
}
