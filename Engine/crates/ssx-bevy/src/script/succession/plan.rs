use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ssx_content::profile_state::{ModState, state_path};
use ssx_content::succession::{self, FilesPlan, Move, StateMoved};
use ssx_script::host::limits::StorageCaps;
use ssx_script::host::{StoreFile, store_succession as stores};
use ssx_ui::game::fe::ava::mods::succession::{Moves, Named, Offer};

#[derive(Clone, Debug)]
pub struct Places {
    pub app_dir: PathBuf,
    pub save: PathBuf,
}

impl Places {
    pub fn new(app_dir: PathBuf, save: PathBuf) -> Self {
        Places { app_dir, save }
    }

    fn files(&self) -> PathBuf {
        self.app_dir.join(ssx_content::user::FOLDER)
    }

    fn script_data(&self, side: &str) -> PathBuf {
        self.app_dir.join(crate::shell::session_content::SCRIPT_DATA).join(side)
    }

    fn profile(&self) -> PathBuf {
        crate::script::PlayedSave(self.save.clone()).scripts_folder()
    }
}

#[derive(Debug, Default)]
pub(super) struct Plan {
    pub files: FilesPlan,
    pub local: stores::StoreMerge,
    pub server: stores::StoreMerge,
    pub profile: stores::StoreMerge,
    pub state: StateMoved,
}

impl Plan {
    pub fn moves(&self) -> Moves {
        Moves {
            stored: self.local.moves.len() + self.server.moves.len(),
            profile_stored: self.profile.moves.len(),
            entries: self.state.entries + self.state.items,
            files: self.files.moves.len(),
        }
    }

    pub fn left(&self) -> Vec<String> {
        let files = self.files.left.iter().map(|l| format!("{}: {}", l.from, l.what));
        let stored = [&self.local, &self.server, &self.profile]
            .into_iter()
            .flat_map(|m| m.left.iter().map(|(old, key, _)| format!("{old}: {key}")));
        files.chain(stored).collect()
    }
}

fn store_parts(places: &Places) -> [(PathBuf, StoreFile, StorageCaps); 3] {
    [
        (places.script_data("local"), StoreFile::Storage, StorageCaps::CLIENT),
        (places.script_data("local-server"), StoreFile::Storage, StorageCaps::SERVER),
        (places.profile(), StoreFile::Profile, StorageCaps::CLIENT),
    ]
}

pub(super) fn plan(places: &Places, new: &str, olds: &[String]) -> Result<Plan, String> {
    let files = succession::plan_files(&places.files(), new, olds)?;
    let [local, server, profile] = store_parts(places);
    let local = stores::plan(&local.0, local.1, new, olds, &local.2)?;
    let server = stores::plan(&server.0, server.1, new, olds, &server.2)?;
    let profile = stores::plan(&profile.0, profile.1, new, olds, &profile.2)?;
    let state = match ModState::read_file(&state_path(&places.save))? {
        Some(mut s) => succession::rename_state(&mut s, new, olds)?,
        None => StateMoved::default(),
    };
    Ok(Plan { files, local, server, profile, state })
}

#[derive(Clone, Debug)]
struct Installed {
    folder: String,
    enabled: bool,
    title: String,
    replaces: Vec<String>,
}

fn installed(app_dir: &Path) -> BTreeMap<String, Installed> {
    let (_, rows) = ssx_assets::content::mods::scan(app_dir);
    let mut out = BTreeMap::new();
    for row in rows.into_iter().filter(|r| r.present) {
        if let Ok(m) = row.package {
            let r = m.resource;
            let i = Installed { folder: row.folder, enabled: row.enabled, title: r.title, replaces: r.replaces };
            out.entry(r.name).or_insert(i);
        }
    }
    out
}

fn pending(places: &Places, new: &str) -> bool {
    let has = |p: PathBuf| succession::read_pending(&p).is_ok_and(|ms| ms.iter().any(|m| m.new == new));
    has(succession::app_pending(&places.app_dir)) || has(succession::profile_pending(&places.save))
}

pub(super) fn offers(places: &Places, mounted: &[String]) -> Vec<Offer> {
    let all = installed(&places.app_dir);
    let mut out = Vec::new();
    for new in mounted {
        let Some(n) = all.get(new) else { continue };
        let olds: Vec<String> = n.replaces.iter().filter(|o| *o != new && all.contains_key(*o)).cloned().collect();
        if olds.is_empty() || pending(places, new) {
            continue;
        }
        let named = |name: &String| Named { name: name.clone(), title: all[name].title.clone() };
        let switched_on = olds.iter().any(|o| all[o].enabled);
        let (moves, left, refused) = match plan(places, new, &olds) {
            Ok(p) if p.moves().is_empty() && !switched_on => continue,
            Ok(p) => (p.moves(), p.left(), None),
            Err(why) => (Moves::default(), Vec::new(), Some(why)),
        };
        out.push(Offer { new: named(new), olds: olds.iter().map(named).collect(), moves, left, refused });
    }
    out
}

pub(super) fn accept(places: &Places, mounted: &[String], new: &str, olds: &[String]) -> Result<(), String> {
    use ssx_assets::content::mods::EnabledList;
    let all = installed(&places.app_dir);
    let named = all.get(new).filter(|_| mounted.iter().any(|m| m == new)).ok_or("it is no longer mounted")?;
    if let Some(o) = olds.iter().find(|o| !all.contains_key(*o) || !named.replaces.contains(*o)) {
        return Err(format!("{o} is no longer installed or replaced"));
    }
    plan(places, new, olds)?;
    let paths = [succession::app_pending(&places.app_dir), succession::profile_pending(&places.save)];
    let mut before = Vec::new();
    for p in &paths {
        before.push(succession::read_pending(p)?);
    }
    let cannot = |e: String| format!("the old packages cannot be switched off: {e}");
    let list_before = EnabledList::read(&places.app_dir).map_err(cannot)?.unwrap_or_default();
    let mut list = list_before.clone();
    let folders: Vec<&str> = olds.iter().map(|o| all[o].folder.as_str()).collect();
    for e in list.entries.iter_mut().filter(|e| folders.iter().any(|f| f.eq_ignore_ascii_case(&e.folder))) {
        e.enabled = false;
    }
    let switched = list != list_before;
    if switched {
        list.write(&places.app_dir).map_err(cannot)?;
    }
    for (k, (p, b)) in paths.iter().zip(&before).enumerate() {
        let mut moves: Vec<Move> = b.iter().filter(|m| m.new != new).cloned().collect();
        moves.push(Move { new: new.to_string(), olds: olds.to_vec() });
        if let Err(e) = succession::write_pending(p, &moves) {
            for (p, b) in paths.iter().zip(&before).take(k) {
                let _ = succession::write_pending(p, b);
            }
            if switched {
                let _ = list_before.write(&places.app_dir);
            }
            return Err(format!("the move cannot be kept for the next start: {e}"));
        }
    }
    Ok(())
}

pub fn carry_out(places: &Places) -> Vec<String> {
    let mut lines = Vec::new();
    carry_out_steps(places, &mut lines, &mut || true);
    lines
}

pub(super) fn carry_out_steps(places: &Places, lines: &mut Vec<String>, go_on: &mut dyn FnMut() -> bool) -> bool {
    let app = succession::app_pending(&places.app_dir);
    let profile = succession::profile_pending(&places.save);
    let mut read = |p: &Path| match succession::read_pending(p) {
        Ok(m) => m,
        Err(e) => {
            lines.push(format!("mods: package successions: {e} (removed)"));
            Vec::new()
        }
    };
    let (app_moves, profile_moves) = (read(&app), read(&profile));
    if app_moves.is_empty() && profile_moves.is_empty() && !app.exists() && !profile.exists() {
        return true;
    }
    let all = installed(&places.app_dir);
    for (moves, whose) in [(&app_moves, "the app's"), (&profile_moves, "this profile's")] {
        for m in moves {
            let olds: Vec<String> = m.olds.iter().filter(|o| all.contains_key(*o)).cloned().collect();
            let line = match all.contains_key(&m.new) {
                false => format!("{} is no longer installed: dropped", m.new),
                true if olds.is_empty() => "none of the old packages is installed: dropped".to_string(),
                true => match steps(places, &m.new, &olds, whose == "the app's") {
                    Ok((steps, done)) => {
                        let mut failed = None;
                        for step in &steps {
                            if !go_on() {
                                return false;
                            }
                            if let Err(e) = step.run(places, &m.new) {
                                failed = Some(e);
                                break;
                            }
                        }
                        failed.map_or(done, |e| format!("not carried out: {e}"))
                    }
                    Err(e) => format!("not carried out: {e}"),
                },
            };
            lines.push(format!("mods: {} takes over {} ({whose} part): {line}", m.new, m.olds.join(", ")));
        }
    }
    for p in [&app, &profile] {
        if !go_on() {
            return false;
        }
        if let Err(e) = succession::write_pending(p, &[]) {
            lines.push(format!("mods: package successions: the pending moves cannot be removed: {e}"));
        }
    }
    true
}

#[derive(Debug)]
enum Step {
    File(succession::FileMove),
    Store(stores::StoreWrite),
    State(PathBuf, Box<ModState>),
}

impl Step {
    fn run(&self, places: &Places, new: &str) -> Result<(), String> {
        match self {
            Step::File(m) => succession::move_file(&places.files(), new, m),
            Step::Store(w) => w.write(),
            Step::State(path, state) => state.write_file(path),
        }
    }
}

fn steps(places: &Places, new: &str, olds: &[String], app: bool) -> Result<(Vec<Step>, String), String> {
    let p = plan(places, new, olds)?;
    let [local, server, profile] = store_parts(places);
    if app {
        let (files, left) = (p.files.moves.len(), p.left().len());
        let (a, local) = stores::writes(&local.0, local.1, new, olds, &local.2)?;
        let (b, server) = stores::writes(&server.0, server.1, new, olds, &server.2)?;
        let mut steps: Vec<Step> = p.files.moves.into_iter().map(Step::File).collect();
        steps.extend(local.into_iter().chain(server).map(Step::Store));
        return Ok((steps, format!("{files} files, {} stored values moved; {left} stay", a + b)));
    }
    let (c, writes) = stores::writes(&profile.0, profile.1, new, olds, &profile.2)?;
    let mut steps: Vec<Step> = writes.into_iter().map(Step::Store).collect();
    let path = state_path(&places.save);
    let mut moved = StateMoved::default();
    if let Some(mut s) = ModState::read_file(&path)? {
        moved = succession::rename_state(&mut s, new, olds)?;
        if moved != StateMoved::default() {
            steps.push(Step::State(path, Box::new(s)));
        }
    }
    let (e, i, v) = (moved.entries, moved.items, moved.values);
    Ok((steps, format!("{c} profile values, {e} entries, {i} items and {v} values naming them moved")))
}
