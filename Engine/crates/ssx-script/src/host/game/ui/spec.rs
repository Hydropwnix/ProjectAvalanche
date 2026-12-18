use std::collections::BTreeMap;

use mlua::{Function, Table, Value};
use ssx_content::Kind as ContentKind;
use ssx_content::menu::{Item, Kind, Menu, Page, Picture, Row, SETTINGS_PAGE, Tab, limits};

use super::{Calls, RowKey};
use crate::host::events::Callback;
use crate::host::game::Catalog;

type R<T> = Result<T, String>;

pub(crate) type MakeCallback<'a> = &'a dyn Fn(&Function) -> mlua::Result<Callback>;

const FIELDS: usize = 32;

pub(crate) const KINDS: &[&str] =
    &["header", "label", "action", "toggle", "choice", "slider", "number", "text", "page", "list", "color", "canvas"];

const MENU: &[&str] = &["title", "description", "pages"];
const PAGE: &[&str] = &["id", "title", "subtitle", "rows"];
const ROW: &[&str] = &[
    "id",
    "label",
    "description",
    "enabled",
    "picture",
    "input",
    "kind",
    "value",
    "confirm",
    "values",
    "min",
    "max",
    "step",
    "decimals",
    "maxLength",
    "target",
    "tabs",
    "items",
    "search",
    "tiles",
    "swatches",
    "wheel",
    "rows",
    "get",
    "set",
    "run",
    "pick",
    "draw",
];
const TAB: &[&str] = &["id", "title", "items"];
const ITEM: &[&str] = &["id", "label", "value", "picture"];

pub(crate) struct Parsed {
    pub menu: Menu,
    pub titled: bool,
    pub calls: BTreeMap<RowKey, Calls>,
}

pub(crate) fn plain<'a>(v: &'a Value, at: &str) -> R<&'a Table> {
    match v {
        Value::Table(t) if t.metatable().is_none() => Ok(t),
        Value::Table(_) => Err(format!("{at}: a table with a metatable")),
        _ => Err(format!("{at}: a table expected, got {}", v.type_name())),
    }
}

fn record(v: &Value, at: &str, known: &[&'static str]) -> R<BTreeMap<&'static str, Value>> {
    let t = plain(v, at)?;
    let mut out = BTreeMap::new();
    for pair in t.pairs::<Value, Value>() {
        let (k, v) = pair.map_err(|e| format!("{at}: {e}"))?;
        if out.len() == FIELDS {
            return Err(format!("{at}: more than {FIELDS} fields"));
        }
        let Value::String(s) = &k else { return Err(format!("{at}: a field not named by a string")) };
        let name = s.as_bytes();
        let Some(&known) = known.iter().find(|n| n.as_bytes() == &name[..]) else {
            let shown = String::from_utf8_lossy(&name[..name.len().min(32)]).into_owned();
            return Err(format!("{at}: no field {shown:?} (fields: {})", known.join(", ")));
        };
        out.insert(known, v);
    }
    Ok(out)
}

pub(crate) fn list(v: &Value, at: &str, max: usize) -> R<Vec<Value>> {
    let t = plain(v, at)?;
    let n = t.raw_len();
    if n > max {
        return Err(format!("{at}: a list of at most {max} entries ({n})"));
    }
    (1..=n).map(|i| t.raw_get::<Value>(i).map_err(|e| format!("{at}: {e}"))).collect()
}

pub(crate) fn string(v: &Value, at: &str, chars: usize) -> R<String> {
    let Value::String(s) = v else { return Err(format!("{at}: a string expected, got {}", v.type_name())) };
    let b = s.as_bytes();
    if b.len() > chars.saturating_mul(4) {
        return Err(format!("{at}: longer than {chars} characters"));
    }
    String::from_utf8(b.to_vec()).map_err(|_| format!("{at}: not UTF-8"))
}

pub(crate) fn number(v: &Value, at: &str) -> R<f64> {
    match v {
        Value::Integer(i) => Ok(*i as f64),
        Value::Number(n) if n.is_finite() => Ok(*n),
        _ => Err(format!("{at}: a finite number expected, got {}", v.type_name())),
    }
}

pub(crate) fn whole(v: &Value, at: &str, min: f64, max: f64) -> R<f64> {
    let n = number(v, at)?;
    if n.fract() != 0.0 || n < min || n > max {
        return Err(format!("{at}: a whole number from {min} to {max} expected, got {n}"));
    }
    Ok(n)
}

fn flag(v: &Value, at: &str) -> R<bool> {
    match v {
        Value::Boolean(b) => Ok(*b),
        _ => Err(format!("{at}: true or false expected, got {}", v.type_name())),
    }
}

pub(crate) fn picture(v: &Value, at: &str, package: &str, catalog: &Catalog) -> R<Picture> {
    let s = string(v, at, 256)?;
    let p = Picture::parse(&s).map_err(|e| format!("{at}: {e}"))?;
    match &p {
        Picture::Content(id) => {
            let known = catalog.ids.contains_key(id) && id.kind() == ContentKind::Texture;
            if !known {
                return Err(format!("{at}: no texture {id}"));
            }
        }
        Picture::Live(id) if id.package() != package => {
            return Err(format!("{at}: a live image of another package ({})", id.package()));
        }
        Picture::Live(_) => {}
    }
    Ok(p)
}

pub(crate) fn colour(v: &Value, at: &str) -> R<u32> {
    Ok(whole(v, at, 0.0, f64::from(0xFF_FFFF_u32))? as u32)
}

pub(crate) fn parse(v: &Value, package: &str, catalog: &Catalog, mk: MakeCallback, actions: bool) -> R<Parsed> {
    let f = record(v, "the menu", MENU)?;
    let title = f.get("title").map(|v| string(v, "the menu's title", limits::TITLE)).transpose()?;
    let description = f
        .get("description")
        .map(|v| string(v, "the description", limits::DESCRIPTION))
        .transpose()?
        .unwrap_or_default();
    let pages_v = f.get("pages").ok_or("the menu has no pages")?;
    let shown = title.clone().unwrap_or_else(|| package.to_string());
    let mut menu = Menu { package: package.to_string(), title: shown, description, pages: Vec::new() };
    let mut calls = BTreeMap::new();
    for (k, pv) in list(pages_v, "pages", limits::PAGES)?.iter().enumerate() {
        let at = format!("pages[{}]", k + 1);
        menu.pages.push(page(pv, &at, package, catalog, mk, &mut calls)?);
    }
    menu.check().map_err(|r| format!("{}: {}", r.at, r.why))?;
    let (kept, why) =
        if actions { (2, "two are kept: its settings and its controls") } else { (1, "one is kept for its settings") };
    if menu.pages.len() > limits::PAGES - kept {
        return Err(format!("a menu has at most {} pages ({why})", limits::PAGES - kept));
    }
    let first: usize = menu.pages.first().map_or(0, |p| p.rows.iter().map(Row::cells).sum());
    if first > limits::ROWS - kept {
        return Err(format!("the first page has at most {} rows ({why})", limits::ROWS - kept));
    }
    Ok(Parsed { menu, titled: title.is_some(), calls })
}

fn page(
    v: &Value,
    at: &str,
    package: &str,
    catalog: &Catalog,
    mk: MakeCallback,
    calls: &mut BTreeMap<RowKey, Calls>,
) -> R<Page> {
    let f = record(v, at, PAGE)?;
    let id = string(f.get("id").ok_or_else(|| format!("{at}: no id"))?, &format!("{at}.id"), limits::ID)?;
    if id.starts_with('_') {
        return Err(format!("{at}: page ids starting with _ are the game's (the settings page, {SETTINGS_PAGE})"));
    }
    let title =
        string(f.get("title").ok_or_else(|| format!("{at}: no title"))?, &format!("{at}.title"), limits::TITLE)?;
    let subtitle = match f.get("subtitle") {
        Some(v) => string(v, &format!("{at}.subtitle"), limits::SUBTITLE)?,
        None => String::new(),
    };
    let mut rows = Vec::new();
    let rows_v = f.get("rows").ok_or_else(|| format!("{at}: no rows"))?;
    for (k, rv) in list(rows_v, &format!("{at}.rows"), limits::ROWS)?.iter().enumerate() {
        let at = format!("{at}.rows[{}]", k + 1);
        let (r, c) = row(rv, &at, package, catalog, mk)?;
        if !c.is_empty() {
            calls.insert((id.clone(), r.id.clone()), c);
        }
        rows.push(r);
    }
    Ok(Page { id, title, subtitle, rows })
}

fn need<'a>(f: &'a BTreeMap<&'static str, Value>, at: &str, name: &str) -> R<&'a Value> {
    f.get(name).ok_or_else(|| format!("{at}: no {name}"))
}

fn row(v: &Value, at: &str, package: &str, catalog: &Catalog, mk: MakeCallback) -> R<(Row, Calls)> {
    let f = record(v, at, ROW)?;
    let s = |name: &str, max: usize| -> R<Option<String>> {
        f.get(name).map(|v| string(v, &format!("{at}.{name}"), max)).transpose()
    };
    let n = |name: &str| -> R<Option<f64>> { f.get(name).map(|v| number(v, &format!("{at}.{name}"))).transpose() };
    let b = |name: &str| -> R<Option<bool>> { f.get(name).map(|v| flag(v, &format!("{at}.{name}"))).transpose() };
    let id = s("id", limits::ID)?.ok_or_else(|| format!("{at}: no id"))?;
    if id.starts_with('_') {
        return Err(format!("{at}: row ids starting with _ are the game's (the row of its settings page)"));
    }
    let kind_name = s("kind", 16)?.ok_or_else(|| format!("{at}: no kind ({})", KINDS.join(", ")))?;
    let label = s("label", limits::LABEL)?.unwrap_or_default();
    let kind = match kind_name.as_str() {
        "header" => Kind::Header,
        "label" => Kind::Label { value: s("value", limits::VALUE)?.unwrap_or_default() },
        "action" => Kind::Action { confirm: s("confirm", limits::DESCRIPTION)? },
        "toggle" => Kind::Toggle { on: b("value")?.unwrap_or(false) },
        "choice" => {
            let values = list(need(&f, at, "values")?, &format!("{at}.values"), limits::CHOICES)?
                .iter()
                .enumerate()
                .map(|(k, v)| string(v, &format!("{at}.values[{}]", k + 1), limits::VALUE))
                .collect::<R<Vec<String>>>()?;
            let index = match f.get("value") {
                Some(v) => whole(v, &format!("{at}.value"), 1.0, values.len().max(1) as f64)? as usize - 1,
                None => 0,
            };
            Kind::Choice { values, index }
        }
        "slider" | "number" => {
            let (min, max) = (n("min")?.unwrap_or(0.0), n("max")?.unwrap_or(1.0));
            let step = n("step")?.unwrap_or(if kind_name == "slider" { (max - min) / 20.0 } else { 1.0 });
            let value = n("value")?.unwrap_or(min);
            if kind_name == "slider" {
                Kind::Slider { min, max, step, value, text: None }
            } else {
                let decimals = match f.get("decimals") {
                    Some(v) => whole(v, &format!("{at}.decimals"), 0.0, f64::from(limits::DECIMALS))? as u8,
                    None => 0,
                };
                Kind::Number { min, max, step, decimals, value }
            }
        }
        "text" => {
            let max_len = match f.get("maxLength") {
                Some(v) => whole(v, &format!("{at}.maxLength"), 1.0, limits::TEXT as f64)? as usize,
                None => limits::TEXT,
            };
            Kind::Text { value: s("value", limits::TEXT)?.unwrap_or_default(), max_len }
        }
        "page" => Kind::Page { target: s("target", limits::ID)?.ok_or_else(|| format!("{at}: no target"))? },
        "list" => {
            let tabs = match (f.get("tabs"), f.get("items")) {
                (Some(_), Some(_)) => return Err(format!("{at}: tabs or items, not both")),
                (Some(t), None) => tabs(t, &format!("{at}.tabs"), package, catalog)?,
                (None, Some(i)) => {
                    let items = items(i, &format!("{at}.items"), package, catalog, &mut 0)?;
                    vec![Tab { id: "all".into(), title: String::new(), items }]
                }
                (None, None) => vec![Tab { id: "all".into(), title: String::new(), items: Vec::new() }],
            };
            Kind::List { tabs, search: b("search")?.unwrap_or(false), tiles: b("tiles")?.unwrap_or(false) }
        }
        "color" => {
            let swatches = match f.get("swatches") {
                Some(v) => list(v, &format!("{at}.swatches"), limits::SWATCHES)?
                    .iter()
                    .enumerate()
                    .map(|(k, c)| colour(c, &format!("{at}.swatches[{}]", k + 1)))
                    .collect::<R<Vec<u32>>>()?,
                None => Vec::new(),
            };
            let value = f.get("value").map(|v| colour(v, &format!("{at}.value"))).transpose()?.unwrap_or(0xFF_FFFF);
            Kind::Colour { value, swatches, wheel: b("wheel")?.unwrap_or(true) }
        }
        "canvas" => {
            let rows = match f.get("rows") {
                Some(v) => whole(v, &format!("{at}.rows"), 1.0, f64::from(limits::CANVAS_ROWS))? as u8,
                None => 1,
            };
            Kind::Canvas { rows }
        }
        other => return Err(format!("{at}: no kind {other:?} ({})", KINDS.join(", "))),
    };
    let picture = f.get("picture").map(|v| picture(v, &format!("{at}.picture"), package, catalog)).transpose()?;
    let label = if label.is_empty() { id.clone() } else { label };
    let row = Row {
        id,
        label,
        description: s("description", limits::DESCRIPTION)?.unwrap_or_default(),
        enabled: b("enabled")?.unwrap_or(true),
        picture,
        input: b("input")?.unwrap_or(false),
        kind,
    };
    Ok((row.clone(), callbacks(&f, at, &row, mk)?))
}

pub(crate) fn tabs(v: &Value, at: &str, package: &str, catalog: &Catalog) -> R<Vec<Tab>> {
    let mut total = 0;
    let mut out = Vec::new();
    for (k, tv) in list(v, at, limits::TABS)?.iter().enumerate() {
        let at = format!("{at}[{}]", k + 1);
        let f = record(tv, &at, TAB)?;
        let id = string(need(&f, &at, "id")?, &format!("{at}.id"), limits::ID)?;
        let title = f.get("title").map(|v| string(v, &format!("{at}.title"), limits::TITLE)).transpose()?;
        let items = match f.get("items") {
            Some(v) => items(v, &format!("{at}.items"), package, catalog, &mut total)?,
            None => Vec::new(),
        };
        out.push(Tab { id, title: title.unwrap_or_default(), items });
    }
    Ok(out)
}

pub(crate) fn items(v: &Value, at: &str, package: &str, catalog: &Catalog, total: &mut usize) -> R<Vec<Item>> {
    let left = limits::ITEMS.saturating_sub(*total);
    let vs = list(v, at, left).map_err(|e| format!("{e} (a list has at most {} items in all)", limits::ITEMS))?;
    *total += vs.len();
    let mut out = Vec::with_capacity(vs.len());
    for (k, iv) in vs.iter().enumerate() {
        let at = format!("{at}[{}]", k + 1);
        let f = record(iv, &at, ITEM)?;
        let s = |name: &str, max: usize| f.get(name).map(|v| string(v, &format!("{at}.{name}"), max)).transpose();
        let id = s("id", limits::ID)?.ok_or_else(|| format!("{at}: no id"))?;
        let label = s("label", limits::LABEL)?.unwrap_or_else(|| id.clone());
        let picture = f.get("picture").map(|v| picture(v, &format!("{at}.picture"), package, catalog)).transpose()?;
        out.push(Item { id, label, value: s("value", limits::VALUE)?.unwrap_or_default(), picture });
    }
    Ok(out)
}

fn allowed(kind: &Kind) -> &'static [&'static str] {
    match kind {
        Kind::Header | Kind::Page { .. } | Kind::Binding => &[],
        Kind::Label { .. } => &["get"],
        Kind::Action { .. } => &["run"],
        Kind::Toggle { .. }
        | Kind::Choice { .. }
        | Kind::Slider { .. }
        | Kind::Number { .. }
        | Kind::Text { .. }
        | Kind::Colour { .. } => &["get", "set"],
        Kind::List { .. } => &["get", "pick"],
        Kind::Canvas { .. } => &["draw", "run"],
    }
}

fn callbacks(f: &BTreeMap<&'static str, Value>, at: &str, row: &Row, mk: MakeCallback) -> R<Calls> {
    let ok = allowed(&row.kind);
    let mut c = Calls::default();
    for name in ["get", "set", "run", "pick", "draw"] {
        let Some(v) = f.get(name) else { continue };
        if !ok.contains(&name) {
            return Err(format!("{at}: a row of its kind has no {name} (it may have: {})", ok.join(", ")));
        }
        let Value::Function(func) = v else { return Err(format!("{at}.{name}: a function expected")) };
        let cb = mk(func).map_err(|e| format!("{at}.{name}: {e}"))?;
        match name {
            "get" => c.get = Some(cb),
            "set" => c.set = Some(cb),
            "run" => c.run = Some(cb),
            "pick" => c.pick = Some(cb),
            _ => c.draw = Some(cb),
        }
    }
    Ok(c)
}
