use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ssx_files::newer::Syntax;

use crate::id::ContentId;
use crate::item::ItemId;
use crate::manifest::MAX_REPLACES;
use crate::profile_state::{ModState, StateValue};
use crate::user::{FileKind, MAX_FILES, UserFolder};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMove {
    pub from: String,
    pub kind: FileKind,
    pub file: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    pub from: String,
    pub what: String,
    pub why: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilesPlan {
    pub moves: Vec<FileMove>,
    pub left: Vec<Left>,
}

fn checked<'a>(new: &str, olds: &'a [String]) -> Result<&'a [String], String> {
    let mut seen = BTreeSet::new();
    let ok = olds.len() <= MAX_REPLACES
        && olds.iter().all(|o| crate::id::valid_namespace(o) && o != new && seen.insert(o.as_str()));
    if !crate::id::valid_namespace(new) || !ok {
        return Err(format!("not a succession: {new} after at most {MAX_REPLACES} other packages, each once"));
    }
    Ok(olds)
}

pub fn plan_files(root: &Path, new: &str, olds: &[String]) -> Result<FilesPlan, String> {
    let olds = checked(new, olds)?;
    let mut plan = FilesPlan::default();
    let target = folder_if_any(root, new)?;
    for kind in FileKind::ALL {
        let mut taken: BTreeMap<String, String> = BTreeMap::new();
        if let Some(t) = &target {
            for f in t.list(kind)?.files {
                taken.insert(f.name, new.to_string());
            }
        }
        let mut count = taken.len();
        for old in olds {
            let Some(folder) = folder_if_any(root, old)? else { continue };
            for f in folder.list(kind)?.files {
                if let Some(owner) = taken.insert(f.name.clone(), old.clone()) {
                    let k = kind.name();
                    return Err(format!("{old}:user/{k}/{} and {owner}:user/{k}/{} would be one file", f.name, f.name));
                }
                if count >= MAX_FILES {
                    let why = format!("{new} holds {MAX_FILES} files of the kind {} at most", kind.name());
                    plan.left.push(Left { from: old.clone(), what: format!("user/{}/{}", kind.name(), f.name), why });
                    continue;
                }
                count += 1;
                plan.moves.push(FileMove { from: old.clone(), kind, file: f.file });
            }
        }
    }
    Ok(plan)
}

fn folder_if_any(root: &Path, package: &str) -> Result<Option<UserFolder>, String> {
    let exists = std::fs::symlink_metadata(root.join(package)).is_ok_and(|m| m.is_dir());
    if exists { UserFolder::open(root, package).map(Some) } else { Ok(None) }
}

pub fn move_file(root: &Path, new: &str, m: &FileMove) -> Result<(), String> {
    let (from, target) = (UserFolder::open(root, &m.from)?, UserFolder::open(root, new)?);
    from.move_to(m.kind, &m.file, &target).map_err(|e| format!("{} of {}: {e}", m.file, m.from))
}

pub fn move_files(root: &Path, new: &str, plan: &FilesPlan) -> Result<usize, String> {
    for (n, m) in plan.moves.iter().enumerate() {
        move_file(root, new, m).map_err(|e| format!("{e} ({n} moved)"))?;
    }
    Ok(plan.moves.len())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StateMoved {
    pub entries: usize,
    pub items: usize,
    pub values: usize,
}

fn renamed(text: &str, new: &str, olds: &[String]) -> Result<Option<String>, String> {
    let Some((ns, rest)) = text.split_once(':') else { return Ok(None) };
    if !olds.iter().any(|o| o == ns) {
        return Ok(None);
    }
    let is_id = ContentId::parse(text).is_ok() || ItemId::parse(text).is_ok();
    if !is_id {
        return Ok(None);
    }
    let to = format!("{new}:{rest}");
    if ContentId::parse(&to).is_err() && ItemId::parse(&to).is_err() {
        return Err(format!("{text} renamed would be {to}, not an id"));
    }
    Ok(Some(to))
}

pub fn rename_state(state: &mut ModState, new: &str, olds: &[String]) -> Result<StateMoved, String> {
    let olds = checked(new, olds)?;
    let mut next = state.clone();
    let mut moved = StateMoved::default();
    next.entries = renamed_keys(std::mem::take(&mut next.entries), new, olds, &mut moved.entries, |t| {
        ContentId::parse(t).map_err(|e| format!("{t}: {e}"))
    })?;
    next.items = renamed_keys(std::mem::take(&mut next.items), new, olds, &mut moved.items, |t| {
        ItemId::parse(t).map_err(|e| format!("{t}: {e}"))
    })?;
    for fields in next.entries.values_mut().chain(next.items.values_mut()) {
        for value in fields.values_mut() {
            if let StateValue::Text(t) = value
                && let Some(to) = renamed(t, new, olds)?
            {
                *t = to;
                moved.values += 1;
            }
        }
    }
    *state = next;
    Ok(moved)
}

fn renamed_keys<K: Ord + Clone + std::fmt::Display, V>(
    map: BTreeMap<K, V>,
    new: &str,
    olds: &[String],
    count: &mut usize,
    parse: impl Fn(&str) -> Result<K, String>,
) -> Result<BTreeMap<K, V>, String> {
    let mut out = BTreeMap::new();
    let mut moving = Vec::new();
    for (key, value) in map {
        match renamed(&key.to_string(), new, olds)? {
            Some(to) => moving.push((key, parse(&to)?, value)),
            None => _ = out.insert(key, value),
        }
    }
    for (from, to, value) in moving {
        if out.contains_key(&to) {
            return Err(format!("{from} renamed would be {to}, which the profile already holds"));
        }
        out.insert(to, value);
        *count += 1;
    }
    Ok(out)
}

pub fn state_has(state: &ModState, olds: &[String]) -> bool {
    let theirs = |t: &str| t.split_once(':').is_some_and(|(ns, _)| olds.iter().any(|o| o == ns));
    state.entries.keys().any(|id| olds.iter().any(|o| o == id.namespace()))
        || state.items.keys().any(|id| olds.iter().any(|o| o == id.package()))
        || (state.entries.values().chain(state.items.values()))
            .flat_map(|f| f.values())
            .any(|v| matches!(v, StateValue::Text(t) if theirs(t)))
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Move {
    pub new: String,
    pub olds: Vec<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PendingFile {
    format: u32,
    #[serde(default, rename = "move")]
    moves: Vec<Move>,
}

// PORT(choice): a yes is kept in a file of its own and carried out at the next start, before the profile is read and
// before any script runs (until then the running scripts hold their stores and the profile its entries); the file at
// most 64 KiB and 64 moves (one per package that succeeds others; a move names at most 8). The console has no mods.
pub const PENDING_FORMAT: u32 = 1;
pub const MAX_PENDING_BYTES: u64 = 64 << 10;
pub const MAX_PENDING: usize = 64;

pub const APP_PENDING_FILE: &str = "succession.toml";

pub fn app_pending(app_dir: &Path) -> std::path::PathBuf {
    app_dir.join(APP_PENDING_FILE)
}

pub fn profile_pending(save: &Path) -> std::path::PathBuf {
    let mut name = save.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".succession.toml");
    save.with_file_name(name)
}

pub fn read_pending(path: &Path) -> Result<Vec<Move>, String> {
    let shown = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{shown}: {e}")),
    };
    if !meta.is_file() || meta.len() > MAX_PENDING_BYTES {
        return Err(format!("{shown}: not a regular file of at most {MAX_PENDING_BYTES} bytes"));
    }
    let mut bytes = Vec::new();
    let f = std::fs::File::open(path).map_err(|e| format!("{shown}: {e}"))?;
    std::io::Read::read_to_end(&mut std::io::Read::take(f, MAX_PENDING_BYTES + 1), &mut bytes)
        .map_err(|e| format!("{shown}: {e}"))?;
    if bytes.len() as u64 > MAX_PENDING_BYTES {
        return Err(format!("{shown}: grew past {MAX_PENDING_BYTES} bytes while read"));
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| format!("{shown}: not UTF-8"))?;
    Syntax::Toml.check(&bytes, i64::from(PENDING_FORMAT)).map_err(|newer| format!("{shown}: {newer}"))?;
    let file: PendingFile = toml::from_str(text).map_err(|e| format!("{shown}: {}", e.message()))?;
    if file.format != PENDING_FORMAT || file.moves.len() > MAX_PENDING {
        return Err(format!("{shown}: format {PENDING_FORMAT} with at most {MAX_PENDING} moves"));
    }
    for m in &file.moves {
        checked(&m.new, &m.olds).map_err(|e| format!("{shown}: {e}"))?;
    }
    Ok(file.moves)
}

pub fn write_pending(path: &Path, moves: &[Move]) -> Result<(), String> {
    Syntax::Toml.check_file(path, i64::from(PENDING_FORMAT)).map_err(|newer| newer.to_string())?;
    if moves.is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    if moves.len() > MAX_PENDING {
        return Err(format!("at most {MAX_PENDING} pending moves"));
    }
    let body =
        toml::to_string(&PendingFile { format: PENDING_FORMAT, moves: moves.to_vec() }).map_err(|e| e.to_string())?;
    let text = format!(
        "# Project Avalanche: package successions the player said yes to, carried out at the next start\n{body}"
    );
    ssx_files::replace(path, text.as_bytes(), &ssx_files::Options::new()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;
