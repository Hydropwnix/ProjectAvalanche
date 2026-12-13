use ssx_content::item::ItemId;

use super::{KIND_SUIT, KINDS, Request, Roll, SLOT_ANY, Store, StoreContext, StoreData, StoreItem};
use crate::career::data::StoreTemplate;
use crate::career::profile::GeneratedItem;

pub fn given_stats(
    data: &StoreData,
    t: &StoreTemplate,
    level: i64,
    rarity: i64,
    given: &[(i64, u8)],
) -> Result<([(i64, u8); 6], bool), String> {
    let tb = &data.tables;
    let cap = tb.stat_cap.min(100);
    let li = (level.max(0) as usize).min(tb.stat_points.len().saturating_sub(1));
    let (bmin, bmax) = tb.bonus_points.get(li).copied().unwrap_or((0, 0));
    let mut out = [(-1, 0u8); 6];
    let (mut n, mut bonus) = (0, false);
    for (i, &(s, v)) in given.iter().enumerate() {
        if given[..i].iter().any(|g| g.0 == s) {
            return Err(format!("stat {s} twice"));
        }
        let normal = t.stats.iter().take(6).any(|&x| x == s);
        if normal && n < 6 && (1..=cap).contains(&i64::from(v)) {
            out[n] = (s, v);
            n += 1;
        } else if !normal && t.bonus_stats.contains(&s) && !bonus {
            if rarity < tb.bonus_min_rarity || !(bmin.max(1)..=bmax).contains(&i64::from(v)) {
                return Err(format!(
                    "the bonus stat {s} takes {bmin}…{bmax} at level {} from rarity {} ({v} at rarity {rarity})",
                    level + 1,
                    tb.bonus_min_rarity
                ));
            }
            out[5] = (s, v);
            bonus = true;
        } else if normal {
            return Err(format!("stat {s}: {v} is not 1…{cap}"));
        } else {
            return Err(format!("stat {s} is not one the template {:#010x} rolls", t.key));
        }
    }
    if bonus && n > 5 {
        return Err("six stats and a bonus stat: the bonus takes the sixth pair".into());
    }
    Ok((out, bonus))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Base {
    pub kind: i64,
    pub slot: i64,
    pub descriptions: [u32; 2],
    pub rider: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MadeError {
    NoTemplate { kind: i64, slot: i64, level: i64, rarity: i64 },
    Offered(ItemId),
    Design { request: usize, why: String },
}

impl std::fmt::Display for MadeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoTemplate { kind, slot, level, rarity } => write!(
                f,
                "no store template of kind {kind} takes slot {slot}, level {level} and rarity {rarity} (the generator \
                 makes none)"
            ),
            Self::Offered(id) => write!(f, "{id} is on offer already"),
            Self::Design { request, why } => write!(f, "requests[{}]: {why}", request + 1),
        }
    }
}

impl std::error::Error for MadeError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Restock {
    Request { kind: usize, req: Request },
    Design { base: Base, level: i64, rarity: i64, stats: Option<Vec<(i64, u8)>>, charlock: u32 },
}

pub fn design_takes(
    data: &StoreData,
    ctx: &StoreContext,
    base: &Base,
    (level, rarity): (i64, i64),
    stats: Option<&[(i64, u8)]>,
    charlock: u32,
) -> Result<(), String> {
    if base.rider != 0 && charlock != 0 && charlock != base.rider {
        return Err(format!(
            "the base's look is the rider {:#010x}'s, so the item is locked to that rider ({charlock:#010x} asked)",
            base.rider
        ));
    }
    let level = if level < 0 { ctx.level } else { level };
    let slot = if base.kind == 2 { base.slot } else { SLOT_ANY };
    let fitting: Vec<&StoreTemplate> = data
        .group(base.kind)
        .iter()
        .filter_map(|k| data.templates.get(k))
        .filter(|t| t.kind == base.kind && super::generate::template_fits(t, slot, level, rarity))
        .collect();
    let Some(first) = fitting.first() else {
        return Err(MadeError::NoTemplate { kind: base.kind, slot: base.slot, level, rarity }.to_string());
    };
    match stats {
        Some(g) if !fitting.iter().any(|t| given_stats(data, t, level, rarity, g).is_ok()) => {
            let why = given_stats(data, first, level, rarity, g).err().unwrap_or_default();
            Err(format!("no store template of kind {} takes the stats ({why})", base.kind))
        }
        _ => Ok(()),
    }
}

impl Store {
    pub fn roll_made(
        &mut self,
        data: &StoreData,
        ctx: &StoreContext,
        base: &Base,
        level: i64,
        roll: Roll<'_>,
        charlock: u32,
    ) -> Result<GeneratedItem, MadeError> {
        self.designed(data, ctx, base, (level, roll), charlock, 0).map(|item| GeneratedItem::from_offer(&item))
    }

    pub fn designed(
        &mut self,
        data: &StoreData,
        ctx: &StoreContext,
        base: &Base,
        (level, roll): (i64, Roll<'_>),
        charlock: u32,
        now_ms: i64,
    ) -> Result<StoreItem, MadeError> {
        let kind = usize::try_from(base.kind).unwrap_or(KINDS);
        let slot = if base.kind == 2 { base.slot } else { SLOT_ANY };
        let none = MadeError::NoTemplate { kind: base.kind, slot: base.slot, level, rarity: roll.rarity };
        if kind >= KINDS {
            return Err(none);
        }
        let req = Request { special: false, charlock, level, min_rarity: roll.rarity, slot };
        let mut item = self.made_with(data, ctx, kind, &req, roll, now_ms).ok_or(none.clone())?;
        if item.kind != base.kind {
            return Err(none);
        }
        item.slot = base.slot;
        item.descriptions = base.descriptions;
        item.charlock = if base.rider != 0 { base.rider } else { charlock };
        if base.kind == KIND_SUIT {
            item.level = 0;
        }
        Ok(item)
    }

    pub fn offer_made(
        &mut self,
        data: &StoreData,
        id: &ItemId,
        row: &GeneratedItem,
        now_ms: i64,
    ) -> Result<u32, MadeError> {
        let kind = usize::try_from(row.kind).ok().filter(|&k| k < KINDS).ok_or(MadeError::NoTemplate {
            kind: row.kind,
            slot: row.slot,
            level: row.level,
            rarity: row.rarity,
        })?;
        if self.stock.iter().flatten().any(|o| o.made.as_ref() == Some(id)) {
            return Err(MadeError::Offered(id.clone()));
        }
        let duration_ms = data.tables.durations.last().copied().unwrap_or(0).saturating_mul(60_000);
        let item = StoreItem {
            id: self.next_id,
            template: 0,
            kind: row.kind,
            slot: row.slot,
            level: row.level,
            rarity: row.rarity,
            charlock: row.charlock,
            descriptions: row.descriptions,
            cost: row.cost,
            stats: row.stats,
            name_format: row.name_format,
            special: false,
            mystery: false,
            wall_id: row.wall_id,
            sponsor: row.sponsor,
            duration_ms,
            expires_ms: now_ms.saturating_add(duration_ms),
            made: Some(id.clone()),
        };
        self.next_id += 1;
        self.offered[kind].push(item.id);
        self.stock[kind].push(item);
        Ok(self.next_id - 1)
    }

    pub fn withdraw_made(&mut self, id: &ItemId) {
        for k in 0..KINDS {
            let gone: Vec<u32> = self.stock[k].iter().filter(|o| o.made.as_ref() == Some(id)).map(|o| o.id).collect();
            self.stock[k].retain(|o| o.made.as_ref() != Some(id));
            self.offered[k].retain(|o| !gone.contains(o));
        }
    }

    pub fn made_offer(&self, id: &ItemId) -> Option<(usize, u32)> {
        (0..KINDS).find_map(|k| self.stock[k].iter().find(|o| o.made.as_ref() == Some(id)).map(|o| (k, o.id)))
    }

    pub fn restock(
        &mut self,
        data: &StoreData,
        ctx: &StoreContext,
        requests: &[Restock],
        now_ms: i64,
    ) -> Result<Vec<usize>, MadeError> {
        // PORT(choice): a design's rarity is the package's, raised to a package's rarity floor as every request's
        // lowest rarity is (`store_rarity_floor`), with no rarity draw (as `items.create`'s); the console's requests
        // always draw (0x82522FB8's 1000-wide roll) and have no design or stats of their own.
        let rarity = |r: i64| r.max(ctx.rarity_floor);
        for (i, r) in requests.iter().enumerate() {
            if let Restock::Design { base, level, rarity: asked, stats, charlock } = r {
                design_takes(data, ctx, base, (*level, rarity(*asked)), stats.as_deref(), *charlock)
                    .map_err(|why| MadeError::Design { request: i, why })?;
            }
        }
        self.purge(true, now_ms);
        let mut failed = Vec::new();
        for (i, r) in requests.iter().enumerate() {
            let made = match r {
                Restock::Request { kind, req } => {
                    *kind < KINDS && self.generate(data, ctx, *kind, req, now_ms).is_some()
                }
                Restock::Design { base, level, rarity: asked, stats, charlock } => {
                    let roll = Roll { rarity: rarity(*asked), stats: stats.as_deref() };
                    let item = self.designed(data, ctx, base, (*level, roll), *charlock, now_ms).ok();
                    match item.and_then(|i| usize::try_from(i.kind).ok().filter(|&k| k < KINDS).map(|k| (k, i))) {
                        Some((k, mut item)) => {
                            item.id = self.next_id;
                            self.next_id += 1;
                            self.stock[k].push(item);
                            true
                        }
                        None => false,
                    }
                }
            };
            if !made {
                failed.push(i);
            }
        }
        for list in &mut self.offered {
            list.clear();
        }
        self.refresh(data, ctx, now_ms);
        Ok(failed)
    }
}

#[cfg(test)]
mod tests;
