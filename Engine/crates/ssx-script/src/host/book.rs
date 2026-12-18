use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use ssx_content::manifest::SettingsPage;

use super::package::setting_value;
use super::settings::{PageValues, player_values};
use super::storage::{SETTINGS_CAPS, Store, StoreFile, Writer};
use crate::value::NetValue;

pub mod actions;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Game,
    Host,
}

struct Entry {
    page: SettingsPage,
    root: Option<PathBuf>,
    store: Store,
    owner: Owner,
    title: String,
    about: String,
}

#[derive(Default)]
struct Book {
    entries: BTreeMap<String, Entry>,
    writer: Option<Arc<Writer>>,
    serial: u64,
    actions: BTreeMap<String, actions::ActionEntry>,
    action_order: u64,
    actions_serial: u64,
}

impl Drop for Book {
    fn drop(&mut self) {
        let Some(w) = &self.writer else { return };
        for (name, e) in self.entries.iter_mut().filter(|(_, e)| e.store.dirty) {
            let _ = w.queue_final(name, &mut e.store);
        }
        for (name, e) in self.actions.iter_mut() {
            if e.store_mut().dirty {
                let _ = w.queue_final(name, e.store_mut());
            }
        }
    }
}

#[derive(Clone, Default)]
pub struct SettingsBook(Arc<Mutex<Book>>);

impl std::fmt::Debug for SettingsBook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0.try_lock() {
            Ok(b) => f.debug_struct("SettingsBook").field("pages", &b.entries.len()).finish(),
            Err(_) => f.write_str("SettingsBook (in use)"),
        }
    }
}

fn keep(b: &mut Book, package: &str, page: &SettingsPage, root: Option<&Path>) -> Option<Result<(), String>> {
    let e = b.entries.get_mut(package)?;
    if e.root.as_deref() != root {
        return Some(Err(format!("a package named {package} has its settings page in another storage folder")));
    }
    if e.page != *page {
        e.page = page.clone();
        b.serial += 1;
    }
    Some(Ok(()))
}

impl SettingsBook {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Book> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn add(
        &self,
        package: &str,
        page: SettingsPage,
        root: Option<&Path>,
        owner: Owner,
        shown: (String, String),
    ) -> Result<(), String> {
        let writer = {
            let mut b = self.lock();
            if let Some(r) = keep(&mut b, package, &page, root) {
                return r;
            }
            b.writer.clone()
        };
        let store = match root {
            None => Store::unavailable("no storage folder"),
            Some(_) if writer.as_ref().is_some_and(|w| !w.settled(package)) => {
                Store::unavailable("the last instance's final write has not finished")
            }
            Some(r) => Store::open_file(r, package, StoreFile::Settings, &SETTINGS_CAPS),
        };
        let mut b = self.lock();
        if let Some(r) = keep(&mut b, package, &page, root) {
            return r;
        }
        let Book { entries, writer, serial, .. } = &mut *b;
        let store = match (root, &*writer) {
            (Some(r), None) if store.unavailable.is_none() => match Writer::new(r.to_path_buf()) {
                Ok(w) => {
                    *writer = Some(Arc::new(w));
                    store
                }
                Err(e) => Store::unavailable(format!("the settings writer: {e}")),
            },
            _ => store,
        };
        let (title, about) = shown;
        entries
            .insert(package.to_string(), Entry { page, root: root.map(Path::to_path_buf), store, owner, title, about });
        *serial += 1;
        Ok(())
    }

    pub fn release(&self, package: &str) -> Option<String> {
        let (mut e, writer) = {
            let mut b = self.lock();
            if b.entries.get(package).is_none_or(|e| e.owner != Owner::Host) {
                return None;
            }
            let e = b.entries.remove(package)?;
            b.serial += 1;
            (e, b.writer.clone())
        };
        let lost = e.store.dirty && !writer.is_some_and(|w| w.queue_final(package, &mut e.store));
        lost.then(|| "settings: the player's last change could not be queued; it is lost".to_string())
    }
    pub fn values(&self, package: &str) -> Vec<(String, toml::Value)> {
        let mut b = self.lock();
        b.entries.get_mut(package).map(|e| player_values(&e.page, &mut e.store)).unwrap_or_default()
    }

    pub fn serial(&self) -> u64 {
        self.lock().serial
    }

    pub fn pages(&self) -> Vec<PageValues> {
        let mut b = self.lock();
        let mut out = Vec::new();
        for (name, e) in b.entries.iter_mut() {
            let mine = player_values(&e.page, &mut e.store);
            let values = e
                .page
                .controls
                .iter()
                .map(|c| {
                    let v =
                        mine.iter().find(|(n, _)| *n == c.name).map_or_else(|| c.default.clone(), |(_, v)| v.clone());
                    (c.name.clone(), v)
                })
                .collect();
            let page = e.page.clone();
            out.push(PageValues {
                package: name.clone(),
                page,
                values,
                title: e.title.clone(),
                about: e.about.clone(),
            });
        }
        out
    }

    pub fn set(&self, package: &str, name: &str, value: &toml::Value) -> Result<NetValue, String> {
        let mut b = self.lock();
        let Book { entries, writer, serial, .. } = &mut *b;
        let e = entries.get_mut(package).ok_or("the package has no settings page")?;
        let control = e.page.control(name).ok_or("its page has no such setting")?;
        let v = control.check(value)?;
        let net = setting_value(&v, 0)?;
        if let Some(why) = &e.store.unavailable {
            return Err(format!("the package's settings cannot be kept: {why}"));
        }
        e.store.set(name, Some(&net), &SETTINGS_CAPS)?;
        if let Some(w) = writer {
            w.queue(package, &mut e.store);
        }
        *serial += 1;
        Ok(net)
    }

    pub fn flush(&self) -> Vec<(String, String)> {
        let mut b = self.lock();
        let Book { entries, writer, actions, .. } = &mut *b;
        let Some(w) = writer else { return Vec::new() };
        for (name, e) in entries.iter_mut() {
            if e.store.dirty {
                w.queue(name, &mut e.store);
            }
        }
        for (name, e) in actions.iter_mut() {
            if e.store_mut().dirty {
                w.queue(name, e.store_mut());
            }
        }
        w.results()
            .into_iter()
            .filter_map(|(name, r)| r.err().map(|e| (name, format!("settings: the write failed: {e}"))))
            .collect()
    }
}

#[cfg(test)]
mod tests;
