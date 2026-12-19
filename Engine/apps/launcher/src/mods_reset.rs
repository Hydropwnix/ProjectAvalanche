use std::path::Path;

use eframe::egui::{self, Id, Ui};
use ssx_assets::profiles::reset::{self, Group, Groups, Owner, Plan};
use ssx_assets::profiles::{ProfileError, ProfileId, Store};
use ssx_content::manifest::Manifest;

use crate::ui::widgets;

// PORT(choice): Reset progress… clears the active profile's Progress by default and its Unlocks and items only when
// checked; Remove…'s check resets Progress alone in every profile before the folder goes (refused while a game plays
// one); the console had no mods to reset.
pub const DEFAULT: Groups = Groups { progress: true, unlocks: false };

pub struct ResetAsk {
    pub title: String,
    pub owner: Owner,
    pub profile: ProfileId,
    pub profile_name: String,
    pub groups: Groups,
    pub preview: Result<[Plan; 2], String>,
    pub playing: bool,
}

pub fn ask(app_dir: &Path, title: &str, manifest: &Manifest) -> Result<ResetAsk, String> {
    let store = Store::new(app_dir);
    let (list, playing) = store.read_playing().map_err(|e| e.to_string())?;
    let profile = list.active.clone();
    let profile_name = list.get(&profile).and_then(|e| e.name.clone()).unwrap_or_else(|| "(no name yet)".into());
    let owner = Owner::of(manifest);
    let save = store.save_path(&profile);
    let one = |g: Groups| reset::preview(&save, &owner, g).map_err(|e| e.to_string());
    let preview = one(Groups { progress: true, unlocks: false })
        .and_then(|p| Ok([p, one(Groups { progress: false, unlocks: true })?]));
    Ok(ResetAsk {
        title: title.to_string(),
        owner,
        playing: playing.contains(&profile),
        profile,
        profile_name,
        groups: DEFAULT,
        preview,
    })
}

pub fn texts(a: &ResetAsk) -> (String, String, &'static str) {
    let namespaces: Vec<&str> = a.owner.namespaces.iter().map(String::as_str).collect();
    (
        format!("Reset {}'s progress?", a.title),
        format!(
            "In the profile {}: what it keeps of this mod (the ids of {}) beside its save is cleared — the groups \
             chosen below. Credits spent are not returned and the game's own save is not changed; the file is kept \
             as ….before-reset<n> (the newest three). The mod's music switches stay.",
            a.profile_name,
            namespaces.join(", ")
        ),
        "Reset",
    )
}

pub fn can_go(a: &ResetAsk) -> bool {
    let Ok([p, u]) = &a.preview else { return false };
    !a.playing && ((a.groups.progress && !p.is_empty()) || (a.groups.unlocks && !u.is_empty()))
}

pub fn body(ui: &mut Ui, a: &mut ResetAsk) -> Vec<Id> {
    let mut own = Vec::new();
    let plans = a.preview.as_ref().ok();
    let groups = [
        (
            Group::Progress,
            "scores, medals, attempts, drop states, visits, records, opener marks, per-profile script values",
        ),
        (Group::Unlocks, "rider unlocks and stats, owned items, a disc rider's equipped item of it, run-time items"),
    ];
    for (i, (g, what)) in groups.into_iter().enumerate() {
        let on = match g {
            Group::Progress => &mut a.groups.progress,
            Group::Unlocks => &mut a.groups.unlocks,
        };
        let r = widgets::check(ui, Id::new(("mods-reset-group", i)), g.title(), on, plans.is_some());
        own.push(r.id);
        let counts = plans.map_or(String::new(), |p| format!(" — now {}", p[i].counts(g)));
        crate::ui::dialog::line(ui, &format!("{what}{counts}"), false);
    }
    match &a.preview {
        Err(why) => crate::ui::dialog::line(ui, &format!("Cannot be reset: {why}"), true),
        Ok(_) if a.playing => {
            crate::ui::dialog::line(ui, "The game is playing this profile: close the game first.", true)
        }
        Ok([p, u]) if p.is_empty() && u.is_empty() => {
            crate::ui::dialog::line(ui, "The profile keeps nothing of this mod.", false)
        }
        Ok(_) => {}
    }
    let (rules, open) = crate::ui::dialog::disclosure(ui, Id::new("mods-reset-rules"), "The rule per entry type");
    own.push(rules.id);
    if open {
        for (what, rule) in reset::RULES {
            crate::ui::dialog::line(ui, &format!("{what}: {rule}"), false);
        }
        crate::ui::dialog::line(
            ui,
            "Another mod's entries stay, also where they hold this mod's item; so do its own ghosts of added events \
             (none matches a best after the reset).",
            false,
        );
    }
    if rules.clicked() {
        rules.scroll_to_me_animation(Some(egui::Align::TOP), egui::style::ScrollAnimation::none());
    }
    own
}

pub fn run(app_dir: &Path, a: &ResetAsk) -> (bool, String) {
    let store = Store::new(app_dir);
    match reset::reset(&store, &a.profile, &a.owner, a.groups) {
        Ok(done) => (true, format!("{} in {}: {}", a.title, a.profile_name, reset::report(&done).join("; "))),
        Err(e) => (false, format!("{}: not reset: {e}", a.title)),
    }
}

pub fn reset_then_trash(app_dir: &Path, owner: &Owner, folder: &Path) -> Result<(String, Result<(), String>), String> {
    let store = Store::new(app_dir);
    match reset::reset_every(&store, owner, DEFAULT, || crate::system_trash::delete(folder)) {
        Ok((done, trashed)) => {
            let n = done.iter().filter(|(_, d)| !d.plan.is_empty()).count();
            Ok((format!("its progress reset in {n} of {} profiles", done.len()), trashed))
        }
        Err(ProfileError::InUse(_)) => Err("the game is playing a profile: close the game first".into()),
        Err(e) => Err(e.to_string()),
    }
}
