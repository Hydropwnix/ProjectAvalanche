use mlua::Lua;
use ssx_content::item::ItemId;
use ssx_content::item::generated::GeneratedId;
use ssx_content::{ContentId, Kind};

use super::{ApiError, Args, Ctx, Need, Param, Ret, Sides, Spec, Ty};
use crate::host::game::reads::{EquipmentView, ItemRecordView, LISTS, LoadoutView, MAX_KIND, MAX_LIST, STEPS};
use crate::host::game::{record, text};
use crate::value::NetValue;

const fn spec(name: &'static str, params: &'static [Param], returns: &'static [Ty], call: super::Imp) -> Spec {
    Spec { name, sides: Sides::Client, api: 2, params, rest: None, returns, needs: Need::Player, call }
}

const ID: Ty = Ty::Str { max: 256 };
const IDS: Ty = Ty::List(&ID);
const KIND: Ty = Ty::Int { min: 0, max: MAX_KIND };
const SLOT: Ty = Ty::Int { min: -1, max: 15 };
const INDEX: Ty = Ty::Int { min: 1, max: MAX_LIST as i64 };

pub static SPECS: &[Spec] = &[
    spec("equipment.getState", &[], &[Ty::Opt(&Ty::Record("EquipmentState"))], get_state),
    spec("equipment.getLoadouts", &[], &[Ty::List(&Ty::Record("Loadout"))], get_loadouts),
    spec("equipment.getItem", &[Param { name: "id", ty: ID }], &[Ty::Opt(&Ty::Record("ItemRecord"))], get_item),
];

pub const RECORDS: &[(&str, &[(&str, Ty)])] = &[
    (
        "EquipmentState",
        &[
            ("step", Ty::Enum(STEPS)),
            ("rider", Ty::Opt(&ID)),
            ("kind", Ty::Opt(&KIND)),
            ("slot", SLOT),
            ("items", IDS),
            ("store", IDS),
            ("inventory", IDS),
            ("focus", Ty::Opt(&Ty::Record("EquipmentFocus"))),
            ("event", Ty::Opt(&Ty::Record("EquipmentEvent"))),
        ],
    ),
    ("EquipmentFocus", &[("list", Ty::Enum(LISTS)), ("index", INDEX), ("id", ID)]),
    ("EquipmentEvent", &[("id", ID), ("drop", ID), ("mode", Ty::Str { max: 32 })]),
    ("Loadout", &[("rider", ID), ("worn", Ty::List(&Ty::Record("WornItem")))]),
    ("WornItem", &[("kind", KIND), ("slot", SLOT), ("id", ID)]),
    (
        "ItemRecord",
        &[
            ("id", ID),
            ("title", Ty::Str { max: ssx_content::item::MAX_TITLE_BYTES }),
            ("kind", KIND),
            ("slot", SLOT),
            ("level", Ty::Int { min: 1, max: 16 }),
            ("rarity", Ty::Int { min: 0, max: 4 }),
            ("cost", Ty::Int { min: 0, max: i32::MAX as i64 }),
            ("stats", Ty::List(&Ty::Record("ItemStat"))),
            ("rider", Ty::Opt(&ID)),
            ("owned", Ty::Bool),
            ("equipped", Ty::Bool),
            ("offered", Ty::Bool),
        ],
    ),
];

fn front_end(ctx: &Ctx) -> Result<Option<std::sync::Arc<crate::host::game::reads::FrontEndView>>, ApiError> {
    let host = ctx.host()?;
    let mut w = host.lock();
    w.game.reads.take(&ctx.package, false)?;
    Ok(w.game.frame.front_end.clone())
}

fn list<'a>(items: impl Iterator<Item = &'a String>) -> NetValue {
    let v = items.take(MAX_LIST).enumerate().map(|(i, s)| (NetValue::Number((i + 1) as f64), text(s)));
    NetValue::Table(v.collect())
}

fn num(n: f64) -> Option<NetValue> {
    Some(NetValue::Number(n))
}

fn state(e: &EquipmentView) -> NetValue {
    let focus = e
        .focus
        .as_ref()
        .map(|(l, i, id)| record(vec![("list", Some(text(l))), ("index", num(*i as f64)), ("id", Some(text(id)))]));
    let event = e
        .event
        .as_ref()
        .map(|v| record(vec![("id", Some(text(&v.id))), ("drop", Some(text(&v.drop))), ("mode", Some(text(v.mode)))]));
    record(vec![
        ("step", Some(text(e.step))),
        ("rider", e.rider.as_deref().map(text)),
        ("kind", e.kind.map(|k| NetValue::Number(k as f64))),
        ("slot", num(e.slot as f64)),
        ("items", Some(list(e.items.iter()))),
        ("store", Some(list(e.store.iter()))),
        ("inventory", Some(list(e.inventory.iter()))),
        ("focus", focus),
        ("event", event),
    ])
}

fn get_state(ctx: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    let fe = front_end(ctx)?;
    Ok(vec![fe.as_deref().and_then(|f| f.equipment.as_ref()).map_or(Ret::Nil, |e| Ret::Value(state(e)))])
}

fn loadout(l: &LoadoutView) -> NetValue {
    let worn = l.worn.iter().enumerate().map(|(i, w)| {
        let v = record(vec![("kind", num(w.kind as f64)), ("slot", num(w.slot as f64)), ("id", Some(text(&w.id)))]);
        (NetValue::Number((i + 1) as f64), v)
    });
    record(vec![("rider", Some(text(&l.rider))), ("worn", Some(NetValue::Table(worn.collect())))])
}

fn get_loadouts(ctx: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    let fe = front_end(ctx)?;
    let all = fe.as_deref().map_or(&[][..], |f| f.items.loadouts.as_slice());
    let v = all.iter().take(MAX_LIST).enumerate().map(|(i, l)| (NetValue::Number((i + 1) as f64), loadout(l)));
    Ok(vec![Ret::Value(NetValue::Table(v.collect()))])
}

pub(crate) fn item_text(s: &str) -> Result<String, String> {
    if GeneratedId::is_generated_text(s) {
        return GeneratedId::parse(s).map(|g| g.to_string()).map_err(|e| format!("{s:?}: {e}"));
    }
    if ItemId::is_item_text(s) {
        return ItemId::parse(s).map(|i| i.to_string()).map_err(|e| format!("{s:?}: {e}"));
    }
    let id = s.parse::<ContentId>().map_err(|e| format!("{s:?}: {e}"))?;
    if !matches!(id.kind(), Kind::Gear | Kind::Board) {
        return Err(format!("{id} is not an item (gear, board) id"));
    }
    Ok(id.to_string())
}

fn item_record(id: &str, r: &ItemRecordView) -> NetValue {
    let stats = r.stats.iter().enumerate().map(|(i, &(s, v))| {
        let stat = record(vec![("stat", num(s as f64)), ("value", num(f64::from(v)))]);
        (NetValue::Number((i + 1) as f64), stat)
    });
    record(vec![
        ("id", Some(text(id))),
        ("title", Some(text(&r.title))),
        ("kind", num(r.kind as f64)),
        ("slot", num(r.slot as f64)),
        ("level", num(r.level as f64)),
        ("rarity", num(r.rarity as f64)),
        ("cost", num(r.cost as f64)),
        ("stats", Some(NetValue::Table(stats.collect()))),
        ("rider", r.rider.as_deref().map(text)),
        ("owned", Some(NetValue::Bool(r.owned))),
        ("equipped", Some(NetValue::Bool(r.equipped))),
        ("offered", Some(NetValue::Bool(r.offered))),
    ])
}

fn get_item(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let s = a.str(0).ok_or("no id")?;
    let id = item_text(s).map_err(ApiError::Refused)?;
    let fe = front_end(ctx)?;
    let found = fe.as_deref().and_then(|f| f.items.records.get(&id));
    Ok(vec![found.map_or(Ret::Nil, |r| Ret::Value(item_record(&id, r)))])
}
