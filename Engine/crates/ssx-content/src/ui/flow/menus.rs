use std::collections::{BTreeMap, BTreeSet};

use crate::id::ContentId;
use crate::ui::layout::json::{self, Limits, Pos, Value};

#[derive(Debug, PartialEq, Eq)]
pub struct Menu {
    pub name: &'static str,
    pub entries: &'static [&'static str],
    pub back: Option<&'static str>,
    pub keep_one_of: &'static [&'static str],
}

// PORT(choice): the menus' and the entries' names are the port's (the builders know their items by text keys and
// actions: `TXT_PAUSE_MENU_QUIT`, `A_MenuCampaign` …), and so is what a package may not hide: a menu's way back (the
// pause and results menus' Quit) and the last of the entries always listed and open (the main menu's World Tour or
// RiderNet, the pause menu's Resume or Settings, a settings page), so no menu is left empty or without a way out; the
// console had no packages.
pub const MENUS: &[Menu] = &[
    Menu {
        name: "main",
        entries: &["world_tour", "explore", "global_events", "ridernet"],
        back: None,
        keep_one_of: &["world_tour", "ridernet"],
    },
    Menu {
        name: "pause",
        entries: &["resume", "restart", "settings", "objective", "quit"],
        back: Some("quit"),
        keep_one_of: &["resume", "settings"],
    },
    Menu {
        name: "results",
        entries: &["continue", "restart", "recommendation", "quit"],
        back: Some("quit"),
        keep_one_of: &["quit"],
    },
    Menu {
        name: "settings",
        entries: &["gameplay", "audio", "calibration", "hud"],
        back: None,
        keep_one_of: &["gameplay", "audio", "calibration"],
    },
];

pub const MAX_NAMES: usize = 16;

// PORT(choice): a hide file is at most 4 KiB of JSON, nested 4 deep, 64 values, strings of 64 characters, 16 names (the
// longest file names every entry of a menu once: 5); it is the port's format, the console had no packages.
pub const LIMITS: Limits = Limits { max_bytes: 4096, max_depth: 4, max_values: 64, max_string: 64 };

pub fn menu(name: &str) -> Option<&'static Menu> {
    MENUS.iter().find(|m| m.name == name)
}

#[derive(Debug, PartialEq)]
pub struct Hide {
    pub menu: &'static Menu,
    pub entries: BTreeSet<&'static str>,
    pub unknown: Vec<(Pos, String)>,
}

#[derive(Debug, PartialEq)]
pub struct Refused {
    pub pos: Option<Pos>,
    pub why: String,
}

impl Refused {
    fn at(pos: Pos, why: impl Into<String>) -> Refused {
        Refused { pos: Some(pos), why: why.into() }
    }

    pub fn line(&self) -> String {
        match self.pos {
            Some(p) => format!("{p}: {}", self.why),
            None => self.why.clone(),
        }
    }
}

pub fn check_set(menu: &Menu, hidden: &BTreeSet<&str>) -> Result<(), String> {
    if let Some(b) = menu.back.filter(|b| hidden.contains(b)) {
        return Err(format!("{b} is the menu {}'s way back: it is never hidden", menu.name));
    }
    if menu.keep_one_of.iter().all(|e| hidden.contains(e)) {
        return Err(format!(
            "every one of {} hidden: the menu {} would have no entry that is always listed and open",
            menu.keep_one_of.join(", "),
            menu.name
        ));
    }
    Ok(())
}

pub fn read(id: &ContentId, bytes: &[u8], package: &str) -> Result<Hide, Refused> {
    let whole = |why: String| Refused { pos: None, why };
    if id.namespace() != package {
        return Err(whole(format!("a hide file is its package's own: {package} cannot replace {}'s", id.namespace())));
    }
    let name = id.path().strip_prefix("menus/").unwrap_or_default();
    let names: Vec<&str> = MENUS.iter().map(|m| m.name).collect();
    let menu = menu(name)
        .ok_or_else(|| whole(format!("no menu {name:?} the port builds in code (the menus: {})", names.join(", "))))?;
    let text = std::str::from_utf8(bytes).map_err(|_| whole("not UTF-8 text".into()))?;
    let root = json::parse(text, &LIMITS).map_err(|e| Refused::at(e.pos, e.message))?;
    let Value::Object(members) = &root.value else { return Err(Refused::at(root.pos, "not an object")) };
    let mut hide = None;
    for (k, v) in members {
        if k.name != "hide" {
            return Err(Refused::at(k.pos, format!("an unknown member `{}` (it has hide)", k.name)));
        }
        hide = Some(v);
    }
    let list = hide.ok_or_else(|| Refused::at(root.pos, "no `hide` list"))?;
    let Value::Array(items) = &list.value else { return Err(Refused::at(list.pos, "`hide` must be an array")) };
    if items.len() > MAX_NAMES {
        return Err(Refused::at(list.pos, format!("{} names in `hide` (at most {MAX_NAMES})", items.len())));
    }
    let mut out = Hide { menu, entries: BTreeSet::new(), unknown: Vec::new() };
    for item in items {
        let Value::String(s) = &item.value else { return Err(Refused::at(item.pos, "an entry's name is a string")) };
        match menu.entries.iter().find(|e| **e == s) {
            Some(e) if !out.entries.insert(e) => return Err(Refused::at(item.pos, format!("{e} is given twice"))),
            Some(_) => {}
            None => out.unknown.push((
                item.pos,
                format!("{s:?} is no entry of the menu {} ({}): left out", menu.name, menu.entries.join(", ")),
            )),
        }
    }
    check_set(menu, &out.entries).map_err(|why| Refused::at(list.pos, why))?;
    Ok(out)
}

pub type Hidden = BTreeMap<&'static str, BTreeMap<&'static str, Vec<String>>>;

pub fn join(hidden: &mut Hidden, package: &str, hide: &Hide) -> Result<(), String> {
    let now = hidden.get(hide.menu.name);
    let mut all: BTreeSet<&str> = now.map(|m| m.keys().copied().collect()).unwrap_or_default();
    all.extend(hide.entries.iter().copied());
    if let Err(why) = check_set(hide.menu, &all) {
        let mut before: Vec<&str> = now.into_iter().flat_map(|m| m.values().flatten().map(String::as_str)).collect();
        before.sort_unstable();
        before.dedup();
        if before.is_empty() {
            return Err(why);
        }
        return Err(format!("with the entries {} hides: {why}", before.join(", ")));
    }
    let menu = hidden.entry(hide.menu.name).or_default();
    for e in &hide.entries {
        menu.entry(e).or_default().push(package.to_string());
    }
    Ok(())
}

pub fn notices(hidden: &Hidden) -> Vec<String> {
    hidden
        .iter()
        .filter(|(_, m)| !m.is_empty())
        .map(|(menu, m)| {
            let parts: Vec<String> = m
                .iter()
                .enumerate()
                .map(|(i, (e, p))| format!("{e} {}by {}", if i == 0 { "hidden " } else { "" }, p.join(", ")))
                .collect();
            format!("content: the menu {menu}: {}", parts.join("; "))
        })
        .collect()
}
