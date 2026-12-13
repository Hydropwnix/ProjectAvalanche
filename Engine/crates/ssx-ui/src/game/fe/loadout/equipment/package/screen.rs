use ssx_formats::attrib::fnv1;

use super::*;
use crate::game::fe::inventory::RIDER;

pub(super) fn inventory(fe: &mut FrontEnd, env: &mut FeEnv) -> Box<Inventory> {
    let store = &fe.equipment.inv.as_ref().map(|i| &i.store);
    let never = store.is_none_or(|s| s.stock.iter().all(Vec::is_empty) && s.offered.iter().all(Vec::is_empty));
    let mut stocked = if never { super::super::refresh_inventory(fe) } else { inv(fe) };
    write_boosts(&mut stocked, env.values);
    stocked
}

pub(super) fn equipped(fe: &FrontEnd, kind: i64, item: (u32, u8)) -> bool {
    let lists = fe.equipment.inv.as_ref().map(|i| &i.equipped);
    usize::try_from(kind).ok().and_then(|k| lists.and_then(|l| l.get(k))).is_some_and(|l| l.contains(&item))
}

pub(super) fn rebuild(fe: &mut FrontEnd, env: &mut FeEnv, kind: i64) {
    let mut inv = inv(fe);
    inv.now_ms = (fe.time * 1000.0) as i64;
    let drop = drop_info(fe);
    let ctx = inv.store_context(&fe.career, &fe.profile, drop.as_ref());
    inv.build_lists(&fe.career, &fe.profile, env.loc, drop.as_ref(), &ctx, kind);
    env.values.set_int(0x64, inv.inventory_size);
    fe.equipment.inv = Some(inv);
}

// PORT(choice): a package's write that built the lists again (`built`: the kind the inventory's lists were built for
// last) while the equipment screen shows a page builds the page's kind again unless it was that one (0x82494D40 with
// `param_3` 0, as the category's open 0x82494F90 does) and publishes the page's lists as the refresh after a purchase
// does: `EquipmentRefreshStore` → 0x825FDC78 → `dp_equipment_items` 0x825F9480 and `dp_store_items` 0x825F9520 (the
// cells take the new entries in place); the rider list `dp_playable_characters` as the level purchase 0x825F9928 does,
// the inventory's window `dp_inventory_items` 0x825F95C0 as its request does. On the console the stock changes only
// at the sign-in (0x82396B58), the screen's loadout refresh at its activate (0x82495230) and a rider's equip from the
// rider list (0x82496B50 kind 5): the store's update 0x82495108 has no other caller, so it never changes under an
// open category; a page's lists change under it only by the player's purchase or sale, whose refresh the movie asks
// for (`PurchaseGearComplete`, 550 ms after the purchase). The console has no package writes.
pub(super) fn show_rebuilt_lists(fe: &mut FrontEnd, env: &mut FeEnv, built: i64) {
    if ![screens::id::EQUIPMENT, screens::id::EQUIPMENT_INVENTORY].contains(&fe.screen) {
        return;
    }
    let lists: &[&str] = match fe.equipment.state {
        state::INVENTORY => &["dp_inventory_items"],
        state::RIDER => &["dp_playable_characters"],
        state::GEAR | state::READY | state::READY_CATEGORY => &["dp_equipment_items", "dp_store_items"],
        _ => return,
    };
    let kind = kind_of(fe.equipment.category);
    if kind != built {
        rebuild(fe, env, kind);
    }
    for dp in lists {
        publish_list(fe, dp);
    }
    fe.note(format!("package: the open page's lists (kind {kind}) published again: {}", lists.join(", ")));
}

fn rider_available(fe: &FrontEnd, rider: u32) -> Result<(), PackageError> {
    let inv = fe.equipment.inv.as_ref();
    let catalog = inv.map(|i| &i.catalog);
    match catalog.and_then(|c| c.entries.get(&rider)).filter(|e| e.kind == RIDER) {
        None => Err(CareerError::UnknownRider(rider).into()),
        Some(e) if !fe.profile.offered(rider, e) => Err(PackageError::RiderNotOffered(rider)),
        Some(_) => Ok(()),
    }
}

// PORT(choice): a package cannot remove an item of the loadout (its kind's slots); the game's silent removal
// (0x824988F8 with silent 1, only the online geotag manager's 0x82448740 calls it) leaves the loadout as it is, and the
// screen never sells a worn item (`isSellable` clear). The console has no package writes.
pub fn remove(fe: &mut FrontEnd, item: ItemRef, by: &str) -> Result<i64, PackageError> {
    may_write(fe, by)?;
    let kind = fe.profile.owned_item_kind(&fe.career, item)?;
    if equipped(fe, kind, (item.key, item.src)) {
        return Err(PackageError::Equipped(item.key));
    }
    if item.src == 1 {
        let mut inv = inv(fe);
        inv.remove_generated(&mut fe.profile, usize::try_from(kind).unwrap_or(usize::MAX), item.key);
        fe.equipment.inv = Some(inv);
    } else {
        fe.profile.package_remove(&fe.career, item)?;
    }
    fe.note(format!("package: removed {:#010x}/{} (0x824988F8, silent)", item.key, item.src));
    wrote(fe, by);
    Ok(kind)
}

pub fn buy(fe: &mut FrontEnd, env: &mut FeEnv, item: ItemRef, by: &str) -> Result<i64, PackageError> {
    may_write(fe, by)?;
    let inv = inventory(fe, env);
    let found = match item.src {
        1 => {
            let drop = drop_info(fe);
            let ctx = inv.store_context(&fe.career, &fe.profile, drop.as_ref());
            (0..inventory::KINDS)
                .find_map(|k| inv.store.offers(&inv.data, &ctx, k).into_iter().find(|o| o.id == item.key))
                .map(|o| (o.kind, o.cost))
        }
        0 => inv.catalog.entries.get(&item.key).filter(|e| fe.profile.offered(item.key, e)).map(|e| (e.kind, e.cost)),
        _ => None,
    };
    fe.equipment.inv = Some(inv);
    let (kind, cost) = found.ok_or(PackageError::NotOffered(item.key))?;
    if item.src == 0 && fe.profile.owned_items.contains(&item.key) {
        return Err(CareerError::AlreadyOwned(item.key).into());
    }
    if !ssx_assets::career::switches::current().affords(cost, fe.profile.credits()) {
        return Err(PackageError::NotEnoughCredits { cost, credits: fe.profile.credits() });
    }
    let size = Inventory::inventory_size(&fe.career, &fe.profile);
    if kind != RIDER && size >= INVENTORY_LIMIT {
        return Err(PackageError::InventoryFull { size });
    }
    let price = super::super::purchase_entry(fe, env, kind, (item.key, item.src), cost).map_err(|e| match e {
        PurchaseError::NotEnoughCredits { cost, credits } => PackageError::NotEnoughCredits { cost, credits },
        PurchaseError::AlreadyOwned => CareerError::AlreadyOwned(item.key).into(),
        PurchaseError::Unknown => PackageError::NotOffered(item.key),
    })?;
    show_rebuilt_lists(fe, env, kind);
    wrote(fe, by);
    Ok(price)
}

pub fn buy_level(fe: &mut FrontEnd, env: &mut FeEnv, rider: u32, by: &str) -> Result<i64, PackageError> {
    may_write(fe, by)?;
    let rider = if rider == 0 { fe.profile.last_rider().unwrap_or(0) } else { rider };
    fe.equipment.inv = Some(inventory(fe, env));
    rider_available(fe, rider)?;
    let stats = fe.profile.riders.get(&rider).cloned().unwrap_or_default();
    let (level, price) =
        ssx_assets::career::profile::level_purchase(&fe.rules, &stats).ok_or(PackageError::NoLevelToBuy(rider))?;
    if !ssx_assets::career::switches::current().affords(price, fe.profile.credits()) {
        return Err(PackageError::NotEnoughCredits { cost: price, credits: fe.profile.credits() });
    }
    super::super::rider_purchase_level(fe, env, rider, level);
    show_rebuilt_lists(fe, env, RIDER);
    wrote(fe, by);
    Ok(price)
}

pub fn sell(fe: &mut FrontEnd, env: &mut FeEnv, item: ItemRef, by: &str) -> Result<i64, PackageError> {
    may_write(fe, by)?;
    let kind = fe.profile.owned_item_kind(&fe.career, item)?;
    fe.equipment.inv = Some(inventory(fe, env));
    if equipped(fe, kind, (item.key, item.src)) {
        return Err(PackageError::Equipped(item.key));
    }
    let cost = match item.src {
        1 => fe.profile.generated.get(&item.key).map_or(0, |g| g.cost),
        _ => fe.career.items.iter().find(|i| i.key == item.key).map_or(0, |i| i.cost),
    };
    if cost <= 0 {
        return Err(PackageError::NotSellable(item.key));
    }
    let price = super::super::sell_entry(fe, env, (item.key, item.src)).ok_or(CareerError::NotOwned(item.key))?;
    rebuild(fe, env, kind);
    show_rebuilt_lists(fe, env, kind);
    wrote(fe, by);
    Ok(price)
}

pub fn equip(fe: &mut FrontEnd, env: &mut FeEnv, item: ItemRef, slot: i64, by: &str) -> Result<(), PackageError> {
    may_write(fe, by)?;
    fe.equipment.inv = Some(inventory(fe, env));
    let empty = (0..inventory::KINDS).find(|&k| item.src == 0 && item.key == fnv1(inventory::EMPTY[k].as_bytes()));
    let kind = match empty {
        Some(k) => k as i64,
        None if item.src == 0 && fe.career.riders.iter().any(|r| r.key == item.key) => RIDER,
        None => fe.profile.owned_item_kind(&fe.career, item)?,
    };
    if item.src == 1 {
        let rider = fe.equipment.inv.as_ref().map_or(0, |i| i.rider);
        let lock = fe.profile.generated.get(&item.key).map_or(0, |g| g.charlock);
        if lock != 0 && lock != rider {
            return Err(PackageError::OtherRider { item: item.key, rider: lock });
        }
    }
    if kind == RIDER {
        rider_available(fe, item.key)?;
        if slot != 0 {
            return Err(PackageError::NoSlot { kind, slot });
        }
    } else {
        let slots = fe.equipment.inv.as_ref().and_then(|i| i.category_slots.get(kind as usize).copied()).unwrap_or(0);
        if !(0..slots).contains(&slot) {
            return Err(PackageError::NoSlot { kind, slot });
        }
    }
    super::super::equip_in(fe, env, kind, (item.key, item.src), i32::try_from(slot).unwrap_or(0));
    wrote(fe, by);
    Ok(())
}
