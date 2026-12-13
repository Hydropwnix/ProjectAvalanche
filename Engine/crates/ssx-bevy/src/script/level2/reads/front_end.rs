use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ssx_assets::career::profile::Profile;
use ssx_assets::content::GameContent;
use ssx_assets::content::characters::DiscRiders;
use ssx_content::item::generated::GeneratedId;
use ssx_content::live::view::GeneratedLook;
use ssx_content::{ContentId, Kind};
use ssx_script::host::game::reads::{
    EquipmentView, FrontEndView, ItemRecordView, ItemsView, LISTS, LoadoutView, MAX_LIST, STEPS, WornView,
};
use ssx_ui::game::GameUi;
use ssx_ui::game::fe::FrontEnd;
use ssx_ui::game::fe::equipment::List;
use ssx_ui::game::fe::inventory::{EMPTY, Inventory, KINDS, Record};
use ssx_ui::game::loc::Localization;

use super::super::profile::id_of;

type Entry = (u32, u8);

#[derive(Clone, Debug, PartialEq)]
struct EquipSeen {
    screen: u32,
    state: i32,
    category: i32,
    slot: i32,
    rider: u32,
    drop: u32,
    focus: Option<(List, usize)>,
}

impl EquipSeen {
    fn of(fe: &FrontEnd) -> Self {
        let e = &fe.equipment;
        EquipSeen {
            screen: fe.screen,
            state: e.state,
            category: e.category,
            slot: e.slot,
            rider: rider_of(fe),
            drop: e.drop,
            focus: e.focus,
        }
    }
}

fn rider_of(fe: &FrontEnd) -> u32 {
    fe.equipment.inv.as_ref().map_or(fe.equipment.rider, |i| i.rider)
}

fn lists_of(fe: &FrontEnd) -> [Vec<Entry>; 3] {
    let e = &fe.equipment;
    let of = |l: &[ssx_ui::game::fe::inventory::UiItem]| l.iter().map(|u| (u.key, u.src)).collect();
    [of(&e.list), of(&e.store), of(&e.inventory)]
}

#[derive(Clone, Debug, PartialEq)]
struct ItemsSeen {
    owned: Vec<u32>,
    generated: Vec<u32>,
    made: Vec<(ssx_content::item::ItemId, Option<u32>, String)>,
    riders: Vec<(u32, [Entry; 10])>,
    inventory: Option<InventorySeen>,
    lists: [Vec<Entry>; 3],
}

#[derive(Clone, Debug, PartialEq)]
struct InventorySeen {
    rider: u32,
    equipped: [Vec<Entry>; KINDS],
    offered: [Vec<u32>; KINDS],
    stock: [Vec<u32>; KINDS],
    last_bought: Option<(u32, u32)>,
}

fn saved(s: &ssx_assets::career::profile::RiderStats) -> [Entry; 10] {
    let mut out = [(0, ssx_assets::career::profile::SRC_NONE); 10];
    out[0] = s.last_suit;
    out[1] = s.last_board;
    out[2..6].copy_from_slice(&s.last_gear);
    out[6..10].copy_from_slice(&s.last_geotags);
    out
}

impl ItemsSeen {
    fn of(fe: &FrontEnd) -> Self {
        let p = &fe.profile;
        ItemsSeen {
            owned: p.owned_items.iter().copied().collect(),
            generated: p.generated.keys().copied().collect(),
            made: p.made.iter().map(|(id, m)| (id.clone(), m.equip_id, m.title.clone())).collect(),
            riders: p.riders.iter().map(|(&k, s)| (k, saved(s))).collect(),
            inventory: fe.equipment.inv.as_deref().map(|i| InventorySeen {
                rider: i.rider,
                equipped: i.equipped.clone(),
                offered: i.store.offered.clone(),
                stock: std::array::from_fn(|k| i.store.stock[k].iter().map(|o| o.id).collect()),
                last_bought: i.store.last_bought,
            }),
            lists: lists_of(fe),
        }
    }

    fn holds(&self, fe: &FrontEnd) -> bool {
        let p = &fe.profile;
        let e = &fe.equipment;
        let list = |mine: &Vec<Entry>, l: &[ssx_ui::game::fe::inventory::UiItem]| {
            mine.iter().copied().eq(l.iter().map(|u| (u.key, u.src)))
        };
        let inv = match (&self.inventory, e.inv.as_deref()) {
            (None, None) => true,
            (Some(s), Some(i)) => {
                s.rider == i.rider
                    && s.equipped == i.equipped
                    && s.offered == i.store.offered
                    && (0..KINDS).all(|k| s.stock[k].iter().copied().eq(i.store.stock[k].iter().map(|o| o.id)))
                    && s.last_bought == i.store.last_bought
            }
            _ => false,
        };
        inv && self.owned.iter().eq(p.owned_items.iter())
            && self.generated.iter().eq(p.generated.keys())
            && self.made.len() == p.made.len()
            && self.made.iter().zip(&p.made).all(|(s, (id, m))| s.0 == *id && s.1 == m.equip_id && s.2 == m.title)
            && self.riders.iter().copied().eq(p.riders.iter().map(|(&k, s)| (k, saved(s))))
            && list(&self.lists[0], &e.list)
            && list(&self.lists[1], &e.store)
            && list(&self.lists[2], &e.inventory)
    }
}

struct Namer<'a> {
    disc: &'a DiscRiders,
    added: &'a BTreeMap<u32, ContentId>,
    profile: &'a Profile,
    inv: Option<&'a Inventory>,
}

impl Namer<'_> {
    fn rider(&self, key: u32) -> Option<String> {
        id_of(Some(self.disc), self.added, &[Kind::Character], key).map(|id| id.to_string())
    }

    fn canonical(&self, (key, src): Entry) -> Entry {
        match self.inv.and_then(|i| i.store.last_bought) {
            Some((stock, equip_id)) if src == 1 && key == stock => (equip_id, 1),
            _ => (key, src),
        }
    }

    fn item(&self, e: Entry) -> Option<String> {
        let (key, src) = self.canonical(e);
        match src {
            0 => id_of(Some(self.disc), self.added, &[Kind::Gear, Kind::Board], key).map(|id| id.to_string()),
            1 => {
                if let Some((id, _)) = self.profile.made_of_row(key) {
                    return Some(id.to_string());
                }
                let offer = self.inv.and_then(|i| i.store.stock.iter().flatten().find(|o| o.id == key));
                Some(match offer.and_then(|o| o.made.as_ref()) {
                    Some(id) => id.to_string(),
                    None => GeneratedId(key).to_string(),
                })
            }
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct FrontEndRead {
    view: Option<Arc<FrontEndView>>,
    equip: Option<EquipSeen>,
    items: Option<ItemsSeen>,
}

impl FrontEndRead {
    pub(super) fn view(&self) -> Option<Arc<FrontEndView>> {
        self.view.clone()
    }

    pub(super) fn observe(&mut self, ui: &mut GameUi, disc: Option<&DiscRiders>, content: &Arc<GameContent>) {
        let (Some(fe), Some(disc)) = (ui.fe.as_ref(), disc) else {
            *self = FrontEndRead::default();
            return;
        };
        let items_hold = self.items.as_ref().is_some_and(|s| s.holds(fe));
        let equip_holds = self.equip.as_ref().is_some_and(|s| *s == EquipSeen::of(fe));
        if items_hold && equip_holds && self.view.is_some() {
            return;
        }
        let added = content.added_by_key();
        let inv = fe.equipment.inv.as_deref();
        let namer = Namer { disc, added: &added, profile: &fe.profile, inv };
        let items = match (&self.view, items_hold) {
            (Some(v), true) => v.items.clone(),
            _ => Arc::new(items_view(fe, &namer, &mut ui.loc)),
        };
        let equipment = equipment_view(fe, &namer);
        self.view = Some(Arc::new(FrontEndView { equipment, items }));
        self.equip = Some(EquipSeen::of(fe));
        self.items = Some(ItemsSeen::of(fe));
    }
}

fn equipment_view(fe: &FrontEnd, n: &Namer) -> Option<EquipmentView> {
    let e = &fe.equipment;
    use ssx_ui::game::fe::screens::id;
    if ![id::EQUIPMENT, id::EQUIPMENT_INVENTORY].contains(&fe.screen) {
        return None;
    }
    let step = usize::try_from(e.state).ok().and_then(|s| s.checked_sub(1)).and_then(|s| STEPS.get(s))?;
    let riders = e.category == 0;
    let ids = |l: &[ssx_ui::game::fe::inventory::UiItem], riders: bool| -> Vec<String> {
        let name = |u: &ssx_ui::game::fe::inventory::UiItem| {
            if riders { n.rider(u.key) } else { n.item((u.key, u.src)) }.unwrap_or_default()
        };
        l.iter().take(MAX_LIST).map(name).collect()
    };
    let (items, store, inventory) = (ids(&e.list, riders), ids(&e.store, false), ids(&e.inventory, false));
    let focus = e.focus.and_then(|(l, i)| {
        let (list, shown) = match l {
            List::Items => (LISTS[0], &items),
            List::Store => (LISTS[1], &store),
            List::Inventory => (LISTS[2], &inventory),
        };
        Some((list, i + 1, shown.get(i)?.clone()))
    });
    let event = fe.career.event(e.drop).and_then(|ev| {
        let id = ssx_assets::content::data::events::event_id(&ev.name)?;
        let drop = ContentId::new(id.namespace(), Kind::Drop, id.path()).ok()?;
        let t = u32::try_from(ev.event_type).ok().and_then(ssx_physics::event::EventType::from_raw);
        let mode = crate::script::snapshot::mode_name(t);
        Some(ssx_script::host::game::reads::EventView { id: id.to_string(), drop: drop.to_string(), mode })
    });
    Some(EquipmentView {
        step,
        rider: n.rider(rider_of(fe)),
        kind: (1..=KINDS as i32).contains(&e.category).then(|| i64::from(e.category - 1)),
        slot: i64::from(e.slot),
        items,
        store,
        inventory,
        focus,
        event,
    })
}

fn holds_nothing(kind: usize, (key, src): Entry) -> bool {
    src == ssx_assets::career::profile::SRC_NONE
        || src == 0 && EMPTY.get(kind).is_some_and(|e| key == ssx_formats::attrib::fnv1(e.as_bytes()))
}

fn worn(n: &Namer, slots: impl Iterator<Item = (usize, usize, Entry)>) -> Vec<WornView> {
    slots
        .filter(|&(k, _, e)| !holds_nothing(k, e))
        .filter_map(|(k, s, e)| Some(WornView { kind: k as i64, slot: s as i64, id: n.item(e)? }))
        .collect()
}

fn items_view(fe: &FrontEnd, n: &Namer, loc: &mut Localization) -> ItemsView {
    let Some(inv) = n.inv else { return ItemsView::default() };
    let p = &fe.profile;
    let mut loadouts = Vec::new();
    let equipped =
        inv.equipped.iter().enumerate().flat_map(|(k, l)| l.iter().enumerate().map(move |(s, &e)| (k, s, e)));
    if let Some(rider) = n.rider(inv.rider) {
        loadouts.push(LoadoutView { rider, worn: worn(n, equipped) });
    }
    for (&key, stats) in p.riders.iter().filter(|(k, _)| **k != inv.rider) {
        let Some(rider) = n.rider(key) else { continue };
        let place = |i: usize| match i {
            0 => (0, 0),
            1 => (1, 0),
            2..=5 => (2, i - 2),
            _ => (4, i - 6),
        };
        let slots = saved(stats).into_iter().enumerate().map(|(i, e)| (place(i).0, place(i).1, e));
        loadouts.push(LoadoutView { rider, worn: worn(n, slots) });
        if loadouts.len() == MAX_LIST {
            break;
        }
    }
    let mut entries: BTreeSet<Entry> = BTreeSet::new();
    entries.extend(p.owned_items.iter().map(|&k| (k, 0)));
    entries.extend(p.generated.keys().map(|&k| (k, 1)));
    entries.extend(inv.equipped.iter().flatten().copied());
    entries.extend(inv.store.offered.iter().flatten().map(|&k| (k, 1)));
    let e = &fe.equipment;
    let listed = |l: &[ssx_ui::game::fe::inventory::UiItem]| l.iter().map(|u| (u.key, u.src)).collect::<Vec<_>>();
    if e.category != 0 {
        entries.extend(listed(&e.list));
    }
    entries.extend(listed(&e.store));
    entries.extend(listed(&e.inventory));
    let worn_now: BTreeSet<Entry> = inv.equipped.iter().flatten().map(|&x| n.canonical(x)).collect();
    let store_page: BTreeSet<Entry> = e.store.iter().map(|u| (u.key, u.src)).collect();
    let mut records = BTreeMap::new();
    let mut offers = Vec::new();
    for entry in entries.into_iter().map(|x| n.canonical(x)).collect::<BTreeSet<_>>() {
        if records.len() == MAX_LIST {
            break;
        }
        let (k, src) = entry;
        if (0..KINDS).any(|kind| holds_nothing(kind, entry)) {
            continue;
        }
        let (Some(id), Some(rec)) = (n.item(entry), inv.record(&fe.career, p, loc, k, src)) else { continue };
        let stocked = src == 1 && GeneratedId(k).is_stock();
        let offered = if src == 1 { stocked } else { !rec.owned && store_page.contains(&entry) };
        if stocked
            && p.made_of_row(k).is_none()
            && inv.store.stock.iter().flatten().any(|o| o.id == k && o.made.is_none())
        {
            offers.push(GeneratedLook {
                id: GeneratedId(k),
                kind: rec.kind,
                slot: rec.slot,
                rider: rec.rider,
                descriptions: rec.descriptions,
            });
        }
        records.insert(id, record_view(n, &rec, worn_now.contains(&entry), offered));
    }
    ItemsView { loadouts, records, offers }
}

fn record_view(n: &Namer, r: &Record, equipped: bool, offered: bool) -> ItemRecordView {
    ItemRecordView {
        title: r.name.clone(),
        kind: r.kind,
        slot: r.slot,
        level: r.level.saturating_add(1).clamp(1, 16),
        rarity: r.rarity.clamp(0, 4),
        cost: r.cost.clamp(0, i64::from(i32::MAX)),
        stats: r.stats.iter().copied().filter(|&(s, _)| s >= 0).collect(),
        rider: (r.rider != 0).then(|| n.rider(r.rider)).flatten(),
        owned: r.owned,
        equipped,
        offered,
    }
}
