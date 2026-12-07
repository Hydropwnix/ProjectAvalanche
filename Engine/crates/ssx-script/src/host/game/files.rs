use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use ssx_content::ContentId;
use ssx_content::runtime::OverrideFrom;
use ssx_content::user::{FileKind, Listing, UserFolder};

use crate::host::events::Callback;
use crate::host::limits::StorageCaps;
use crate::host::storage::{Store, StoreFile};
use crate::host::world::World;

#[derive(Clone, Debug, Default)]
pub struct FilesRoots {
    pub user: Option<PathBuf>,
    pub profile: Option<PathBuf>,
}

#[derive(Clone, Debug, Default)]
pub struct FilesFrame {
    pub picked: Vec<Picked>,
    pub refused: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picked {
    pub request: u64,
    pub package: String,
    pub result: Result<(FileKind, String), String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickOrder {
    pub request: u64,
    pub package: String,
    pub kind: FileKind,
    /// A second kind the dialog offers too (`options.also`, the Enhanced Menus game update): the picked file's
    /// extension says which it is.
    pub also: Option<FileKind>,
    pub title: String,
}

#[derive(Clone, Debug, Default)]
pub struct FilesOrders {
    pub picks: Vec<PickOrder>,
    pub open_folder: Vec<(String, Option<FileKind>)>,
    pub overrides: BTreeMap<String, BTreeMap<ContentId, OverrideFrom>>,
    pub slot_paused: Vec<(String, bool)>,
}

// PORT(choice): one file dialog open at a time (for every package: two dialogs over the game would leave the player
// guessing which package asked), a pick or a folder opening at most every 2 s per package (a script cannot flood the
// desktop with dialogs or file managers), a user folder listed again at most once a second (the plan's rate; no
// watcher); the console had no player files.
pub const PICK_EVERY: Duration = Duration::from_secs(2);
pub const OPEN_EVERY: Duration = Duration::from_secs(2);
pub const LIST_EVERY: Duration = Duration::from_secs(1);
pub const MAX_TITLE: usize = 128;

#[derive(Default)]
pub(crate) struct FilesState {
    root: Option<Arc<PathBuf>>,
    profile_root: Option<Arc<PathBuf>>,
    servers: BTreeSet<String>,
    folders: BTreeMap<String, UserFolder>,
    listings: BTreeMap<(String, FileKind), (Duration, Listing)>,
    pending: BTreeMap<u64, (String, Callback)>,
    next_request: u64,
    pick_at: BTreeMap<String, Duration>,
    open_at: BTreeMap<String, Duration>,
    pub(crate) overrides: BTreeMap<String, BTreeMap<ContentId, OverrideFrom>>,
    pub(crate) paused: Option<String>,
    profiles: BTreeMap<String, Store>,
}

impl FilesState {
    pub(crate) fn folder(&mut self, package: &str) -> Result<&UserFolder, String> {
        if !self.folders.contains_key(package) {
            let root = self.root.as_ref().ok_or("the game keeps no player files here")?;
            let folder = UserFolder::open(root, package)?;
            self.folders.insert(package.to_string(), folder);
        }
        self.folders.get(package).ok_or_else(|| "no user folder".into())
    }

    pub(crate) fn listing(
        &mut self,
        package: &str,
        kind: FileKind,
        now: Duration,
        fresh: bool,
    ) -> Result<&Listing, String> {
        let key = (package.to_string(), kind);
        let stale = fresh || self.listings.get(&key).is_none_or(|(at, _)| now.saturating_sub(*at) >= LIST_EVERY);
        if stale {
            let listing = self.folder(package)?.list(kind)?;
            self.listings.insert(key.clone(), (now, listing));
        }
        self.listings.get(&key).map(|(_, l)| l).ok_or_else(|| "no listing".into())
    }

    pub(crate) fn forget_listing(&mut self, package: &str, kind: FileKind) {
        self.listings.remove(&(package.to_string(), kind));
    }

    pub(crate) fn has_root(&self) -> bool {
        self.root.is_some()
    }

    pub(crate) fn pick_allowed(&self, package: &str, now: Duration) -> Result<(), String> {
        if !self.pending.is_empty() {
            return Err("a file dialog is open already".into());
        }
        if self.pick_at.get(package).is_some_and(|at| now.saturating_sub(*at) < PICK_EVERY) {
            return Err(format!("one pick every {} s", PICK_EVERY.as_secs()));
        }
        Ok(())
    }

    pub(crate) fn start_pick(&mut self, package: &str, callback: Callback, now: Duration) -> u64 {
        self.next_request += 1;
        self.pending.insert(self.next_request, (package.to_string(), callback));
        self.pick_at.insert(package.to_string(), now);
        self.next_request
    }

    pub(crate) fn open_allowed(&mut self, package: &str, now: Duration) -> bool {
        if self.open_at.get(package).is_some_and(|at| now.saturating_sub(*at) < OPEN_EVERY) {
            return false;
        }
        self.open_at.insert(package.to_string(), now);
        true
    }

    pub(crate) fn profile_store(
        &mut self,
        package: &str,
        writer: Option<&crate::host::storage::Writer>,
        caps: &StorageCaps,
    ) -> Result<&mut Store, String> {
        if self.servers.contains(package) {
            return Err("a server's resource has no store in the player's profile".into());
        }
        let root = self.profile_root.clone().ok_or("no profile is loaded")?;
        if !self.profiles.contains_key(package) {
            let store = match writer {
                None => Store::unavailable("this game keeps no script storage"),
                Some(w) if !w.settled(package) => {
                    Store::unavailable("the last instance's final write has not finished")
                }
                Some(_) => match ssx_files::create_dir_all(root.as_path()) {
                    Ok(()) => Store::open_file(&root, package, StoreFile::Profile, caps),
                    Err(e) => Store::unavailable(format!("the profile's folder cannot be made: {}", e.io())),
                },
            };
            self.profiles.insert(package.to_string(), store);
        }
        self.profiles.get_mut(package).ok_or_else(|| "no store".into())
    }
}

pub(crate) fn package_stopped(w: &mut World, name: &str) {
    let f = &mut w.game.files;
    f.servers.remove(name);
    f.folders.remove(name);
    f.listings.retain(|(p, _), _| p != name);
    f.pending.retain(|_, (p, _)| p != name);
    f.pick_at.remove(name);
    f.open_at.remove(name);
    if f.overrides.remove(name).is_some_and(|o| !o.is_empty()) {
        w.game.orders.files.overrides.insert(name.to_string(), BTreeMap::new());
    }
    if w.game.files.paused.as_deref() == Some(name) {
        w.game.files.paused = None;
        w.game.orders.files.slot_paused.push((name.to_string(), false));
    }
    w.game.orders.files.picks.retain(|p| p.package != name);
    w.game.orders.files.open_folder.retain(|(p, _)| p != name);
    if let Some(mut store) = w.game.files.profiles.remove(name)
        && store.dirty
        && let Some(writer) = &w.writer
        && !writer.queue_final(name, &mut store)
        && let Some(p) = w.packages.get(name)
    {
        p.vm.note("storage: the profile's last write could not be queued; the newest values are lost".into());
    }
}

impl crate::host::ScriptHost {
    pub fn set_files(&self, roots: FilesRoots) {
        let mut w = self.shared.lock();
        w.game.files.root = roots.user.map(Arc::new);
        w.game.files.profile_root = roots.profile.map(Arc::new);
    }

    pub fn start_server_resource(
        &self,
        pkg: crate::host::package::PackageScripts,
        storage_root: &std::path::Path,
    ) -> Result<(), String> {
        let name = pkg.name.clone();
        self.shared.lock().game.files.servers.insert(name.clone());
        let r = self.start_with_storage(pkg, storage_root);
        if r.is_err() {
            self.shared.lock().game.files.servers.remove(&name);
        }
        r
    }

    pub(crate) fn files_tick(&self, now: Duration) {
        use crate::host::call::{Errors, call_function, enter};
        use crate::value::NetValue;
        if self.shared.side != crate::host::Side::Client {
            return;
        }
        let (picked, refused) = {
            let mut w = self.shared.lock();
            let frame = &mut w.game.frame.files;
            (std::mem::take(&mut frame.picked), std::mem::take(&mut frame.refused))
        };
        for p in picked {
            let callback = {
                let mut w = self.shared.lock();
                if let Ok((kind, _)) = &p.result {
                    w.game.files.forget_listing(&p.package, *kind);
                }
                let files = &mut w.game.files;
                match files.pending.get(&p.request) {
                    Some((package, _)) if *package == p.package => files.pending.remove(&p.request),
                    _ => None,
                }
            };
            let Some((package, cb)) = callback else { continue };
            let id = p.result.and_then(|(kind, name)| ssx_content::user::UserId::new(&package, kind, &name));
            let args = match id {
                Ok(id) => [super::text(&id.to_string()), NetValue::Nil],
                Err(why) => [NetValue::Nil, super::text(&why)],
            };
            let during = format!("the pick's function ({})", cb.at);
            let _ = enter(&self.shared, &package, &during, Errors::Note, |vm| call_function(vm, &cb.key, None, &args));
            self.settle();
        }
        let every = self.shared.limits.storage.flush_every;
        let mut w = self.shared.lock();
        for (package, why) in refused {
            if let Some(p) = w.packages.get(&package) {
                p.vm.note(format!("content.override: not applied: {why}"));
            }
        }
        let World { game, writer, .. } = &mut *w;
        let Some(writer) = writer else { return };
        for (name, store) in game.files.profiles.iter_mut() {
            if store.dirty && now.saturating_sub(store.last_flush) >= every && writer.queue(name, store) {
                store.last_flush = now;
            }
        }
    }
}
