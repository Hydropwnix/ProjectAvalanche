use std::path::{Path, PathBuf};

use ssx_content::manifest::Action;

use super::{Book, SettingsBook};
use crate::host::storage::{ACTIONS_CAPS, Store, StoreFile, Writer};
use crate::value::NetValue;

pub const MAX_INPUT_ID: usize = 32;

pub fn input_id(s: &str) -> bool {
    (1..=MAX_INPUT_ID).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_:".contains(&b))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Slot {
    Untouched,
    Cleared,
    Bound(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bound {
    pub key: Option<(String, String)>,
    pub pad: Option<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageActions {
    pub package: String,
    pub title: String,
    pub about: String,
    pub order: u64,
    pub actions: Vec<Action>,
    pub slots: Vec<(Slot, Slot)>,
}

pub(super) struct ActionEntry {
    actions: Vec<Action>,
    root: Option<PathBuf>,
    store: Store,
    order: u64,
    title: String,
    about: String,
    bound: Vec<Bound>,
}

impl ActionEntry {
    pub(super) fn store_mut(&mut self) -> &mut Store {
        &mut self.store
    }
}

fn stored(store: &Store, id: &str) -> (Slot, Slot) {
    let untouched = (Slot::Untouched, Slot::Untouched);
    let Some(NetValue::Table(entries)) = store.get(id) else { return untouched };
    let mut out = untouched.clone();
    for (k, v) in entries {
        let slot = match v {
            NetValue::Bool(false) => Slot::Cleared,
            NetValue::String(b) => match String::from_utf8(b) {
                Ok(s) if input_id(&s) => Slot::Bound(s),
                _ => return untouched,
            },
            _ => return untouched,
        };
        match k {
            NetValue::String(k) if k == b"key" => out.0 = slot,
            NetValue::String(k) if k == b"pad" => out.1 = slot,
            _ => return untouched,
        }
    }
    out
}

fn value_of(slots: &(Slot, Slot)) -> Option<NetValue> {
    let mut t = Vec::new();
    for (name, slot) in [("key", &slots.0), ("pad", &slots.1)] {
        let v = match slot {
            Slot::Untouched => continue,
            Slot::Cleared => NetValue::Bool(false),
            Slot::Bound(id) => NetValue::String(id.as_bytes().to_vec()),
        };
        t.push((NetValue::String(name.as_bytes().to_vec()), v));
    }
    (!t.is_empty()).then_some(NetValue::Table(t))
}

fn prune(store: &mut Store, actions: &[Action]) {
    let stale: Vec<String> =
        store.key_names().filter(|k| !actions.iter().any(|a| a.id == *k)).map(str::to_string).collect();
    for k in stale {
        let _ = store.set(&k, None, &ACTIONS_CAPS);
    }
}

impl SettingsBook {
    pub fn add_actions(
        &self,
        package: &str,
        actions: Vec<Action>,
        root: Option<&Path>,
        shown: (String, String),
    ) -> Result<(), String> {
        let writer = {
            let mut b = self.lock();
            if let Some(r) = keep_actions(&mut b, package, &actions, root) {
                return r;
            }
            b.writer.clone()
        };
        let store = match root {
            None => Store::unavailable("no storage folder"),
            Some(_) if writer.as_ref().is_some_and(|w| !w.settled(package)) => {
                Store::unavailable("the last instance's final write has not finished")
            }
            Some(r) => Store::open_file(r, package, StoreFile::Actions, &ACTIONS_CAPS),
        };
        let mut b = self.lock();
        if let Some(r) = keep_actions(&mut b, package, &actions, root) {
            return r;
        }
        let book = &mut *b;
        let mut store = match (root, &book.writer) {
            (Some(r), None) if store.unavailable.is_none() => match Writer::new(r.to_path_buf()) {
                Ok(w) => {
                    book.writer = Some(std::sync::Arc::new(w));
                    store
                }
                Err(e) => Store::unavailable(format!("the settings writer: {e}")),
            },
            _ => store,
        };
        prune(&mut store, &actions);
        let (title, about) = shown;
        book.action_order += 1;
        let order = book.action_order;
        let bound = vec![Bound::default(); actions.len()];
        let entry = ActionEntry { actions, root: root.map(Path::to_path_buf), store, order, title, about, bound };
        book.actions.insert(package.to_string(), entry);
        book.actions_serial += 1;
        Ok(())
    }

    pub fn release_actions(&self, package: &str) -> Option<String> {
        let (mut e, writer) = {
            let mut b = self.lock();
            let e = b.actions.remove(package)?;
            b.actions_serial += 1;
            (e, b.writer.clone())
        };
        let lost = e.store.dirty && !writer.is_some_and(|w| w.queue_final(package, &mut e.store));
        lost.then(|| "actions: the player's last binding could not be queued; it is lost".to_string())
    }

    pub fn has_actions(&self, package: &str) -> bool {
        self.lock().actions.contains_key(package)
    }

    pub fn actions_serial(&self) -> u64 {
        self.lock().actions_serial
    }

    pub fn package_actions(&self) -> Vec<PackageActions> {
        let b = self.lock();
        b.actions
            .iter()
            .map(|(name, e)| PackageActions {
                package: name.clone(),
                title: e.title.clone(),
                about: e.about.clone(),
                order: e.order,
                actions: e.actions.clone(),
                slots: e.actions.iter().map(|a| stored(&e.store, &a.id)).collect(),
            })
            .collect()
    }

    pub fn set_slot(&self, package: &str, action: &str, pad: bool, slot: Slot) -> Result<(), String> {
        if let Slot::Bound(id) = &slot
            && !input_id(id)
        {
            return Err(format!("a key id is 1 to {MAX_INPUT_ID} bytes of a-z 0-9 _ :"));
        }
        let mut b = self.lock();
        let book = &mut *b;
        let e = book.actions.get_mut(package).ok_or("the package has no actions")?;
        if !e.actions.iter().any(|a| a.id == action) {
            return Err("the package has no action of this id".into());
        }
        if let Some(why) = &e.store.unavailable {
            return Err(format!("the package's bindings cannot be kept: {why}"));
        }
        let mut slots = stored(&e.store, action);
        if pad {
            slots.1 = slot
        } else {
            slots.0 = slot
        }
        e.store.set(action, value_of(&slots).as_ref(), &ACTIONS_CAPS)?;
        if let Some(w) = &book.writer {
            w.queue(package, &mut e.store);
        }
        book.actions_serial += 1;
        Ok(())
    }

    pub fn set_bound(&self, package: &str, bound: Vec<Bound>) -> Result<(), String> {
        let mut b = self.lock();
        let e = b.actions.get_mut(package).ok_or("the package has no actions")?;
        if bound.len() != e.actions.len() {
            return Err(format!("{} bindings for {} actions", bound.len(), e.actions.len()));
        }
        e.bound = bound;
        Ok(())
    }

    pub fn binding(&self, package: &str, action: &str) -> Result<Bound, String> {
        let b = self.lock();
        let e = b.actions.get(package).ok_or("the package declares no actions ([actions] in resource.toml)")?;
        let at = e.actions.iter().position(|a| a.id == action).ok_or("the package declares no action of this id")?;
        Ok(e.bound.get(at).cloned().unwrap_or_default())
    }
}

fn keep_actions(b: &mut Book, package: &str, actions: &[Action], root: Option<&Path>) -> Option<Result<(), String>> {
    let e = b.actions.get_mut(package)?;
    if e.root.as_deref() != root {
        return Some(Err(format!("a package named {package} has its actions in another storage folder")));
    }
    if e.actions != actions {
        e.actions = actions.to_vec();
        e.bound = vec![Bound::default(); actions.len()];
        prune(&mut e.store, actions);
        b.actions_serial += 1;
    }
    Some(Ok(()))
}

#[cfg(test)]
mod tests;
