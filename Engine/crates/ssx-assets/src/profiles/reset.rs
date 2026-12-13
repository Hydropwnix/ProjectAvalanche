use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ssx_content::item::ItemId;
use ssx_content::manifest::Manifest;
use ssx_content::profile_state::{ModState, StateValue, state_path};
use ssx_content::{BASE_NAMESPACE, ContentId, Kind};

use super::store::{Kind as FileKind, kind};
use super::{ProfileError, ProfileId, Store};
use crate::career::profile::mod_state::SLOTS;
use crate::content::characters::career::{content_key, pants_key};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    Progress,
    Unlocks,
}

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Group::Progress => "Progress",
            Group::Unlocks => "Unlocks and items",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Groups {
    pub progress: bool,
    pub unlocks: bool,
}

impl Groups {
    fn has(self, g: Group) -> bool {
        match g {
            Group::Progress => self.progress,
            Group::Unlocks => self.unlocks,
        }
    }
}

pub const UNLOCK_FIELDS: [&str; 8] = [
    "owned",
    "unlocked",
    "money_earned",
    "next_level_offset",
    "max_achieved_level",
    "max_purchased_level",
    "last_rider",
    "purchased",
];

const KEPT_SWITCH: &str = "on";

pub const RULES: [(&str, &str); 9] = [
    ("Events, peaks, ranges", "drop state, scores, splits, medals, attempts, visits: Progress; purchased: Unlocks"),
    ("Maps", "each mode's records: Progress"),
    ("Riders", "unlocked, owned, stats, equipped slots, last rider: Unlocks and items"),
    ("Items", "owned: Unlocks and items"),
    ("Songs", "opener marks: Progress; the music switch is kept"),
    ("Tricks, movies, other entries", "every field: Progress"),
    ("Disc riders", "a slot holding one of its items: Unlocks and items"),
    ("Run-time items", "Unlocks and items (the save's own row stays: a plain item of its base)"),
    ("Script values", "the profile's values of its scripts: Progress"),
];

// PORT(choice): a reset sorts a package's fields into two groups: Unlocks and items (the slots' `_id`/`_src` and
// UNLOCK_FIELDS, a disc rider's slot holding one of its items, its run-time items) and Progress (every other field, its
// script values); a song's `on` switch is a setting no reset clears; an id is the package's when its namespace is
// exactly the package's name or one it `replaces`. The console kept no mod state, and its own save is never changed.
pub fn group_of(id: &ContentId, field: &str) -> Option<Group> {
    if id.kind() == Kind::Music && field == KEPT_SWITCH {
        return None;
    }
    let slot = SLOTS.iter().any(|s| field.strip_prefix(s).is_some_and(|r| r == "_id" || r == "_src"));
    Some(if slot || UNLOCK_FIELDS.contains(&field) { Group::Unlocks } else { Group::Progress })
}

const ITEM_KINDS: [Kind; 2] = [Kind::Gear, Kind::Board];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner {
    pub name: String,
    pub namespaces: BTreeSet<String>,
    pub items: BTreeSet<ContentId>,
}

impl Owner {
    pub fn of(m: &Manifest) -> Owner {
        let name = m.resource.name.clone();
        let mut namespaces: BTreeSet<String> = m.resource.replaces.iter().cloned().collect();
        namespaces.insert(name.clone());
        let items = ITEM_KINDS.iter().flat_map(|&k| m.ids_of(k)).cloned().collect();
        Owner { name, namespaces, items }
    }

    pub fn owns(&self, id: &ContentId) -> bool {
        self.namespaces.contains(id.namespace())
    }

    fn item_keys(&self, state: &ModState) -> BTreeSet<u32> {
        let named = state.entries.keys().filter(|id| ITEM_KINDS.contains(&id.kind()) && self.owns(id));
        self.items.iter().chain(named).flat_map(|id| [content_key(id), pants_key(id)]).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cleared {
    pub id: ContentId,
    pub field: String,
    pub group: Group,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub fields: Vec<Cleared>,
    pub items: Vec<ItemId>,
    pub scripts: Vec<PathBuf>,
    pub switches_kept: usize,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.items.is_empty() && self.scripts.is_empty()
    }

    pub fn counts(&self, g: Group) -> Counts {
        let fields: Vec<&Cleared> = self.fields.iter().filter(|c| c.group == g).collect();
        let entries: BTreeSet<&ContentId> = fields.iter().map(|c| &c.id).collect();
        Counts {
            entries: entries.len(),
            fields: fields.len(),
            items: if g == Group::Unlocks { self.items.len() } else { 0 },
            scripts: if g == Group::Progress { self.scripts.len() } else { 0 },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub entries: usize,
    pub fields: usize,
    pub items: usize,
    pub scripts: usize,
}

impl std::fmt::Display for Counts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        write!(f, "{} of {}", n(self.fields, "field", "fields"), n(self.entries, "entry", "entries"))?;
        if self.items > 0 {
            write!(f, ", {}", n(self.items, "run-time item", "run-time items"))?;
        }
        if self.scripts > 0 {
            write!(f, ", {}", n(self.scripts, "script value file", "script value files"))?;
        }
        Ok(())
    }
}

pub fn plan(state: &ModState, owner: &Owner, groups: Groups, scripts: Vec<PathBuf>) -> Plan {
    let mut p = Plan::default();
    for (id, fields) in state.entries.iter().filter(|(id, _)| owner.owns(id)) {
        for field in fields.keys() {
            match group_of(id, field) {
                Some(group) if groups.has(group) => {
                    p.fields.push(Cleared { id: id.clone(), field: field.clone(), group })
                }
                Some(_) => {}
                None => p.switches_kept += 1,
            }
        }
    }
    if groups.unlocks {
        let keys = owner.item_keys(state);
        let riders =
            state.entries.iter().filter(|(id, _)| id.namespace() == BASE_NAMESPACE && id.kind() == Kind::Character);
        for (id, fields) in riders {
            for slot in SLOTS {
                let (fid, fsrc) = (format!("{slot}_id"), format!("{slot}_src"));
                let held = match fields.get(&fid) {
                    Some(StateValue::Int(k)) => u32::try_from(*k).is_ok_and(|k| keys.contains(&k)),
                    _ => false,
                };
                if held {
                    for f in [fid, fsrc].into_iter().filter(|f| fields.contains_key(f)) {
                        p.fields.push(Cleared { id: id.clone(), field: f, group: Group::Unlocks });
                    }
                }
            }
        }
        p.items = state.items.keys().filter(|i| owner.namespaces.contains(i.package())).cloned().collect();
    }
    if groups.progress {
        p.scripts = scripts;
    }
    p
}

pub fn apply(state: &mut ModState, plan: &Plan) {
    for c in &plan.fields {
        if let Some(fields) = state.entries.get_mut(&c.id) {
            fields.remove(&c.field);
            if fields.is_empty() {
                state.entries.remove(&c.id);
            }
        }
    }
    for i in &plan.items {
        state.items.remove(i);
    }
}

// PORT(choice): a reset keeps the file it changes as `<file>.before-reset<n>` (n one above the highest there, from 1)
// and only the newest three of them, deleting older ones (plain files of that name only); the scan of the folder for
// them stops at 4096 entries (a reset is refused past it). The state file is kept as its bytes were; a script value
// file is renamed. The console had no mod state to reset.
pub const BACKUPS: usize = 3;
const BACKUP_SUFFIX: &str = ".before-reset";
const MAX_SCAN: usize = 4096;

pub fn scripts_root(save: &Path) -> PathBuf {
    let mut s = save.as_os_str().to_owned();
    s.push(".scripts");
    PathBuf::from(s)
}

pub fn script_files(save: &Path, owner: &Owner) -> Result<Vec<PathBuf>, ProfileError> {
    let root = scripts_root(save);
    match kind(&root)? {
        FileKind::Missing => return Ok(Vec::new()),
        FileKind::Folder => {}
        _ => return Err(ProfileError::Foreign(root, "a folder")),
    }
    let mut out = Vec::new();
    for ns in &owner.namespaces {
        let dir = root.join(ns);
        match kind(&dir)? {
            FileKind::Missing => continue,
            FileKind::Folder => {}
            _ => return Err(ProfileError::Foreign(dir, "a folder")),
        }
        let file = dir.join("profile.bin");
        match kind(&file)? {
            FileKind::Missing => {}
            FileKind::File => out.push(file),
            _ => return Err(ProfileError::Foreign(file, "a plain file")),
        }
    }
    Ok(out)
}

fn read_state(save: &Path) -> Result<(ModState, Option<Vec<u8>>), ProfileError> {
    use std::io::Read;
    let path = state_path(save);
    let mut file = match ssx_files::open_plain(&path) {
        Ok(Some(f)) => f,
        Ok(None) => return Err(ProfileError::Foreign(path, "a plain file")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((ModState::default(), None)),
        Err(e) => return Err(e.into()),
    };
    let cap = ssx_content::profile_state::MAX_FILE_BYTES;
    let mut bytes = Vec::new();
    (&mut file).take(cap + 1).read_to_end(&mut bytes).map_err(|e| super::store::io(&path, &e))?;
    if bytes.len() as u64 > cap {
        return Err(ProfileError::Io(format!("{}: over {cap} bytes; not changed", shown(&path))));
    }
    let state = ModState::parse(&bytes).map_err(|ps| {
        let first: Vec<String> = ps.iter().take(3).map(|(l, c, m)| format!("{l}:{c}: {m}")).collect();
        let more = ps.len().saturating_sub(3);
        let more = if more > 0 { format!(" (and {more} more)") } else { String::new() };
        ProfileError::Io(format!("{} does not read ({}{more}); not changed", shown(&path), first.join("; ")))
    })?;
    Ok((state, Some(bytes)))
}

fn shown(p: &Path) -> String {
    ssx_core::text::shown_max(&p.to_string_lossy(), ssx_core::text::PATH_CHARS).to_string()
}

fn backups_of(file: &Path) -> Result<(Vec<(u32, PathBuf)>, PathBuf), ProfileError> {
    let (Some(dir), Some(name)) = (file.parent(), file.file_name().and_then(|n| n.to_str())) else {
        return Err(ProfileError::Io(format!("{}: no folder or name", shown(file))));
    };
    let prefix = format!("{name}{BACKUP_SUFFIX}");
    let mut found = Vec::new();
    for (i, entry) in std::fs::read_dir(dir).map_err(|e| super::store::io(dir, &e))?.enumerate() {
        if i >= MAX_SCAN {
            return Err(ProfileError::Io(format!("{}: more than {MAX_SCAN} entries; not changed", shown(dir))));
        }
        let entry = entry.map_err(|e| super::store::io(dir, &e))?;
        let n = entry.file_name().to_str().and_then(|n| n.strip_prefix(&prefix)).and_then(|n| {
            (!n.is_empty() && !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()))
                .then(|| n.parse::<u32>().ok())?
        });
        if let Some(n) = n {
            found.push((n, entry.path()));
        }
    }
    found.sort();
    let next = found.last().map_or(Some(1), |(n, _)| n.checked_add(1));
    let next = next.ok_or_else(|| ProfileError::Io(format!("{}: no backup number left", shown(file))))?;
    Ok((found, dir.join(format!("{prefix}{next}"))))
}

fn prune(file: &Path) -> Result<Vec<PathBuf>, ProfileError> {
    let (found, _) = backups_of(file)?;
    let mut gone = Vec::new();
    for (_, path) in found.iter().rev().skip(BACKUPS) {
        if kind(path)? == FileKind::File {
            std::fs::remove_file(path).map_err(|e| super::store::io(path, &e))?;
            gone.push(path.clone());
        }
    }
    Ok(gone)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Done {
    pub plan: Plan,
    pub backup: Option<PathBuf>,
    pub scripts: Vec<PathBuf>,
}

pub fn preview(save: &Path, owner: &Owner, groups: Groups) -> Result<Plan, ProfileError> {
    let (state, _) = read_state(save)?;
    Ok(plan(&state, owner, groups, script_files(save, owner)?))
}

pub fn reset_at(save: &Path, owner: &Owner, groups: Groups) -> Result<Done, ProfileError> {
    let (mut state, bytes) = read_state(save)?;
    let plan = plan(&state, owner, groups, script_files(save, owner)?);
    let mut done = Done::default();
    if !plan.fields.is_empty() || !plan.items.is_empty() {
        let path = state_path(save);
        let (_, backup) = backups_of(&path)?;
        ssx_files::create(&backup, bytes.as_deref().unwrap_or_default(), &ssx_files::Options::new())?;
        apply(&mut state, &plan);
        state.write_file(&path).map_err(ProfileError::Io)?;
        prune(&path)?;
        done.backup = Some(backup);
    }
    for file in &plan.scripts {
        let (_, backup) = backups_of(file)?;
        ssx_files::rename_new(file, &backup)?;
        prune(file)?;
        done.scripts.push(backup);
    }
    done.plan = plan;
    Ok(done)
}

pub fn reset(store: &Store, id: &ProfileId, owner: &Owner, groups: Groups) -> Result<Done, ProfileError> {
    store.with_profile(id, |save| reset_at(save, owner, groups)).map(Option::unwrap_or_default)
}

pub fn reset_every<T>(
    store: &Store,
    owner: &Owner,
    groups: Groups,
    then: impl FnOnce() -> T,
) -> Result<(Vec<(ProfileId, Done)>, T), ProfileError> {
    store.with_every_profile(|saves| {
        let mut done = Vec::new();
        for (id, save) in saves {
            let d = reset_at(save, owner, groups)
                .map_err(|e| ProfileError::Io(format!("profile {id}: {e} (profiles before it were reset)")))?;
            done.push((id.clone(), d));
        }
        Ok((done, then()))
    })
}

pub fn report(done: &Done) -> Vec<String> {
    let mut lines = Vec::new();
    for g in [Group::Progress, Group::Unlocks] {
        let c = done.plan.counts(g);
        if c != Counts::default() {
            lines.push(format!("{}: {c} cleared", g.title()));
        }
    }
    if done.plan.is_empty() {
        lines.push("nothing of it to clear".into());
    }
    if done.plan.switches_kept > 0 {
        let n = done.plan.switches_kept;
        lines.push(format!("{n} music switch{} kept", if n == 1 { "" } else { "es" }));
    }
    for b in done.backup.iter().chain(&done.scripts) {
        lines.push(format!("kept as {}", shown(b)));
    }
    lines
}

pub fn by_entry(plan: &Plan, g: Group) -> BTreeMap<&ContentId, Vec<&str>> {
    let mut m: BTreeMap<&ContentId, Vec<&str>> = BTreeMap::new();
    for c in plan.fields.iter().filter(|c| c.group == g) {
        m.entry(&c.id).or_default().push(&c.field);
    }
    m
}
