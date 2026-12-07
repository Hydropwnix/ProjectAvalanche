use std::collections::BTreeSet;

use super::model::{self, Kind};
use super::{
    DP, DP_COLOUR, DP_DETAILS, DP_ROWS, DP_ROWS_INDEX, DP_TILES, DP_TILES_INDEX, DP_WINDOW, Mods, Place, limits,
    page_entries,
};
use crate::avm1::Ctx;
use crate::avm1::value::Value;
use crate::game::fe::FrontEnd;
use crate::game::fe::ava::{bounded, shown};
use crate::game::loc::Localization;

pub const TAB_GAP: &str = "    ";

fn set(cx: &mut Ctx, o: &Value, k: &str, v: Value) {
    let _ = cx.set_member(o, k, v);
}

fn arrows(glyphs: Option<&BTreeSet<char>>) -> (char, char) {
    match glyphs {
        Some(g) if g.contains(&'\u{2039}') && g.contains(&'\u{203A}') => ('\u{2039}', '\u{203A}'),
        _ => ('<', '>'),
    }
}

fn value_text(row: &model::Row, focused: bool, loc: &mut Localization, glyphs: Option<&BTreeSet<char>>) -> String {
    let (l, r) = arrows(glyphs);
    let v = match &row.kind {
        Kind::Header | Kind::Action { .. } => String::new(),
        Kind::Label { value } | Kind::Text { value, .. } => bounded(value, limits::VALUE, glyphs),
        Kind::Toggle { on } => loc.text(if *on { "TXT_ON" } else { "TXT_OFF" }),
        Kind::Choice { values, index } => values.get(*index).map_or_else(String::new, |v| shown(v, glyphs)),
        Kind::Slider { step, value, text, .. } => match text {
            Some(t) => shown(t, glyphs),
            None => model::number_text(*value, super::input::step_decimals(*step)),
        },
        Kind::Number { value, decimals, .. } => model::number_text(*value, *decimals),
        Kind::Page { .. } => r.to_string(),
        Kind::List { tabs, .. } => {
            let n: usize = tabs.iter().map(|t| t.items.len()).sum();
            format!("{}  {r}", loc.format("TXT_AVA_MODS_ITEMS", &[&n.to_string()]))
        }
        Kind::Colour { value, .. } => hex(*value),
        Kind::Canvas { .. } | Kind::Binding => String::new(),
    };
    if focused && row.steps() && row.enabled { format!("{l}  {v}  {r}") } else { v }
}

pub fn hex(rgb: u32) -> String {
    format!("#{:06X}", rgb & 0xFF_FFFF)
}

pub type TabPart = (usize, std::ops::Range<u32>);

pub fn tab_line(m: &Mods, glyphs: Option<&BTreeSet<char>>) -> (String, Vec<TabPart>) {
    let Some((_, tabs, _)) = m.list() else { return (String::new(), Vec::new()) };
    if tabs.len() < 2 {
        return (String::new(), Vec::new());
    }
    let names = tabs.iter().enumerate().map(|(k, t)| (k, bounded(&t.title, limits::TITLE, glyphs), k == m.tab));
    let gap = TAB_GAP.chars().count() as u32;
    let (mut html, mut parts, mut at) = (String::new(), Vec::new(), 0u32);
    for (k, (part, name, open)) in names.enumerate() {
        let colour = if open { "#FFFFFF" } else { "#5F8C99" };
        if k > 0 {
            html.push_str(TAB_GAP);
        }
        html.push_str(&format!("<font color=\"{colour}\">{}</font>", crate::author::escape(&name)));
        let n = name.chars().count().min(u32::MAX as usize) as u32;
        parts.push((part, at..at.saturating_add(n)));
        at = at.saturating_add(n).saturating_add(gap);
    }
    (html, parts)
}

pub fn build(fe: &FrontEnd, cx: &mut Ctx, loc: &mut Localization, dp: &str) -> Option<Value> {
    let m = &fe.ava.mods;
    let glyphs = fe.ava.glyphs.as_ref();
    let w = m.window();
    match dp {
        DP => Some(head(fe, cx, loc)),
        DP_ROWS_INDEX => Some(Value::Number(w.focus as f64)),
        DP_WINDOW => Some(crate::game::fe::ava::window_object(cx, m.len(), w.first)),
        DP_ROWS => {
            let mut out = Vec::new();
            let entries = match m.place() {
                Place::Page { package, page } => m.menu(package).and_then(|x| x.page(page)).map(page_entries),
                _ => None,
            };
            let selected_row = entries.as_ref().and_then(|e| e.get(w.selected())).map(|e| e.row);
            for at in w.first..(w.first + w.rows).min(m.len()) {
                let o = Value::Object(cx.new_object());
                let mut bound = (String::new(), "");
                let shown = match m.place() {
                    Place::Packages => match m.menus.get(at) {
                        Some(menu) => {
                            let key = key_text(m, &menu.package, loc, glyphs);
                            (String::new(), bounded(&menu.title, limits::TITLE, glyphs), key, true, true, false)
                        }
                        None => continue,
                    },
                    Place::Page { package, page } => {
                        let p = m.menu(package).and_then(|x| x.page(page));
                        let e = entries.as_ref().and_then(|e| e.get(at)).copied();
                        let (Some(p), Some(e)) = (p, e) else { continue };
                        let r = &p.rows[e.row];
                        let label = bounded(&r.label, limits::LABEL, glyphs);
                        let value = value_text(r, Some(e.row) == selected_row, loc, glyphs);
                        let pic = r.picture.is_some();
                        match r.kind {
                            _ if e.part > 0 => (String::new(), String::new(), String::new(), r.enabled, false, false),
                            Kind::Header => (label, String::new(), String::new(), r.enabled, false, false),
                            Kind::Canvas { .. } => {
                                (String::new(), String::new(), String::new(), r.enabled, true, false)
                            }
                            Kind::Binding => {
                                let (value, key, icon) = binding_cells(m, package, r, loc, glyphs);
                                bound = (key, icon);
                                (String::new(), label, value, r.enabled, true, false)
                            }
                            _ => (String::new(), label, value, r.enabled, r.focusable(), pic),
                        }
                    }
                    Place::List { .. } if m.tiles() => continue,
                    Place::List { .. } => {
                        let item = m
                            .list()
                            .and_then(|(_, tabs, _)| tabs.get(m.tab))
                            .and_then(|t| m.shown.get(at).and_then(|&k| t.items.get(k)));
                        let Some(i) = item else { continue };
                        let (l, v) =
                            (bounded(&i.label, limits::LABEL, glyphs), bounded(&i.value, limits::VALUE, glyphs));
                        (String::new(), l, v, true, true, i.picture.is_some())
                    }
                    Place::Colour { .. } => continue,
                };
                let (header, label, value, enabled, focusable, pic) = shown;
                set(cx, &o, "strHeader", Value::str(&header));
                set(cx, &o, "strLabel", Value::str(if pic { "" } else { &label }));
                set(cx, &o, "strLabelPic", Value::str(if pic { &label } else { "" }));
                set(cx, &o, "strValue", Value::str(&value));
                set(cx, &o, "strKey", Value::str(&bound.0));
                set(cx, &o, "strPadIcon", Value::str(bound.1));
                set(cx, &o, "bEnabled", Value::Bool(enabled));
                set(cx, &o, "bFocusable", Value::Bool(focusable));
                set(cx, &o, "eventAdvance", Value::str("A_AvaModsSelect"));
                set(cx, &o, "eventAdvanceParam", Value::Number(at as f64));
                out.push(o);
            }
            Some(Value::Object(cx.new_array(out)))
        }
        DP_TILES => Some(tiles(fe, cx)),
        DP_TILES_INDEX => Some(Value::Number(if m.tiles() { w.focus as f64 } else { 0.0 })),
        DP_COLOUR => Some(colour(fe, cx, loc)),
        DP_DETAILS => Some(details(fe, cx, loc)),
        _ => None,
    }
}

fn key_text(m: &Mods, package: &str, loc: &mut Localization, glyphs: Option<&BTreeSet<char>>) -> String {
    if m.hotkeys.capture.as_deref() == Some(package) {
        return loc.text("TXT_AVA_MODS_KEY_PRESS");
    }
    m.hotkeys.keys.get(package).map_or_else(String::new, |k| bounded(&k.name, limits::VALUE, glyphs))
}

fn binding_cells(
    m: &Mods,
    package: &str,
    row: &model::Row,
    loc: &mut Localization,
    glyphs: Option<&BTreeSet<char>>,
) -> (String, String, &'static str) {
    if super::controls::reading(m, package, &row.id) {
        return (loc.text("TXT_AVA_MODS_CONTROLS_PRESS"), String::new(), "");
    }
    let b = super::controls::binding(m, package, row);
    let (key, pad) = (b.and_then(|b| b.key.as_ref()), b.and_then(|b| b.pad.as_ref()));
    if key.is_none() && pad.is_none() {
        return (loc.text("TXT_AVA_MODS_CONTROLS_NONE"), String::new(), "");
    }
    let mark = key.into_iter().chain(pad).any(|n| n.clash);
    let icon = b.and_then(|b| b.pad_icon).filter(|_| pad.is_some());
    let names: Vec<String> = key
        .into_iter()
        .chain(pad.filter(|_| icon.is_none()))
        .map(|n| bounded(&n.name, limits::VALUE, glyphs))
        .collect();
    let mut text = names.join(" / ");
    if mark {
        text = if text.is_empty() { "*".into() } else { format!("{text} *") };
    }
    (String::new(), text, icon.unwrap_or(""))
}

fn binding_details(m: &Mods, package: &str, row: &model::Row, loc: &mut Localization) -> Vec<String> {
    let mut lines: Vec<String> =
        row.description.split('\n').take(limits::DESCRIPTION_LINES).map(str::to_string).collect();
    lines.retain(|l| !l.is_empty());
    if super::controls::reading(m, package, &row.id) {
        lines.push(loc.text("TXT_AVA_MODS_CONTROLS_PRESS_HELP"));
        return lines;
    }
    let b = super::controls::binding(m, package, row).cloned().unwrap_or_default();
    match &b.key {
        Some(k) => lines.push(loc.format("TXT_AVA_MODS_CONTROLS_KEY", &[&k.name])),
        None => lines.push(loc.text("TXT_AVA_MODS_CONTROLS_KEY_NONE")),
    }
    lines.extend(b.suggestion.iter().cloned());
    lines.extend(b.key.iter().flat_map(|k| k.also.iter().cloned()));
    match &b.pad {
        Some(p) => lines.push(loc.format("TXT_AVA_MODS_CONTROLS_PAD", &[&p.name])),
        None => lines.push(loc.text("TXT_AVA_MODS_CONTROLS_PAD_NONE")),
    }
    lines.extend(b.pad.iter().flat_map(|p| p.also.iter().cloned()));
    lines
}

fn tiles(fe: &FrontEnd, cx: &mut Ctx) -> Value {
    let m = &fe.ava.mods;
    let glyphs = fe.ava.glyphs.as_ref();
    let mut out = Vec::new();
    let tab = m.list().filter(|_| m.tiles()).and_then(|(_, tabs, _)| tabs.get(m.tab));
    if let Some(tab) = tab {
        let w = m.window();
        for at in w.first..(w.first + w.rows).min(m.len()) {
            let Some(i) = m.shown.get(at).and_then(|&k| tab.items.get(k)) else { continue };
            let o = Value::Object(cx.new_object());
            set(cx, &o, "strLabel", Value::str(&bounded(&i.label, limits::LABEL, glyphs)));
            set(cx, &o, "bEnabled", Value::Bool(true));
            set(cx, &o, "eventAdvance", Value::str("A_AvaModsSelect"));
            set(cx, &o, "eventAdvanceParam", Value::Number(at as f64));
            out.push(o);
        }
    }
    Value::Object(cx.new_array(out))
}

fn colour(fe: &FrontEnd, cx: &mut Ctx, loc: &mut Localization) -> Value {
    let m = &fe.ava.mods;
    let o = Value::Object(cx.new_object());
    let editing = matches!(m.place(), Place::Colour { .. });
    let parts = &m.colour.parts;
    use super::colour::Part;
    set(cx, &o, "hex", Value::str(&if editing { hex(m.colour.rgb()) } else { String::new() }));
    set(cx, &o, "bWheel", Value::Bool(editing && parts.contains(&Part::Wheel)));
    set(cx, &o, "bSwatches", Value::Bool(editing && parts.contains(&Part::Swatches)));
    set(cx, &o, "bRecent", Value::Bool(editing && parts.contains(&Part::Recent)));
    set(cx, &o, "swatches", Value::str(&loc.text("TXT_AVA_MODS_SWATCHES")));
    set(cx, &o, "recent", Value::str(&loc.text("TXT_AVA_MODS_RECENT")));
    o
}

fn head(fe: &FrontEnd, cx: &mut Ctx, loc: &mut Localization) -> Value {
    let m = &fe.ava.mods;
    let glyphs = fe.ava.glyphs.as_ref();
    let o = Value::Object(cx.new_object());
    let len = m.len();
    let (title, subtitle, status, empty) = match m.place() {
        Place::Packages => {
            let count = loc.format("TXT_AVA_MODS_COUNT", &[&m.menus.len().to_string()]);
            (loc.text("TXT_AVA_MODS_TITLE"), loc.text("TXT_AVA_MODS_SUBTITLE"), count, "TXT_AVA_MODS_NONE")
        }
        Place::Page { package, page } => {
            let menu = m.menu(package);
            let p = menu.and_then(|x| x.page(page));
            let title = p.map_or_else(String::new, |p| bounded(&p.title, limits::TITLE, glyphs));
            let sub = match p.filter(|p| !p.subtitle.is_empty()) {
                Some(p) => bounded(&p.subtitle, limits::SUBTITLE, glyphs),
                None => menu.map_or_else(String::new, |x| bounded(&x.title, limits::TITLE, glyphs)),
            };
            (title, sub, String::new(), "TXT_AVA_MODS_EMPTY_PAGE")
        }
        Place::List { package, page, .. } => {
            let (row, tabs) = m
                .list()
                .map_or((None, 0), |(r, t, _)| (Some(r), t.iter().map(|t| t.items.len()).nth(m.tab).unwrap_or(0)));
            let title = row.map_or_else(String::new, |r| bounded(&r.label, limits::LABEL, glyphs));
            let sub = m
                .menu(package)
                .and_then(|x| x.page(page))
                .map_or_else(String::new, |p| bounded(&p.title, limits::TITLE, glyphs));
            let status = if m.search.is_empty() {
                loc.format("TXT_AVA_MODS_ITEMS", &[&tabs.to_string()])
            } else {
                let s = bounded(&m.search, super::MAX_SEARCH, glyphs);
                loc.format("TXT_AVA_MODS_SEARCHING", &[&s, &len.to_string(), &tabs.to_string()])
            };
            let empty = if m.search.is_empty() { "TXT_AVA_MODS_EMPTY_LIST" } else { "TXT_AVA_MODS_NO_MATCH" };
            (title, sub, status, empty)
        }
        Place::Colour { package, page, row } => {
            let r = m.menu(package).and_then(|x| x.row(page, row));
            let title = r.map_or_else(String::new, |r| bounded(&r.label, limits::LABEL, glyphs));
            let sub = m
                .menu(package)
                .and_then(|x| x.page(page))
                .map_or_else(String::new, |p| bounded(&p.title, limits::TITLE, glyphs));
            (title, sub, loc.text("TXT_AVA_MODS_COLOUR_HELP"), "")
        }
    };
    set(cx, &o, "title", Value::str(&title));
    set(cx, &o, "subtitle", Value::str(&subtitle));
    set(cx, &o, "status", Value::str(&status));
    let editing = matches!(m.place(), Place::Colour { .. });
    let quiet = len > 0 || editing;
    set(cx, &o, "empty", Value::str(&if quiet { String::new() } else { loc.text(empty) }));
    set(cx, &o, "bRows", Value::Bool(!m.tiles() && !editing));
    // PORT(choice): the scroll bar shows only when the rows do not all fit (the disc's bar, set up for fewer items
    // than its window, draws a stray thumb).
    set(cx, &o, "bScroll", Value::Bool(!m.tiles() && !editing && m.len() > m.window().rows));
    set(cx, &o, "bTiles", Value::Bool(m.tiles()));
    set(cx, &o, "bColour", Value::Bool(editing));
    let keys = (matches!(m.place(), Place::Packages) && !m.menus.is_empty())
        || super::input::selected_row(m).is_some_and(|r| matches!(r.kind, Kind::Binding));
    set(cx, &o, "bKeys", Value::Bool(keys));
    let (tabs, _) = tab_line(m, glyphs);
    let list = m.list();
    set(cx, &o, "bTabs", Value::Bool(!tabs.is_empty()));
    set(cx, &o, "tabs", Value::str(&tabs));
    set(cx, &o, "bSearch", Value::Bool(list.is_some_and(|(_, _, s)| s)));
    set(cx, &o, "bList", Value::Bool(list.is_some()));
    let steps = matches!(m.place(), Place::Page { .. })
        && super::input::selected_row(m).is_some_and(|r| r.steps() && r.enabled);
    set(cx, &o, "bSteps", Value::Bool(steps));
    set(cx, &o, "bPages", Value::Bool(len > m.window().rows));
    o
}

fn details(fe: &FrontEnd, cx: &mut Ctx, loc: &mut Localization) -> Value {
    let m = &fe.ava.mods;
    let glyphs = fe.ava.glyphs.as_ref();
    let o = Value::Object(cx.new_object());
    let at = m.window().selected();
    let shown_pair = match m.place() {
        Place::Packages => None,
        Place::Page { .. } => super::input::selected_row(m).map(|r| (r.label.as_str(), r.description.as_str())),
        Place::Colour { .. } => None,
        Place::List { .. } => m
            .list()
            .and_then(|(_, tabs, _)| tabs.get(m.tab))
            .and_then(|t| m.shown.get(at).and_then(|&k| t.items.get(k)))
            .map(|i| (i.label.as_str(), i.value.as_str())),
    };
    let package = matches!(m.place(), Place::Packages).then(|| m.menus.get(at)).flatten();
    if let Some(menu) = package {
        let mut text = menu.description.clone();
        let key = match (m.hotkeys.capture.as_deref() == Some(menu.package.as_str()), m.hotkeys.keys.get(&menu.package))
        {
            (true, _) => loc.text("TXT_AVA_MODS_KEY_PRESS_HELP"),
            (false, Some(k)) => match &k.clash {
                Some(c) => loc.format("TXT_AVA_MODS_KEY_CLASH", &[&k.name, c]),
                None => loc.format("TXT_AVA_MODS_KEY", &[&k.name]),
            },
            (false, None) => loc.text("TXT_AVA_MODS_KEY_NONE"),
        };
        text = if text.is_empty() { key } else { format!("{text}\n{key}") };
        set(cx, &o, "bShown", Value::Bool(true));
        set(cx, &o, "title", Value::str(&bounded(&menu.title, limits::TITLE, glyphs)));
        let lines: Vec<String> =
            text.split('\n').take(limits::DESCRIPTION_LINES + 1).map(|l| shown(l, glyphs)).collect();
        set(cx, &o, "text", Value::str(&lines.join("\n")));
        return o;
    }
    if let (Place::Page { package, .. }, Some(r)) = (m.place(), super::input::selected_row(m))
        && matches!(r.kind, Kind::Binding)
    {
        set(cx, &o, "bShown", Value::Bool(true));
        set(cx, &o, "title", Value::str(&bounded(&r.label, limits::LABEL, glyphs)));
        let lines: Vec<String> = binding_details(m, package, r, loc).iter().map(|l| shown(l, glyphs)).collect();
        set(cx, &o, "text", Value::str(&lines.join("\n")));
        return o;
    }
    set(cx, &o, "bShown", Value::Bool(shown_pair.is_some()));
    if let Some((title, text)) = shown_pair {
        set(cx, &o, "title", Value::str(&bounded(title, limits::TITLE, glyphs)));
        let lines: Vec<String> = text.split('\n').take(limits::DESCRIPTION_LINES).map(|l| shown(l, glyphs)).collect();
        set(cx, &o, "text", Value::str(&lines.join("\n")));
    }
    o
}
