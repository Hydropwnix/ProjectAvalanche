use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Serialize;
use ssx_formats::t3db::LocStrings;

use crate::career::{CareerDb, DropType};

const LOC_FILE: &str = "data/xenon/loc/eng_us.db";
pub const DROPS: usize = 265;
pub const EXPLORE: usize = 153;
pub const EVENT_TYPES: [usize; 8] = [22, 15, 63, 10, 56, 15, 62, 22];
pub const VERSION: u32 = 1;

#[derive(Debug, Serialize)]
pub struct Table {
    pub version: u32,
    pub drops: Vec<Row>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Row {
    pub key: u32,
    pub slug: String,
    pub name: Option<String>,
    pub peak: Option<String>,
    pub region: Option<String>,
    pub ge: u32,
    #[serde(rename = "type")]
    pub drop_type: i32,
    pub event: i64,
}

fn drop_type_value(t: DropType) -> i32 {
    match t {
        DropType::Explore => 0,
        DropType::Campaign => 1,
        DropType::Type2 => 2,
        DropType::Custom => 3,
        DropType::None => -1,
    }
}

// PORT(choice): a drop's slug is its English name in lower case, each run of other characters one `-`, with `-<key in
// hex>` added when two drops share it or it is empty; the website's own anchor text. The console had no website.
pub fn slug(name: Option<&str>, key: u32, taken: &BTreeSet<String>) -> String {
    let mut s = String::new();
    for c in name.unwrap_or("").chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.is_empty() && !s.ends_with('-') {
            s.push('-');
        }
    }
    let s = s.trim_end_matches('-').to_string();
    if s.is_empty() || taken.contains(&s) {
        format!("{}{}{key:08x}", s, if s.is_empty() { "" } else { "-" })
    } else {
        s
    }
}

pub fn build(big_root: &Path) -> Result<Table> {
    let career = CareerDb::load_disc(big_root)?;
    let path = ssx_rules::data_roots::find(big_root, LOC_FILE).with_context(|| format!("{LOC_FILE} not found"))?;
    let drops = rows(&career, &path)?;
    check(&drops)?;
    Ok(Table { version: VERSION, drops })
}

pub fn build_mounted(big_root: &Path) -> Result<Table> {
    let disc: BTreeSet<u32> = CareerDb::load_disc(big_root)?.events.iter().map(|e| e.key).collect();
    let career = CareerDb::load(big_root)?;
    let path = ssx_rules::data_roots::loc_database(big_root, LOC_FILE)
        .with_context(|| format!("{LOC_FILE} not found in the mounted chain"))?;
    let drops = rows(&career, &path)?;
    let (on_disc, added): (Vec<&Row>, Vec<&Row>) = drops.iter().partition(|d| disc.contains(&d.key));
    check(&on_disc.into_iter().cloned().collect::<Vec<_>>())?;
    if let Some(d) =
        added.iter().find(|d| d.drop_type != -1 && (d.name.is_none() || d.peak.is_none() || d.region.is_none()))
    {
        bail!("a package's drop {:08x} has no name, peak or region", d.key);
    }
    Ok(Table { version: VERSION, drops })
}

fn rows(career: &CareerDb, path: &Path) -> Result<Vec<Row>> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let strings = LocStrings::parse(&bytes).with_context(|| format!("parsing {}", path.display()))?;
    let text = |key: &str| strings.get(key).map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);

    let mut events: Vec<_> = career.events.iter().collect();
    events.sort_by_key(|e| e.key);
    let mut taken = BTreeSet::new();
    let mut drops = Vec::with_capacity(events.len());
    for e in events {
        let name = career.title_of(e).and_then(text);
        let (peak, range) = if e.drop == 0 { (0, 0) } else { career.peak_and_range(e) };
        let peak_name = career.peak(peak).and_then(|p| text(&p.title));
        let region = career.range(range).and_then(|r| text(&r.title));
        let s = slug(name.as_deref(), e.key, &taken);
        taken.insert(s.clone());
        drops.push(Row {
            key: e.key,
            slug: s,
            name,
            peak: peak_name,
            region,
            ge: e.drop,
            drop_type: drop_type_value(e.drop_type),
            event: e.event_type,
        });
    }
    Ok(drops)
}

pub fn check(drops: &[Row]) -> Result<()> {
    if drops.len() != DROPS {
        bail!("{} ui_drop collections, the disc has {DROPS}", drops.len());
    }
    let explore: Vec<_> = drops.iter().filter(|d| d.drop_type == 0).collect();
    if explore.len() != EXPLORE {
        bail!("{} Explore boards, the disc has {EXPLORE}", explore.len());
    }
    let mut counts = [0usize; 8];
    for d in drops {
        let Some(n) = usize::try_from(d.event).ok().and_then(|t| counts.get_mut(t)) else {
            bail!("{:08x}: UI_EventType {}", d.key, d.event);
        };
        *n += 1;
    }
    if counts != EVENT_TYPES {
        bail!("UI_EventType counts {counts:?}, the disc has {EVENT_TYPES:?}");
    }
    if let Some(d) = explore.iter().find(|d| d.name.is_none() || d.peak.is_none() || d.region.is_none()) {
        bail!("Explore board {:08x} has no name, peak or region", d.key);
    }
    Ok(())
}

pub fn missing_from(table: &Table, service_table: &str) -> (Vec<u32>, usize) {
    let ours: BTreeSet<u32> = table.drops.iter().map(|d| d.key).collect();
    let mut read = 0;
    let mut missing = BTreeMap::new();
    for line in service_table.lines() {
        let Some(rest) = line.trim_start().strip_prefix("Drop { key: 0x") else { continue };
        let Some(hex) = rest.get(..8) else { continue };
        let Ok(key) = u32::from_str_radix(hex, 16) else { continue };
        read += 1;
        if !ours.contains(&key) {
            missing.insert(key, ());
        }
    }
    (missing.into_keys().collect(), read)
}

#[cfg(test)]
mod tests;
