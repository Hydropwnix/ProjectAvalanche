use ssx_assets::career::profile::made::{MadeItem, MadeTexture};
use ssx_assets::career::store::Roll;
use ssx_assets::career::store::made::{Base, Restock};
use ssx_assets::career::store::{Request, SLOT_ANY};
use ssx_content::ContentId;
use ssx_content::item::look::ItemLook;
use ssx_content::item::{ItemId, MAX_ITEMS};

use super::screen::{equipped, inventory, rebuild, show_rebuilt_lists};
use super::*;

#[derive(Clone, Debug)]
pub struct MadeOrder {
    pub id: ItemId,
    pub base: ContentId,
    pub base_key: u32,
    pub title: String,
    pub rarity: i64,
    pub level: Option<i64>,
    pub stats: Option<Vec<(i64, u8)>>,
    pub rider: u32,
    pub textures: Vec<MadeTexture>,
    pub look: Option<ItemLook>,
}

#[derive(Clone, Debug, Default)]
pub struct ItemChange {
    pub title: Option<String>,
    pub textures: Option<Vec<MadeTexture>>,
    pub look: Option<Option<ItemLook>>,
}

fn made_err(why: impl Into<String>) -> PackageError {
    PackageError::Made(why.into())
}

pub fn base_of(fe: &FrontEnd, key: u32) -> Result<Base, PackageError> {
    let rec = fe.career.items.iter().find(|i| i.key == key).ok_or(CareerError::UnknownItem(key))?;
    if !ssx_assets::career::profile::made::MADE_KINDS.contains(&rec.kind) {
        return Err(PackageError::NotABase { key, kind: rec.kind });
    }
    let d = |i: usize| rec.descriptions.get(i).copied().unwrap_or(0);
    Ok(Base { kind: rec.kind, slot: rec.slot, descriptions: [d(0), d(1)], rider: rec.rider })
}

pub fn create_item(fe: &mut FrontEnd, env: &mut FeEnv, o: MadeOrder, by: &str) -> Result<(), PackageError> {
    may_write(fe, by)?;
    if fe.profile.made.contains_key(&o.id) {
        return Err(made_err(format!("{} exists", o.id)));
    }
    if fe.profile.made.keys().filter(|i| i.package() == o.id.package()).count() >= MAX_ITEMS {
        return Err(made_err(format!("{} has {MAX_ITEMS} items in the profile", o.id.package())));
    }
    let base = base_of(fe, o.base_key)?;
    let mut inv = inventory(fe, env);
    let drop = drop_info(fe);
    let ctx = inv.store_context(&fe.career, &fe.profile, drop.as_ref());
    let level = o.level.unwrap_or(ctx.level);
    let roll = Roll { rarity: o.rarity, stats: o.stats.as_deref() };
    let rolled = inv.store.roll_made(&inv.data, &ctx, &base, level, roll, o.rider);
    fe.equipment.inv = Some(inv);
    let row = rolled.map_err(|e| made_err(e.to_string()))?;
    let made = MadeItem {
        base: o.base,
        title: o.title,
        row,
        textures: o.textures,
        look: o.look,
        equip_id: None,
        extra: Default::default(),
    };
    fe.profile.put_made(&o.id, made).map_err(made_err)?;
    fe.note(format!("package: made {} (the generator's row of kind {}, slot {})", o.id, base.kind, base.slot));
    wrote(fe, by);
    Ok(())
}

pub fn update_item(fe: &mut FrontEnd, id: &ItemId, change: ItemChange, by: &str) -> Result<(), PackageError> {
    may_write(fe, by)?;
    let mut m = fe.profile.made.get(id).cloned().ok_or_else(|| made_err(format!("{id}: no such item")))?;
    if let Some(t) = change.title {
        m.title = t;
    }
    if let Some(t) = change.textures {
        m.textures = t;
    }
    if let Some(l) = change.look {
        m.set_look(l);
    }
    fe.profile.put_made(id, m).map_err(made_err)?;
    wrote(fe, by);
    Ok(())
}

pub fn remove_item(fe: &mut FrontEnd, env: &mut FeEnv, id: &ItemId, by: &str) -> Result<bool, PackageError> {
    may_write(fe, by)?;
    let m = fe.profile.made.get(id).cloned().ok_or_else(|| made_err(format!("{id}: no such item")))?;
    let mut inv = inventory(fe, env);
    if let Some(e) = m.equip_id {
        fe.equipment.inv = Some(inv);
        if equipped(fe, m.row.kind, (e, 1)) {
            return Err(made_err(format!("{id} is equipped (its row {e:#010x})")));
        }
        inv = inventory(fe, env);
        inv.remove_generated(&mut fe.profile, usize::try_from(m.row.kind).unwrap_or(usize::MAX), e);
    }
    inv.store.withdraw_made(id);
    fe.equipment.inv = Some(inv);
    fe.profile.forget_made(id);
    rebuild(fe, env, m.row.kind);
    show_rebuilt_lists(fe, env, m.row.kind);
    fe.note(format!("package: removed the item {id}"));
    wrote(fe, by);
    Ok(m.equip_id.is_some())
}

pub fn offer_item(fe: &mut FrontEnd, env: &mut FeEnv, id: &ItemId, by: &str) -> Result<u32, PackageError> {
    may_write(fe, by)?;
    let m = fe.profile.made.get(id).cloned().ok_or_else(|| made_err(format!("{id}: no such item")))?;
    if m.equip_id.is_some() {
        return Err(made_err(format!("{id} is owned")));
    }
    let mut inv = inventory(fe, env);
    let now = (fe.time * 1000.0) as i64;
    let offered = inv.store.offer_made(&inv.data, id, &m.row, now);
    fe.equipment.inv = Some(inv);
    let stock = offered.map_err(|e| made_err(e.to_string()))?;
    rebuild(fe, env, m.row.kind);
    show_rebuilt_lists(fe, env, m.row.kind);
    wrote(fe, by);
    Ok(stock)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestockOrder {
    pub kind: usize,
    pub rarity: i64,
    pub level: Option<i64>,
    pub slot: Option<i64>,
    pub rider: u32,
    pub design: Option<Design>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Design {
    pub base_key: u32,
    pub stats: Option<Vec<(i64, u8)>>,
}

fn restock_of(fe: &FrontEnd, i: usize, r: &RestockOrder) -> Result<Restock, PackageError> {
    let at = |why: String| made_err(format!("requests[{}]: {why}", i + 1));
    let top = fe.rules.level_thresholds.len() as i64;
    if let Some(l) = r.level.filter(|l| !(0..top).contains(l)) {
        return Err(at(CareerError::LevelOutOfRange { level: l + 1, top }.to_string()));
    }
    let level = r.level.unwrap_or(-1);
    let Some(d) = &r.design else {
        let slot = r.slot.unwrap_or(SLOT_ANY);
        let req = Request { special: false, charlock: r.rider, level, min_rarity: r.rarity, slot };
        return Ok(Restock::Request { kind: r.kind, req });
    };
    let base = base_of(fe, d.base_key)?;
    if usize::try_from(base.kind) != Ok(r.kind) {
        return Err(at(format!("the base is of kind {}, the request of kind {}", base.kind, r.kind)));
    }
    if let Some(slot) = r.slot.filter(|&s| s != base.slot) {
        return Err(at(format!("the base's slot is {}, the request names slot {slot}", base.slot)));
    }
    Ok(Restock::Design { base, level, rarity: r.rarity, stats: d.stats.clone(), charlock: r.rider })
}

pub fn restock(fe: &mut FrontEnd, env: &mut FeEnv, requests: &[RestockOrder], by: &str) -> Result<i64, PackageError> {
    may_write(fe, by)?;
    let reqs = requests.iter().enumerate().map(|(i, r)| restock_of(fe, i, r)).collect::<Result<Vec<_>, _>>()?;
    let mut inv = inventory(fe, env);
    let drop = drop_info(fe);
    let ctx = inv.store_context(&fe.career, &fe.profile, drop.as_ref());
    let now = (fe.time * 1000.0) as i64;
    let failed = inv.store.restock(&inv.data, &ctx, &reqs, now);
    let failed = match failed {
        Ok(f) => f,
        Err(e) => {
            fe.equipment.inv = Some(inv);
            return Err(made_err(e.to_string()));
        }
    };
    let kinds: std::collections::BTreeSet<usize> = requests.iter().map(|r| r.kind).collect();
    let shown: Vec<String> = kinds
        .into_iter()
        .map(|k| {
            let offers = inv.store.offers(&inv.data, &ctx, k);
            let offers: Vec<String> = offers
                .iter()
                .map(|o| format!("{:#x} rarity {} level {} stats {:?}", o.id, o.rarity, o.level, o.stats))
                .collect();
            format!("kind {k}: {}", offers.join(", "))
        })
        .collect();
    fe.equipment.inv = Some(inv);
    let kinds = 0..inventory::KINDS as i64;
    for kind in kinds.clone() {
        rebuild(fe, env, kind);
    }
    show_rebuilt_lists(fe, env, kinds.end - 1);
    fe.note(format!(
        "package: restock, {} requests, {} made no item; shown {}",
        reqs.len(),
        failed.len(),
        shown.join("; ")
    ));
    wrote(fe, by);
    Ok((reqs.len() - failed.len()) as i64)
}

pub fn grant_made(fe: &mut FrontEnd, id: &ItemId, by: &str) -> Result<u32, PackageError> {
    may_write(fe, by)?;
    let kind = fe.profile.made.get(id).map(|m| m.row.kind).ok_or_else(|| made_err(format!("{id}: no such item")))?;
    let equip_id = fe.profile.grant_made(&fe.career, id).map_err(made_err)?;
    let mut inv = inv(fe);
    inv.mark_new(usize::try_from(kind).unwrap_or(usize::MAX), (equip_id, 1));
    fe.equipment.inv = Some(inv);
    fe.note(format!("package: granted {id} (row {equip_id})"));
    wrote(fe, by);
    Ok(equip_id)
}

pub fn made_reason(id: &ItemId, e: PackageError, name: KeyName) -> PackageError {
    use ssx_assets::career::profile::ops::CareerError;
    let why = match e {
        PackageError::Equipped(k) => format!("{id} is equipped (its row {k:#010x})"),
        PackageError::NotSellable(k) => format!("{id} cannot be sold (its row {k:#010x})"),
        PackageError::NotOffered(k) => format!("the store does not offer {id} now (its entry {k:#010x})"),
        PackageError::OtherRider { item, rider } => {
            format!(
                "{id} (its row {item:#010x}) is locked to the rider {}, not the equipped one",
                key_shown(name, rider)
            )
        }
        PackageError::Career(CareerError::AlreadyOwned(k)) => format!("{id} is owned already (its entry {k:#010x})"),
        PackageError::Career(CareerError::NotOwned(k)) => format!("{id} is not owned (its row {k:#010x})"),
        other => return other,
    };
    made_err(why)
}

pub fn made_ref(fe: &FrontEnd, id: &ItemId, offer: bool) -> Result<ItemRef, PackageError> {
    let m = fe.profile.made.get(id).ok_or_else(|| made_err(format!("{id}: no such item")))?;
    if offer {
        let store = fe.equipment.inv.as_ref().map(|i| &i.store);
        let stock =
            store.and_then(|s| s.made_offer(id)).filter(|&(k, s)| store.is_some_and(|st| st.offered[k].contains(&s)));
        return stock.map(|(_, key)| ItemRef { key, src: 1 }).ok_or_else(|| made_err(format!("{id} is not on offer")));
    }
    m.equip_id.map(|key| ItemRef { key, src: 1 }).ok_or_else(|| made_err(format!("{id} is not owned")))
}
