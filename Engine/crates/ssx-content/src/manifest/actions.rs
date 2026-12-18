use std::collections::BTreeMap;
use std::ops::Range;

use serde::Deserialize;
use toml::Spanned;

use crate::menu::limits;

// PORT(choice): a package declares at most 32 actions, ids of 1 to 64 bytes of `[a-z0-9_.-]` (`_` the game's), a
// 64-character title and a description of 256 characters in 4 lines (the menus' row caps): its Controls page is one
// page of 32 rows (a page holds 128); the console had no packages.
pub const MAX_ACTIONS: usize = 32;
pub const MAX_ID: usize = 64;
pub const MAX_TITLE: usize = limits::LABEL;
pub const MAX_DESCRIPTION: usize = limits::DESCRIPTION;
pub const MAX_DESCRIPTION_LINES: usize = limits::DESCRIPTION_LINES;

pub const SUGGESTABLE_KEYS: &[&str] = &[
    "f2",
    "f3",
    "f4",
    "f5",
    "f6",
    "f7",
    "f8",
    "f10",
    "f11",
    "f12",
    "0",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "num_0",
    "num_1",
    "num_3",
    "num_7",
    "num_9",
    "num_add",
    "num_sub",
    "num_mul",
    "num_div",
    "num_dec",
    "b",
    "m",
    "o",
    "p",
    "u",
    "comma",
    "period",
    "slash",
    "semicolon",
    "quote",
    "bracket_left",
    "bracket_right",
    "minus",
    "equal",
    "backquote",
    "backslash",
    "insert",
    "pause",
    "scroll_lock",
];

pub const MENU_KEYS: &[&str] = &[
    "enter",
    "space",
    "backspace",
    "x",
    "y",
    "up",
    "down",
    "left",
    "right",
    "q",
    "e",
    "z",
    "c",
    "page_up",
    "page_down",
    "v",
    "w",
    "a",
    "s",
    "d",
    "f",
];

pub fn menu_input(key: &str) -> Option<&'static str> {
    if key.starts_with("pad:") {
        Some("a pad button, which the game's screens read")
    } else if MENU_KEYS.contains(&key) {
        Some("a menu input (the game's screens read it)")
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub id: String,
    pub title: String,
    pub description: String,
    pub key: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawAction {
    title: String,
    #[serde(default)]
    description: String,
    key: Option<Spanned<String>>,
}

pub(super) type RawActions = BTreeMap<Spanned<String>, Spanned<RawAction>>;

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && !id.starts_with('_')
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b))
}

fn text(s: &str, max: usize, required: bool, lines: Option<usize>) -> bool {
    !(required && s.trim().is_empty())
        && s.chars().nth(max).is_none()
        && !s.chars().any(|c| c.is_control() && !(lines.is_some() && c == '\n'))
        && lines.is_none_or(|n| s.split('\n').nth(n).is_none())
}

pub(super) fn build(
    raw: &RawActions,
    at: Range<usize>,
    api: u32,
    err: &mut dyn FnMut(Range<usize>, String),
) -> Vec<Action> {
    if api < 2 {
        err(at, format!("[actions]: a declaration of API level 2 (this package states api = {api})"));
        return Vec::new();
    }
    if raw.len() > MAX_ACTIONS {
        err(at, format!("[actions]: {} actions (at most {MAX_ACTIONS})", raw.len()));
        return Vec::new();
    }
    let mut entries: Vec<(&Spanned<String>, &Spanned<RawAction>)> = raw.iter().collect();
    entries.sort_by_key(|(k, _)| k.span().start);
    let mut out: Vec<Action> = Vec::new();
    for (key, a) in entries {
        let id = key.get_ref();
        let q = ssx_core::text::quoted(id);
        let r = a.get_ref();
        if !valid_id(id) {
            err(key.span(), format!("[actions] {q}: an id is 1 to {MAX_ID} of a-z 0-9 _ . - (not starting with _)"));
            continue;
        }
        if !text(&r.title, MAX_TITLE, true, None) {
            err(key.span(), format!("[actions] {q}: title: 1 to {MAX_TITLE} characters on one line"));
            continue;
        }
        if !text(&r.description, MAX_DESCRIPTION, false, Some(MAX_DESCRIPTION_LINES)) {
            let m = format!("description: at most {MAX_DESCRIPTION} characters in {MAX_DESCRIPTION_LINES} lines");
            err(key.span(), format!("[actions] {q}: {m}, no control characters"));
            continue;
        }
        let suggested = match (&r.key, r.key.as_ref().and_then(|k| menu_input(k.get_ref()))) {
            (None, _) => None,
            (Some(k), Some(what)) => {
                let name = ssx_core::text::quoted(k.get_ref());
                let m = "a package suggests no menu input: only the player binds one, on the Controls page";
                err(k.span(), format!("[actions] {q}: key {name} is {what}; {m}"));
                continue;
            }
            (Some(k), None) if !SUGGESTABLE_KEYS.contains(&k.get_ref().as_str()) => {
                let free = SUGGESTABLE_KEYS.join(", ");
                let k = ssx_core::text::quoted(k.get_ref());
                err(key.span(), format!("[actions] {q}: key {k} is not a key the game leaves free ({free})"));
                continue;
            }
            (Some(k), None) => match out.iter().find(|o| o.key.as_deref() == Some(k.get_ref().as_str())) {
                Some(other) => {
                    let (name, other) = (ssx_core::text::quoted(k.get_ref()), ssx_core::text::quoted(&other.id));
                    err(k.span(), format!("[actions] {q}: key {name} is suggested by {other} already"));
                    continue;
                }
                None => Some(k.get_ref().clone()),
            },
        };
        out.push(Action { id: id.clone(), title: r.title.clone(), description: r.description.clone(), key: suggested });
    }
    out
}

#[cfg(test)]
mod tests;
