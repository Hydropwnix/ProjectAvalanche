use std::path::Path;

use ssx_content::item::ItemDraw;
use ssx_content::live::view::Worn;
use ssx_content::{BASE_NAMESPACE, ContentId, Kind};

use super::career::content_key;
use super::dress::DressRequest;
use super::ride::ride_rider;
use crate::career::CareerDb;
use crate::character::{DEFAULT_CHARACTER, GEAR_SLOTS, GearItem, Loadout};
use crate::content::GameContent;

pub struct Outfit {
    pub request: DressRequest,
    pub loadout: Loadout,
    pub notes: Vec<String>,
    pub keep_slots: Option<Vec<String>>,
}

fn item_draw(worn: &Worn) -> Option<ItemDraw> {
    match worn {
        Worn::Content(_) | Worn::Generated(_) => None,
        Worn::Made(m) => Some(ItemDraw { textures: m.textures.clone(), look: m.look.clone() }),
    }
}

fn gear_item(slot: i64) -> Option<GearItem> {
    match slot {
        12 => Some(GearItem::Jacket),
        13 => Some(GearItem::Pants),
        s => usize::try_from(s).ok().and_then(GearItem::from_slot),
    }
}

fn key_of(content: &GameContent, id: &ContentId) -> Result<u32, String> {
    if id.namespace() != BASE_NAMESPACE {
        return Ok(content_key(id));
    }
    let disc = content.disc_riders().ok_or("the disc's riders and items are not indexed")?;
    disc.key(id).ok_or_else(|| format!("{id}: no such record on the disc"))
}

struct ItemLook {
    slot: i64,
    rider: u32,
    descriptions: Vec<u32>,
}

fn look_of(content: &GameContent, db: &CareerDb, worn: &Worn) -> Result<ItemLook, String> {
    let Some(id) = worn.base() else {
        let Worn::Generated(g) = worn else { return Err(format!("{worn}: no base item")) };
        let descriptions = g.descriptions.iter().copied().take_while(|&d| d != 0).collect();
        return Ok(ItemLook { slot: g.slot, rider: g.rider, descriptions });
    };
    let key = key_of(content, id)?;
    let item = db.items.iter().find(|i| i.key == key).ok_or_else(|| format!("{id} is not a career item"))?;
    Ok(ItemLook { slot: item.slot, rider: item.rider, descriptions: item.descriptions.clone() })
}

fn rider_id(content: &GameContent, db: &CareerDb, key: u32) -> Option<ContentId> {
    let r = db.riders.iter().find(|r| r.key == key)?;
    match &r.content {
        Some(c) => Some(c.id.clone()),
        None => content.disc_riders()?.id_of(Kind::Character, key).cloned(),
    }
}

pub fn outfit(big_root: &Path, db: &CareerDb, rider: &ContentId, items: &[Worn]) -> Result<Outfit, String> {
    let content = GameContent::of(big_root);
    let rider_key = key_of(&content, rider)?;
    let r = db.riders.iter().find(|r| r.key == rider_key).ok_or_else(|| format!("{rider} is not a career rider"))?;
    let looks = r.content.as_ref().filter(|c| c.added).map_or(r.key, |c| c.stand_in);
    let mut entries: Vec<(usize, u32)> = Vec::new();
    let mut textured = Vec::new();
    let mut notes = Vec::new();
    let mut put = |slot: GearItem, description: u32, worn: &Worn| -> Result<(), String> {
        if entries.iter().any(|&(t, _)| t == slot as usize) {
            return Err(format!("{worn}: another item already fills its slot {slot:?}"));
        }
        entries.push((slot as usize, description));
        if let Some(draw) = item_draw(worn) {
            textured.push((slot, draw));
        }
        Ok(())
    };
    for worn in items {
        let item = look_of(&content, db, worn)?;
        let slot =
            gear_item(item.slot).ok_or_else(|| format!("{worn}: a rider wears nothing of slot {}", item.slot))?;
        let first = *item.descriptions.first().ok_or_else(|| format!("{worn} has no look"))?;
        let description =
            if item.rider != 0 && item.rider != r.key { db.rider_description(looks, first, item.slot) } else { first };
        if description == 0 {
            notes.push(format!("{worn}: {rider} has no look of it; the slot keeps the rider's own"));
            continue;
        }
        put(slot, description, worn)?;
        if slot == GearItem::Jacket
            && let Some(&pants) = item.descriptions.get(1)
        {
            put(GearItem::Pants, pants, worn)?;
        }
    }
    let descriptions: Vec<u32> = entries.iter().map(|&(_, d)| d).collect();
    let ride = ride_rider(big_root, rider.as_str(), None, &descriptions, false)?;
    notes.extend(ride.notes);
    let mut loadout = Loadout::from_setup(&entries, [None; 2]);
    loadout.looks = textured;
    Ok(Outfit { request: ride.request, loadout, notes, keep_slots: None })
}

pub fn item_alone(big_root: &Path, db: &CareerDb, worn: &Worn, rider: Option<&ContentId>) -> Result<Outfit, String> {
    let content = GameContent::of(big_root);
    let rec = look_of(&content, db, worn)?;
    let slot = gear_item(rec.slot).ok_or_else(|| format!("{worn}: a rider wears nothing of slot {}", rec.slot))?;
    let default = ContentId::new(BASE_NAMESPACE, Kind::Character, DEFAULT_CHARACTER).map_err(|e| e.to_string())?;
    let wearer = match rider {
        Some(r) => r.clone(),
        None => (rec.rider != 0).then(|| rider_id(&content, db, rec.rider)).flatten().unwrap_or(default),
    };
    let mut out = outfit(big_root, db, &wearer, std::slice::from_ref(worn))?;
    let field = |g: GearItem| GEAR_SLOTS.iter().find(|s| s.item == g).map(|s| s.field.to_lowercase());
    let mut slots: Vec<String> = field(slot).into_iter().collect();
    if slot == GearItem::Jacket {
        slots.extend(field(GearItem::Pants));
    }
    out.keep_slots = Some(slots);
    Ok(out)
}

pub fn look_alone(big_root: &Path, db: &CareerDb, look: u32, rider: Option<&ContentId>) -> Result<Outfit, String> {
    let content = GameContent::of(big_root);
    let d = db.descriptions.iter().find(|d| d.key == look).ok_or_else(|| format!("look {look:#010x}: no such look"))?;
    let slot =
        gear_item(d.slot).ok_or_else(|| format!("look {look:#010x}: a rider wears nothing of slot {}", d.slot))?;
    let default = ContentId::new(BASE_NAMESPACE, Kind::Character, DEFAULT_CHARACTER).map_err(|e| e.to_string())?;
    let wearer = match rider {
        Some(r) => r.clone(),
        None => (d.rider != 0).then(|| rider_id(&content, db, d.rider)).flatten().unwrap_or(default),
    };
    let ride = ride_rider(big_root, wearer.as_str(), None, &[look], false)?;
    let loadout = Loadout::from_setup(&[(slot as usize, look)], [None; 2]);
    let field = GEAR_SLOTS.iter().find(|s| s.item == slot).map(|s| s.field.to_lowercase());
    Ok(Outfit { request: ride.request, loadout, notes: ride.notes, keep_slots: Some(field.into_iter().collect()) })
}

#[cfg(test)]
mod tests;
