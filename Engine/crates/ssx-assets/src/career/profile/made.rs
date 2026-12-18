use std::collections::BTreeMap;

use ssx_content::hash::ContentHash;
use ssx_content::item::look::{ItemLook, is_look_field};
use ssx_content::item::{ItemDraw, ItemId, TextureParam, WornLook, parse_hash};
use ssx_content::profile_state::{Fields, StateValue};
use ssx_content::{ContentId, Kind};

use super::{GeneratedItem, Profile};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MadeTexture {
    pub material: String,
    pub param: TextureParam,
    pub hash: ContentHash,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MadeItem {
    pub base: ContentId,
    pub title: String,
    pub row: GeneratedItem,
    pub textures: Vec<MadeTexture>,
    pub look: Option<ItemLook>,
    pub equip_id: Option<u32>,
    pub extra: Fields,
}

fn hex(h: &ContentHash) -> StateValue {
    StateValue::Text(h.to_string())
}

pub const MADE_KINDS: std::ops::RangeInclusive<i64> = 0..=2;
pub const STAT_TYPES: std::ops::RangeInclusive<i64> = -1..=36;

impl MadeItem {
    pub fn to_fields(&self) -> Fields {
        let mut f = self.extra.clone();
        let mut int = |k: &str, v: i64| {
            f.insert(k.to_string(), StateValue::Int(v));
        };
        let r = &self.row;
        int("kind", r.kind);
        int("slot", r.slot);
        int("level", r.level);
        int("rarity", r.rarity);
        int("cost", r.cost);
        int("charlock", i64::from(r.charlock));
        int("desc1", i64::from(r.descriptions[0]));
        int("desc2", i64::from(r.descriptions[1]));
        for (i, (t, v)) in r.stats.iter().enumerate() {
            int(&format!("stat_type_{}", i + 1), *t);
            int(&format!("stat_{}", i + 1), i64::from(*v));
        }
        for (i, n) in r.name_format.iter().enumerate() {
            int(&format!("name_format_{}", i + 1), *n);
        }
        int("wall_id", r.wall_id);
        int("sponsor", r.sponsor);
        if let Some(e) = self.equip_id {
            int("equip_id", i64::from(e));
        }
        f.insert("base".into(), StateValue::Text(self.base.to_string()));
        f.insert("title".into(), StateValue::Text(self.title.clone()));
        for (i, t) in self.textures.iter().enumerate() {
            f.insert(format!("texture_{}_material", i + 1), StateValue::Text(t.material.clone()));
            f.insert(format!("texture_{}_param", i + 1), StateValue::Text(t.param.name().to_string()));
            f.insert(format!("texture_{}_file", i + 1), hex(&t.hash));
        }
        if let Some(l) = &self.look {
            l.to_fields(&mut f);
        }
        f
    }

    pub fn from_fields(f: &Fields) -> Result<MadeItem, String> {
        Self::read(f).map(|(m, _)| m)
    }

    pub fn read(f: &Fields) -> Result<(MadeItem, Option<String>), String> {
        let int = |k: &str| match f.get(k) {
            Some(StateValue::Int(v)) => Ok(*v),
            Some(_) => Err(format!("{k}: an integer")),
            None => Err(format!("no {k}")),
        };
        let text = |k: &str| match f.get(k) {
            Some(StateValue::Text(t)) => Ok(t.clone()),
            Some(_) => Err(format!("{k}: a text")),
            None => Err(format!("no {k}")),
        };
        let within = |k: &str, r: std::ops::RangeInclusive<i64>| {
            let v = int(k)?;
            if r.contains(&v) { Ok(v) } else { Err(format!("{k} {v} is outside {}…{}", r.start(), r.end())) }
        };
        let key = |k: &str| within(k, 0..=i64::from(u32::MAX)).map(|v| v as u32);
        let base: ContentId = text("base")?.parse().map_err(|e| format!("base: {e}"))?;
        if !matches!(base.kind(), Kind::Board | Kind::Gear) {
            return Err(format!("base {base}: not a board or gear id"));
        }
        let title = text("title")?;
        ssx_content::item::check_title(&title)?;
        let mut stats = [(-1, 0u8); 6];
        for (i, s) in stats.iter_mut().enumerate() {
            let t = within(&format!("stat_type_{}", i + 1), STAT_TYPES)?;
            let v = within(&format!("stat_{}", i + 1), 0..=i64::from(u8::MAX))?;
            *s = (t, v as u8);
        }
        let mut name_format = [0i64; 4];
        for (i, n) in name_format.iter_mut().enumerate() {
            *n = within(&format!("name_format_{}", i + 1), 0..=i64::from(i32::MAX))?;
        }
        let row = GeneratedItem {
            equip_id: 0,
            kind: within("kind", MADE_KINDS)?,
            slot: within("slot", -1..=15)?,
            level: within("level", 0..=i64::from(i32::MAX))?,
            rarity: within("rarity", 0..=4)?,
            cost: within("cost", 0..=i64::from(i32::MAX))?,
            charlock: key("charlock")?,
            descriptions: [key("desc1")?, key("desc2")?],
            stats,
            name_format,
            wall_id: within("wall_id", i64::from(i32::MIN)..=i64::from(i32::MAX))?,
            sponsor: within("sponsor", i64::from(i32::MIN)..=i64::from(i32::MAX))?,
        };
        let hash = |k: &str| text(k).and_then(|t| parse_hash(&t).ok_or_else(|| format!("{k}: 64 hex digits")));
        let mut textures = Vec::new();
        for i in 1..=ssx_content::item::MAX_TEXTURES {
            let m = format!("texture_{i}_material");
            if !f.contains_key(&m) {
                break;
            }
            let material = text(&m)?;
            ssx_content::item::check_material(&material)?;
            let p = text(&format!("texture_{i}_param"))?;
            let param = TextureParam::from_name(&p).ok_or_else(|| format!("texture_{i}_param {p:?}: not a texture"))?;
            textures.push(MadeTexture { material, param, hash: hash(&format!("texture_{i}_file"))? });
        }
        let equip_id = if f.contains_key("equip_id") { Some(key("equip_id")?) } else { None };
        let (look, refused) = match ItemLook::from_fields(f) {
            None => (None, None),
            Some(Ok(l)) => (Some(l), None),
            Some(Err(why)) => (None, Some(format!("its look is not drawn: {why}"))),
        };
        let mut m = MadeItem { base, title, row, textures, look, equip_id: Some(0), extra: Fields::new() };
        let read = m.to_fields();
        m.equip_id = equip_id;
        m.extra = f.iter().filter(|(k, _)| !read.contains_key(*k)).map(|(k, v)| (k.clone(), v.clone())).collect();
        Ok((m, refused))
    }

    pub fn set_look(&mut self, look: Option<ItemLook>) {
        self.extra.retain(|k, _| !is_look_field(k));
        self.look = look;
    }

    pub fn copies(&self) -> impl Iterator<Item = ContentHash> + '_ {
        let masks = self.look.iter().flat_map(|l| l.masks.iter().map(|m| m.hash));
        self.textures.iter().map(|t| t.hash).chain(masks)
    }
}

impl Profile {
    // PORT(choice): a run-time item is the profile's, not its package's: read, named, drawn, equipped and sold whether
    // the package that made it is installed, switched on or gone (its title is the entry's, its textures the profile's
    // own copies); only a change (`items.*`) needs the package running. An entry that does not read is kept as read.
    // The console had no run-time items.
    pub(super) fn adopt_made(&mut self) -> Vec<String> {
        self.made.clear();
        let mut notes = Vec::new();
        let mut linked = BTreeMap::new();
        for (id, fields) in &self.mod_state.items {
            match MadeItem::read(fields) {
                Ok((mut m, refused)) => {
                    if let Some(why) = refused {
                        notes.push(format!("{id}: {why} (its fields kept as read; the item drawn without it)"));
                    }
                    if let Some(e) = m.equip_id
                        && (linked.contains_key(&e) || !self.generated.get(&e).is_some_and(|r| m.holds(r)))
                    {
                        m.equip_id = None;
                    }
                    if let Some(e) = m.equip_id {
                        linked.insert(e, id.clone());
                    }
                    self.made.insert(id.clone(), m);
                }
                Err(e) => notes.push(format!("{id}: {e} (kept as read, not used)")),
            }
        }
        notes
    }

    pub fn made_textures(&self) -> std::collections::BTreeSet<ContentHash> {
        self.made.values().flat_map(MadeItem::copies).collect()
    }

    pub fn made_of_row(&self, equip_id: u32) -> Option<(&ItemId, &MadeItem)> {
        self.made.iter().find(|(_, m)| m.equip_id == Some(equip_id))
    }

    pub fn remove_generated_row(&mut self, equip_id: u32) -> Option<GeneratedItem> {
        let row = self.generated.remove(&equip_id)?;
        for m in self.made.values_mut().filter(|m| m.equip_id == Some(equip_id)) {
            m.equip_id = None;
        }
        Some(row)
    }

    pub fn put_made(&mut self, id: &ItemId, item: MadeItem) -> Result<(), String> {
        if !self.mod_state.set_item(id, item.to_fields()) {
            return Err(format!(
                "the profile's mod state holds {} entries already (at most {})",
                self.mod_state.len(),
                ssx_content::profile_state::MAX_ENTRIES
            ));
        }
        if let Some(old) = self.made.insert(id.clone(), item) {
            self.released_copies.extend(old.copies());
        }
        Ok(())
    }

    pub fn forget_made(&mut self, id: &ItemId) -> Option<MadeItem> {
        self.mod_state.items.remove(id);
        let m = self.made.remove(id)?;
        self.released_copies.extend(m.copies());
        Some(m)
    }

    pub(super) fn made_to_state(&self, st: &mut ssx_content::profile_state::ModState) {
        for (id, m) in &self.made {
            st.items.insert(id.clone(), m.to_fields());
        }
    }
}

impl Profile {
    pub fn grant_made(&mut self, db: &crate::career::CareerDb, id: &ItemId) -> Result<u32, String> {
        let m = self.made.get(id).ok_or_else(|| format!("{id}: no such item"))?;
        if m.equip_id.is_some() {
            return Err(format!("{id} is owned already"));
        }
        let capacity = self.rows_at_open.generated.saturating_add(db.table_caps.generated);
        if self.generated.len() >= capacity {
            return Err(format!("the equip_generated table is full ({capacity} rows)"));
        }
        let mut row = m.row.clone();
        let equip_id = self.next_equip_id();
        row.equip_id = equip_id;
        if row.kind == crate::career::store::KIND_GEAR && row.slot >= 0 {
            self.add_gear_type(row.slot);
        }
        self.generated.insert(equip_id, row);
        if let Some(m) = self.made.get_mut(id) {
            m.equip_id = Some(equip_id);
        }
        Ok(equip_id)
    }
}

impl MadeItem {
    pub fn holds(&self, row: &GeneratedItem) -> bool {
        GeneratedItem { equip_id: 0, ..row.clone() } == self.row
    }

    pub fn looks(&self) -> Vec<ssx_content::item::ItemTexture> {
        let id = |t: &MadeTexture| ssx_content::item::texture_id(&t.hash).ok();
        let look = |t: &MadeTexture| {
            Some(ssx_content::item::ItemTexture { material: t.material.clone(), param: t.param, texture: id(t)? })
        };
        self.textures.iter().filter_map(look).collect()
    }

    pub fn draw(&self, id: &ItemId) -> ItemDraw {
        let look = self.look.clone().map(|look| std::sync::Arc::new(WornLook { item: id.clone(), look }));
        ItemDraw { textures: self.looks(), look }
    }
}

#[cfg(test)]
mod tests;
