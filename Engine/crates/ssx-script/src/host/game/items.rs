use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use ssx_content::item::{ItemId, ItemTexture, MAX_ITEMS, MAX_TEXTURES, TextureParam};
use ssx_content::user::UserId;
use ssx_content::{ContentId, Kind};

// PORT(choice): a package makes or changes at most four items a second (each copies its pictures into the profile's
// folder as PNG files); a restock names at most four items per kind of the store (its shown list's four) and five
// kinds. The console had no run-time items.
pub const WRITES_PER_SECOND: usize = 4;
pub const RESTOCK_PER_KIND: usize = 4;
pub const RESTOCK_KINDS: i64 = 5;
pub const MAX_STATS: usize = 6;
pub const STAT_TYPES: i64 = 37;

#[derive(Clone, Debug, PartialEq)]
pub enum ImageRef {
    Content(ContentId),
    User(UserId),
    Generated(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextureSpec {
    pub material: String,
    pub param: TextureParam,
    pub image: ImageRef,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MaskSpec {
    pub material: String,
    pub image: ImageRef,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LookSpec {
    pub values: ssx_content::shader::look::Look,
    pub masks: Vec<MaskSpec>,
}

impl LookSpec {
    pub fn checked(self) -> Result<LookSpec, String> {
        use ssx_content::item::look::{check_mask_materials, check_values};
        check_mask_materials(self.masks.iter().map(|m| m.material.as_str()))?;
        Ok(LookSpec { values: check_values(self.values)?, masks: self.masks })
    }

    pub fn is_empty(&self) -> bool {
        let v = &self.values;
        v.hook.is_none() && self.masks.is_empty() && v.parts.is_empty() && v.whole == Default::default()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ItemSpec {
    pub id: ItemId,
    pub base: ContentId,
    pub title: String,
    pub rarity: i64,
    pub level: Option<i64>,
    pub stats: Option<Vec<(i64, u8)>>,
    pub rider: Option<ContentId>,
    pub textures: Vec<TextureSpec>,
    pub look: Option<LookSpec>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ItemUpdate {
    pub id: ItemId,
    pub title: Option<String>,
    pub textures: Option<Vec<TextureSpec>>,
    pub look: Option<Option<LookSpec>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RestockRequest {
    pub kind: i64,
    pub rarity: i64,
    pub level: Option<i64>,
    pub slot: Option<i64>,
    pub rider: Option<ContentId>,
    pub base: Option<ContentId>,
    pub stats: Option<Vec<(i64, u8)>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MadeView {
    pub id: ItemId,
    pub title: String,
    pub base: ContentId,
    pub kind: i64,
    pub slot: i64,
    pub level: i64,
    pub rarity: i64,
    pub cost: i64,
    pub stats: Vec<(i64, u8)>,
    pub rider: Option<ContentId>,
    pub owned: bool,
    pub equipped: bool,
    pub offered: bool,
    pub textures: Vec<ItemTexture>,
    pub look: Option<std::sync::Arc<ssx_content::item::WornLook>>,
}

pub fn own_item(package: &str, s: &str) -> Result<ItemId, String> {
    let id = ItemId::parse(s).map_err(|e| format!("{s:?}: {e}"))?;
    if id.package() != package {
        return Err(format!("{id}: another package's item"));
    }
    Ok(id)
}

pub fn base_id(s: &str) -> Result<ContentId, String> {
    let id: ContentId = s.parse().map_err(|e| format!("base: {e}"))?;
    if id.namespace() != ssx_content::BASE_NAMESPACE || !matches!(id.kind(), Kind::Board | Kind::Gear) {
        return Err(format!("base: {id} is not a disc board or gear (ssx:board/…, ssx:gear/…)"));
    }
    Ok(id)
}

pub fn image_ref(package: &str, s: &str) -> Result<ImageRef, String> {
    use ssx_content::live::{ImageRef as Named, LiveId};
    let named = Named::parse(s).map_err(|e| format!("{s:?}: {e}"))?;
    let owner = match &named {
        Named::Content(id) => id.namespace(),
        Named::Live(l) => l.package(),
    };
    if owner != package {
        return Err(format!("{s}: another package's picture"));
    }
    match named {
        Named::Content(id) if id.kind() == Kind::Texture => Ok(ImageRef::Content(id)),
        Named::Live(LiveId::Generated { name, .. }) => Ok(ImageRef::Generated(name)),
        Named::Live(LiveId::User { kind, name, .. }) => {
            let id = UserId::new(package, kind, &name).map_err(|e| format!("{s}: {e}"))?;
            Ok(ImageRef::User(id))
        }
        _ => Err(format!("{s}: not a texture, a user image or a generated image")),
    }
}

pub fn textures_ok(textures: &[TextureSpec]) -> Result<(), String> {
    if textures.len() > MAX_TEXTURES {
        return Err(format!("{} textures; an item replaces at most {MAX_TEXTURES}", textures.len()));
    }
    for (i, t) in textures.iter().enumerate() {
        ssx_content::item::check_material(&t.material).map_err(|e| format!("textures[{}]: {e}", i + 1))?;
        if textures[..i].iter().any(|o| o.material == t.material && o.param == t.param) {
            return Err(format!("textures[{}]: {} {} twice", i + 1, t.material, t.param.name()));
        }
    }
    Ok(())
}

pub fn stats_ok(stats: &[(i64, i64)]) -> Result<Vec<(i64, u8)>, String> {
    if stats.len() > MAX_STATS {
        return Err(format!("{} stats; an item has at most {MAX_STATS}", stats.len()));
    }
    let mut out = Vec::new();
    for (i, &(t, v)) in stats.iter().enumerate() {
        if !(0..STAT_TYPES).contains(&t) {
            return Err(format!("stats[{}]: stat {t} is not a GearStats (0…36)", i + 1));
        }
        if out.iter().any(|&(o, _)| o == t) {
            return Err(format!("stats[{}]: stat {t} twice", i + 1));
        }
        let v = u8::try_from(v).ok().filter(|&v| v > 0).ok_or(format!("stats[{}]: value {v} is not 1…255", i + 1))?;
        out.push((t, v));
    }
    Ok(out)
}

pub fn restock_ok(requests: &[RestockRequest]) -> Result<(), String> {
    if let Some(i) = requests.iter().position(|r| r.stats.is_some() && r.base.is_none()) {
        return Err(format!("requests[{}]: stats are given with a base (the design they are made for)", i + 1));
    }
    for k in 0..RESTOCK_KINDS {
        let n = requests.iter().filter(|r| r.kind == k).count();
        if n > RESTOCK_PER_KIND {
            return Err(format!("{n} requests of kind {k}; a restock asks at most {RESTOCK_PER_KIND} per kind"));
        }
    }
    Ok(())
}

pub fn room(made: &[MadeView], package: &str) -> Result<(), String> {
    let n = made.iter().filter(|m| m.id.package() == package).count();
    if n >= MAX_ITEMS {
        return Err(format!("{package} has {n} items in the profile (at most {MAX_ITEMS})"));
    }
    Ok(())
}

#[derive(Default)]
pub struct ItemsWindow(BTreeMap<String, VecDeque<Duration>>);

impl ItemsWindow {
    pub(crate) fn take(&mut self, package: &str, now: Duration) -> Result<(), String> {
        let q = self.0.entry(package.to_string()).or_default();
        while q.front().is_some_and(|t| now.saturating_sub(*t) >= Duration::from_secs(1)) {
            q.pop_front();
        }
        if q.len() >= WRITES_PER_SECOND {
            return Err(format!("at most {WRITES_PER_SECOND} items made or changed a second per package"));
        }
        q.push_back(now);
        Ok(())
    }

    pub(crate) fn forget(&mut self, package: &str) {
        self.0.remove(package);
    }
}

#[cfg(test)]
mod tests;
