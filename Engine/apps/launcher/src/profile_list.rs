use std::path::{Path, PathBuf};

use eframe::egui;
use ssx_assets::profiles::{List, ProfileError, ProfileId, Store};

use crate::jobs::Background;

pub struct Snapshot {
    pub list: Result<List, ProfileError>,
    pub playing: Vec<ProfileId>,
}

impl Snapshot {
    fn read(store: &Store) -> Self {
        match store.read_playing() {
            Ok((list, playing)) => Snapshot { list: Ok(list), playing },
            Err(e) => Snapshot { list: Err(e), playing: Vec::new() },
        }
    }
}

pub enum Confirm {
    Delete { id: ProfileId, name: String },
    DeleteForGood { id: ProfileId, name: String, why: String },
}

struct Done {
    snapshot: Snapshot,
    message: Option<(bool, String)>,
    select: Option<ProfileId>,
    ask: Option<Confirm>,
}

#[derive(Default)]
pub struct ProfilesPage {
    pub snapshot: Option<Snapshot>,
    pub selected: Option<ProfileId>,
    pub new_name: String,
    pub rename: Option<(ProfileId, String)>,
    pub confirm: Option<Confirm>,
    pub message: Option<(bool, String)>,
    job: Option<Background<Done>>,
    read_due: bool,
}

pub fn shown_name(name: Option<&str>) -> String {
    name.map_or_else(|| "No name yet".to_owned(), crate::ui::widgets::shown)
}

impl ProfilesPage {
    pub fn store(app_dir: &Path) -> Store {
        Store::new(app_dir)
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub fn active(&self) -> Option<(&ProfileId, Option<&str>)> {
        let list = self.snapshot.as_ref()?.list.as_ref().ok()?;
        let entry = list.active_entry()?;
        Some((&entry.id, entry.name.as_deref()))
    }

    pub fn active_save(&self, app_dir: &Path) -> Option<PathBuf> {
        self.active().map(|(id, _)| Self::store(app_dir).save_path(id))
    }

    pub fn poll(&mut self, ctx: &egui::Context, app_dir: &Path) -> bool {
        let Some(done) = self.job.as_ref().and_then(Background::take) else { return false };
        self.job = None;
        if std::mem::take(&mut self.read_due) {
            self.refresh(ctx, app_dir);
        }
        if let Ok(list) = &done.snapshot.list {
            let gone = self.selected.as_ref().is_some_and(|id| list.get(id).is_none());
            if gone || self.selected.is_none() {
                self.selected = Some(list.active.clone());
            }
            if let Some(id) = done.select {
                self.selected = Some(id);
            }
            if self.rename.as_ref().is_some_and(|(id, _)| list.get(id).is_none()) {
                self.rename = None;
            }
        }
        self.snapshot = Some(done.snapshot);
        if done.message.is_some() {
            self.message = done.message;
        }
        if done.ask.is_some() {
            self.confirm = done.ask;
        }
        true
    }

    fn run(&mut self, ctx: &egui::Context, app_dir: &Path, f: impl FnOnce(&Store) -> Done + Send + 'static) {
        if self.job.is_some() {
            return;
        }
        let store = Self::store(app_dir);
        self.job = Some(Background::spawn(ctx, move || f(&store)));
    }

    pub fn refresh(&mut self, ctx: &egui::Context, app_dir: &Path) {
        if self.job.is_some() {
            self.read_due = true;
            return;
        }
        self.run(ctx, app_dir, |store| match store.open() {
            Ok(opened) => {
                let message = opened.migrated.map(|m| (true, migrated_line(&m)));
                Done { snapshot: Snapshot::read(store), message, select: None, ask: None }
            }
            Err(e) => {
                let snapshot = Snapshot { list: Err(e), playing: Vec::new() };
                Done { snapshot, message: None, select: None, ask: None }
            }
        });
    }

    pub fn create(&mut self, ctx: &egui::Context, app_dir: &Path, name: String) {
        self.run(ctx, app_dir, move |store| {
            let (message, select) = match store.create(&name) {
                Ok((list, id)) => {
                    let name = list.get(&id).and_then(|e| e.name.clone()).unwrap_or_default();
                    (format!("Profile {} created; Play starts it now.", crate::ui::widgets::shown(&name)), Some(id))
                }
                Err(e) => (format!("Not created: {e}"), None),
            };
            let ok = select.is_some();
            Done { snapshot: Snapshot::read(store), message: Some((ok, message)), select, ask: None }
        });
    }

    pub fn rename(&mut self, ctx: &egui::Context, app_dir: &Path, id: ProfileId, name: String) {
        self.rename = None;
        self.run(ctx, app_dir, move |store| {
            let message = match store.rename(&id, &name) {
                Ok(list) => {
                    (true, format!("Renamed to {}.", shown_name(list.get(&id).and_then(|e| e.name.as_deref()))))
                }
                Err(e) => (false, format!("Not renamed: {e}")),
            };
            Done { snapshot: Snapshot::read(store), message: Some(message), select: None, ask: None }
        });
    }

    pub fn set_active(&mut self, ctx: &egui::Context, app_dir: &Path, id: ProfileId) {
        self.run(ctx, app_dir, move |store| {
            let message = match store.set_active(&id) {
                Ok(list) => {
                    let name = shown_name(list.get(&id).and_then(|e| e.name.as_deref()));
                    (true, format!("Play starts {name} now."))
                }
                Err(e) => (false, format!("Not changed: {e}")),
            };
            Done { snapshot: Snapshot::read(store), message: Some(message), select: None, ask: None }
        });
    }

    pub fn delete(&mut self, ctx: &egui::Context, app_dir: &Path, id: ProfileId, name: String, permanently: bool) {
        self.run(ctx, app_dir, move |store| {
            let mut refused = None;
            let done = store.delete(&id, |dir| {
                if permanently {
                    return std::fs::remove_dir_all(dir).map_err(|e| e.to_string());
                }
                crate::system_trash::delete(dir).map_err(|why| {
                    let e = format!("the system's trash: {why}");
                    refused = Some(why);
                    e
                })
            });
            let (message, ask) = match (done, refused) {
                (Ok(_), _) => {
                    let how = if permanently { "deleted" } else { "moved to the trash" };
                    (Some((true, format!("Profile {name}: {how}."))), None)
                }
                (Err(_), Some(why)) if !permanently => (None, Some(Confirm::DeleteForGood { id, name, why })),
                (Err(e), _) => (Some((false, format!("Profile {name}: not deleted: {e}"))), None),
            };
            Done { snapshot: Snapshot::read(store), message, select: None, ask }
        });
    }

    pub fn repair(&mut self, ctx: &egui::Context, app_dir: &Path) {
        self.run(ctx, app_dir, |store| {
            let message = match store.repair() {
                Ok(r) => {
                    let mut line = match (&r.kept, &r.migrated) {
                        (_, Some(m)) => migrated_line(m),
                        (Some(kept), None) => format!(
                            "A new list with the {} profile folders found; the unreadable one is kept as {}. Their \
                             progress is there; their names are not: name them again.",
                            r.adopted,
                            kept.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                        ),
                        (None, None) => "The list reads: nothing to repair.".to_owned(),
                    };
                    if r.left_out > 0 {
                        line.push_str(&format!(" {} more folders are left out (at most 32 profiles).", r.left_out));
                    }
                    (true, line)
                }
                Err(e) => (false, format!("Not repaired: {e}")),
            };
            Done { snapshot: Snapshot::read(store), message: Some(message), select: None, ask: None }
        });
    }
}

fn migrated_line(m: &ssx_assets::profiles::Migrated) -> String {
    const WORDS: [&str; 3] = ["save", "mod records", "ghosts"];
    let what: Vec<&str> = ssx_assets::profiles::PROFILE_FILES
        .iter()
        .zip(WORDS)
        .filter(|(file, _)| m.copied.iter().any(|c| c == *file))
        .map(|(_, word)| word)
        .collect();
    let progress = match what.as_slice() {
        [] => "a new profile (no save yet)".to_owned(),
        [one] => format!("a copy of your {one}"),
        [first @ .., last] => format!("a copy of your {} and {last}", first.join(", ")),
    };
    let name = match (&m.name, &m.name_note) {
        (Some(n), _) => format!(", named {}", crate::ui::widgets::shown(n)),
        (None, Some(note)) => format!("; its name is not taken ({note})"),
        (None, None) => String::new(),
    };
    format!("Profiles are set up: the first holds {progress}{name}. The Saves folder is left as it was.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ssx_assets::profiles::{Migrated, PROFILE_FILES};

    #[test]
    fn the_migrations_line_names_what_it_copied() {
        let id = ProfileId::parse("0123456789abcdef").unwrap();
        let m = |copied: &[&'static str], name: Option<&str>, note: Option<&str>| Migrated {
            id: id.clone(),
            name: name.map(str::to_owned),
            copied: copied.to_vec(),
            name_note: note.map(str::to_owned),
        };
        let line = migrated_line(&m(&[], None, None));
        assert_eq!(
            line,
            "Profiles are set up: the first holds a new profile (no save yet). The Saves folder is left as it was."
        );
        assert!(
            migrated_line(&m(&[PROFILE_FILES[0]], Some("Elise"), None)).contains("a copy of your save, named Elise.")
        );
        let all = migrated_line(&m(&PROFILE_FILES, None, Some("too long")));
        assert!(
            all.contains("a copy of your save, mod records and ghosts; its name is not taken (too long)."),
            "{all}"
        );
    }
}
