use mlua::{Lua, Value};
use ssx_content::item::{MAX_NAME, MAX_TEXTURES, MAX_TITLE_BYTES, TextureParam};
use ssx_content::{ContentId, Kind};

use super::{ApiError, Arg, Args, Ctx, NameKind, Need, Param, Ret, Sides, Spec, Ty, check_one};
use crate::host::game::career::CareerOp;
use crate::host::game::items::{
    ItemSpec, ItemUpdate, LookSpec, MAX_STATS, MadeView, MaskSpec, RESTOCK_KINDS, RESTOCK_PER_KIND, RestockRequest,
    TextureSpec, base_id, image_ref, own_item, restock_ok, stats_ok, textures_ok,
};
use crate::host::game::{record, text};
use crate::value::NetValue;

const fn spec(
    name: &'static str,
    needs: Need,
    params: &'static [Param],
    returns: &'static [Ty],
    call: super::Imp,
) -> Spec {
    Spec { name, sides: Sides::Client, api: 2, params, rest: None, returns, needs, call }
}

const fn p(name: &'static str, ty: Ty) -> Param {
    Param { name, ty }
}

const ID: Ty = Ty::Name(NameKind::ContentId);
const ITEM: Ty = Ty::Str { max: 256 };
const TITLE: Ty = Ty::Str { max: MAX_TITLE_BYTES };
const RARITY: Ty = Ty::Int { min: 0, max: 4 };
const LEVEL: Ty = Ty::Int { min: 1, max: 15 };
const SLOT: Ty = Ty::Int { min: 0, max: 14 };
const REASON: Ty = Ty::Str { max: crate::host::game::career::MAX_REASON };
const QUEUED: &[Ty] = &[Ty::Opt(&Ty::Int { min: 1, max: 1 << 53 }), Ty::Opt(&REASON)];
const COST: Ty = Ty::Int { min: 0, max: i32::MAX as i64 };

pub static SPECS: &[Spec] = &[
    spec("items.create", Need::Career, &[p("item", Ty::Record("ItemSpec"))], QUEUED, create),
    spec("items.update", Need::Career, &[p("change", Ty::Record("ItemUpdate"))], QUEUED, update),
    spec("items.remove", Need::Career, &[p("id", ITEM)], QUEUED, remove),
    spec("items.offer", Need::Career, &[p("id", ITEM)], QUEUED, offer),
    spec("items.restock", Need::Career, &[p("requests", Ty::Value)], QUEUED, restock),
    spec("items.list", Need::Career, &[], &[Ty::List(&Ty::Record("ItemInfo"))], list),
];

pub const RECORDS: &[(&str, &[(&str, Ty)])] = &[
    (
        "ItemSpec",
        &[
            ("name", Ty::Str { max: MAX_NAME }),
            ("base", ID),
            ("title", TITLE),
            ("rarity", RARITY),
            ("level", Ty::Opt(&LEVEL)),
            ("stats", Ty::Opt(&Ty::Value)),
            ("rider", Ty::Opt(&ID)),
            ("textures", Ty::Opt(&Ty::Value)),
            ("look", Ty::Opt(&Ty::Value)),
        ],
    ),
    (
        "ItemUpdate",
        &[("id", ITEM), ("title", Ty::Opt(&TITLE)), ("textures", Ty::Opt(&Ty::Value)), ("look", Ty::Opt(&Ty::Value))],
    ),
    (
        "ItemTexture",
        &[
            ("material", Ty::Str { max: 64 }),
            ("param", Ty::Enum(&TextureParam::NAMES)),
            ("image", Ty::Str { max: 256 }),
        ],
    ),
    ("ItemStat", &[("stat", Ty::Int { min: 0, max: 36 }), ("value", Ty::Int { min: 1, max: 255 })]),
    (
        "RestockRequest",
        &[
            ("kind", Ty::Int { min: 0, max: RESTOCK_KINDS - 1 }),
            ("rarity", Ty::Opt(&RARITY)),
            ("level", Ty::Opt(&LEVEL)),
            ("slot", Ty::Opt(&SLOT)),
            ("rider", Ty::Opt(&ID)),
            ("base", Ty::Opt(&ID)),
            ("stats", Ty::Opt(&Ty::Value)),
        ],
    ),
    (
        "ItemInfo",
        &[
            ("id", ITEM),
            ("title", TITLE),
            ("base", ID),
            ("kind", Ty::Int { min: 0, max: 2 }),
            ("slot", Ty::Int { min: -1, max: 15 }),
            ("level", LEVEL),
            ("rarity", RARITY),
            ("cost", COST),
            ("stats", Ty::List(&Ty::Record("ItemStat"))),
            ("rider", Ty::Opt(&ID)),
            ("owned", Ty::Bool),
            ("equipped", Ty::Bool),
            ("offered", Ty::Bool),
        ],
    ),
];

fn refused(reason: String) -> Result<Vec<Ret>, ApiError> {
    Ok(vec![Ret::Nil, Ret::Str(crate::env::cap(&reason, crate::host::game::career::MAX_REASON))])
}

fn fields(a: &Args, i: usize) -> &[(&'static str, Arg)] {
    match a.fixed.get(i) {
        Some(Arg::Record(f)) => f,
        _ => &[],
    }
}

fn field<'a>(f: &'a [(&'static str, Arg)], name: &str) -> Option<&'a Arg> {
    f.iter().find(|(k, _)| *k == name).map(|(_, a)| a)
}

fn field_str<'a>(f: &'a [(&'static str, Arg)], name: &str) -> Option<&'a str> {
    match field(f, name) {
        Some(Arg::Str(s)) => Some(s),
        _ => None,
    }
}

fn field_int(f: &[(&'static str, Arg)], name: &str) -> Option<i64> {
    match field(f, name) {
        Some(Arg::Int(n)) => Some(*n),
        _ => None,
    }
}

fn records(
    v: Option<&Arg>,
    what: &str,
    record: &'static str,
    max: usize,
) -> Result<Vec<Vec<(&'static str, Arg)>>, String> {
    let t = match v {
        None | Some(Arg::Nil) => return Ok(Vec::new()),
        Some(Arg::Value(Value::Table(t))) if t.metatable().is_none() => t,
        Some(_) => return Err(format!("{what}: a list of {record} expected")),
    };
    let n = t.raw_len();
    let mut keys = 0usize;
    for pair in t.clone().pairs::<Value, Value>() {
        pair.map_err(|e| format!("{what}: {e}"))?;
        keys += 1;
        if keys > n || keys > max {
            return Err(format!("{what}: a list of at most {max} {record} expected"));
        }
    }
    let mut out = Vec::with_capacity(n);
    for k in 1..=n {
        let v = t.raw_get::<Value>(k).map_err(|e| format!("{what}[{k}]: {e}"))?;
        match check_one(&Ty::Record(record), v).map_err(|e| format!("{what}[{k}]: {e}"))? {
            Arg::Record(f) => out.push(f),
            _ => return Err(format!("{what}[{k}]: a {record} expected")),
        }
    }
    Ok(out)
}

fn textures(ctx: &Ctx, v: Option<&Arg>) -> Result<Vec<TextureSpec>, String> {
    let mut out = Vec::new();
    for (i, t) in records(v, "textures", "ItemTexture", MAX_TEXTURES)?.iter().enumerate() {
        let missing = |k: &str| format!("textures[{}]: no {k}", i + 1);
        let material = field_str(t, "material").ok_or_else(|| missing("material"))?.to_string();
        let param = field_str(t, "param").and_then(TextureParam::from_name).ok_or_else(|| missing("param"))?;
        let image = image_ref(&ctx.package, field_str(t, "image").ok_or_else(|| missing("image"))?)
            .map_err(|e| format!("textures[{}]: {e}", i + 1))?;
        out.push(TextureSpec { material, param, image });
    }
    textures_ok(&out)?;
    Ok(out)
}

fn look_spec(ctx: &Ctx, v: Option<&Arg>) -> Result<Option<Option<LookSpec>>, String> {
    use super::look::{fields, list, string, values_of};
    let v = match v {
        None | Some(Arg::Nil) => return Ok(None),
        Some(Arg::Value(v)) => v,
        Some(_) => return Err("look: a table expected".into()),
    };
    let value = crate::value::from_lua(v, &super::look::LOOK_LIMITS).map_err(|e| format!("look: {e}"))?;
    let f = fields(&value, "look", &["hook", "masks", "parts", "colour", "finish", "glow"])?;
    let values = values_of(&f)?;
    let mut masks = Vec::new();
    if let Some(l) = f.get("masks") {
        for (i, m) in list(l, "look.masks", ssx_content::shader::look::MAX_MASKS)?.into_iter().enumerate() {
            let at = format!("look.masks[{}]", i + 1);
            let mf = fields(m, &at, &["material", "image"])?;
            let get = |k: &str| {
                let v = mf.get(k).ok_or_else(|| format!("{at}.{k}: a text expected"))?;
                string(v, &format!("{at}.{k}"))
            };
            let material = get("material")?.into_owned();
            let image = image_ref(&ctx.package, &get("image")?).map_err(|e| format!("{at}.image: {e}"))?;
            masks.push(MaskSpec { material, image });
        }
    }
    let spec = LookSpec { values, masks }.checked()?;
    Ok(Some((!spec.is_empty()).then_some(spec)))
}

fn hook_declared(ctx: &Ctx, look: Option<&LookSpec>) -> Result<Result<(), String>, ApiError> {
    let Some(file) = look.and_then(|l| l.values.hook.as_ref()) else { return Ok(Ok(())) };
    let host = ctx.host()?;
    let w = host.lock();
    Ok(match w.game.look.shaders.get(&ctx.package).and_then(|s| s.get(file)) {
        Some(Ok(_)) => Ok(()),
        Some(Err(why)) => Err(format!("look.hook: {file}: {why}")),
        None => Err(format!("look.hook: {file} is not a .wgsl file the package declares in [shaders]")),
    })
}

fn rider(f: &[(&'static str, Arg)], name: &str) -> Result<Option<ContentId>, String> {
    let Some(s) = field_str(f, name) else { return Ok(None) };
    let id: ContentId = s.parse().map_err(|e| format!("{name}: {e}"))?;
    if id.kind() != Kind::Character {
        return Err(format!("{name}: {id} is not a rider"));
    }
    Ok(Some(id))
}

fn made(ctx: &Ctx) -> Result<Vec<MadeView>, ApiError> {
    let host = ctx.host()?;
    let w = host.lock();
    Ok(w.game.frame.profile.as_ref().map(|p| p.made.clone()).unwrap_or_default())
}

fn order(ctx: &Ctx, op: CareerOp, heavy: bool) -> Result<Vec<Ret>, ApiError> {
    if heavy {
        let host = ctx.host()?;
        let mut w = host.lock();
        if let Some(why) = super::career::closed(&w.game.frame.shell) {
            return refused(why);
        }
        let now = w.now;
        if let Err(e) = w.game.career.items.take(&ctx.package, now) {
            return refused(e);
        }
    }
    super::career::order(ctx, op)
}

fn stats_of(v: Option<&Arg>) -> Result<Option<Vec<(i64, u8)>>, String> {
    match v {
        None | Some(Arg::Nil) => Ok(None),
        v => {
            let pairs = records(v, "stats", "ItemStat", MAX_STATS)?;
            let pairs: Vec<(i64, i64)> = pairs
                .iter()
                .map(|s| (field_int(s, "stat").unwrap_or(-1), field_int(s, "value").unwrap_or(0)))
                .collect();
            Ok(Some(stats_ok(&pairs)?))
        }
    }
}

fn spec_of(ctx: &Ctx, f: &[(&'static str, Arg)]) -> Result<ItemSpec, String> {
    let name = field_str(f, "name").ok_or("no name")?;
    let id = ssx_content::item::ItemId::new(&ctx.package, name).map_err(|e| format!("name {name:?}: {e}"))?;
    let base = base_id(field_str(f, "base").ok_or("no base")?)?;
    let title = field_str(f, "title").ok_or("no title")?.to_string();
    ssx_content::item::check_title(&title)?;
    let rarity = field_int(f, "rarity").ok_or("no rarity")?;
    let stats = stats_of(field(f, "stats"))?;
    let textures = textures(ctx, field(f, "textures"))?;
    let look = look_spec(ctx, field(f, "look"))?.flatten();
    let level = field_int(f, "level").map(|l| l - 1);
    Ok(ItemSpec { id, base, title, rarity, level, stats, rider: rider(f, "rider")?, textures, look })
}

fn create(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let f = fields(&a, 0);
    let spec = match spec_of(ctx, f) {
        Ok(s) => s,
        Err(e) => return refused(e),
    };
    let made = made(ctx)?;
    if made.iter().any(|m| m.id == spec.id) {
        return refused(format!("{} exists (items.update changes it)", spec.id));
    }
    if let Err(e) = crate::host::game::items::room(&made, &ctx.package) {
        return refused(e);
    }
    if let Err(e) = hook_declared(ctx, spec.look.as_ref())? {
        return refused(e);
    }
    order(ctx, CareerOp::CreateItem(Box::new(spec)), true)
}

fn known(ctx: &Ctx, s: &str) -> Result<Result<ssx_content::item::ItemId, String>, ApiError> {
    let id = match own_item(&ctx.package, s) {
        Ok(id) => id,
        Err(e) => return Ok(Err(e)),
    };
    if !made(ctx)?.iter().any(|m| m.id == id) {
        return Ok(Err(format!("{id}: no such item in the profile")));
    }
    Ok(Ok(id))
}

fn update(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let f = fields(&a, 0);
    let id = match known(ctx, field_str(f, "id").unwrap_or_default())? {
        Ok(id) => id,
        Err(e) => return refused(e),
    };
    let title = field_str(f, "title").map(str::to_string);
    if let Some(t) = &title
        && let Err(e) = ssx_content::item::check_title(t)
    {
        return refused(e);
    }
    let textures = match field(f, "textures") {
        None | Some(Arg::Nil) => None,
        v => match textures(ctx, v) {
            Ok(t) => Some(t),
            Err(e) => return refused(e),
        },
    };
    let look = match look_spec(ctx, field(f, "look")) {
        Ok(l) => l,
        Err(e) => return refused(e),
    };
    if title.is_none() && textures.is_none() && look.is_none() {
        return refused("nothing to change (a title, textures or a look)".into());
    }
    if let Err(e) = hook_declared(ctx, look.as_ref().and_then(Option::as_ref))? {
        return refused(e);
    }
    order(ctx, CareerOp::UpdateItem(Box::new(ItemUpdate { id, title, textures, look })), true)
}

fn with_known(ctx: &Ctx, a: &Args, op: fn(ssx_content::item::ItemId) -> CareerOp) -> Result<Vec<Ret>, ApiError> {
    match known(ctx, a.str(0).unwrap_or_default())? {
        Ok(id) => order(ctx, op(id), false),
        Err(e) => refused(e),
    }
}

fn remove(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    with_known(ctx, &a, CareerOp::RemoveMade)
}

fn offer(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    with_known(ctx, &a, CareerOp::OfferItem)
}

fn restock(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let v = a.fixed.first();
    let max = RESTOCK_PER_KIND * RESTOCK_KINDS as usize;
    let parsed = records(v, "requests", "RestockRequest", max).and_then(|list| {
        list.iter()
            .enumerate()
            .map(|(i, r)| {
                let at = |e: String| format!("requests[{}]: {e}", i + 1);
                Ok(RestockRequest {
                    kind: field_int(r, "kind").ok_or("a request without a kind")?,
                    rarity: field_int(r, "rarity").unwrap_or(0),
                    level: field_int(r, "level").map(|l| l - 1),
                    slot: field_int(r, "slot"),
                    rider: rider(r, "rider")?,
                    base: field_str(r, "base").map(base_id).transpose().map_err(at)?,
                    stats: stats_of(field(r, "stats")).map_err(at)?,
                })
            })
            .collect::<Result<Vec<_>, String>>()
    });
    match parsed.and_then(|r| restock_ok(&r).map(|()| r)) {
        Ok(r) => order(ctx, CareerOp::Restock(r), false),
        Err(e) => refused(e),
    }
}

fn list(ctx: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    let mine = made(ctx)?.into_iter().filter(|m| m.id.package() == ctx.package);
    let out: Vec<NetValue> = mine
        .map(|m| {
            let stats = m.stats.iter().enumerate().map(|(i, &(s, v))| {
                let stat = record(vec![
                    ("stat", Some(NetValue::Number(s as f64))),
                    ("value", Some(NetValue::Number(v.into()))),
                ]);
                (NetValue::Number((i + 1) as f64), stat)
            });
            record(vec![
                ("id", Some(text(&m.id.to_string()))),
                ("title", Some(text(&m.title))),
                ("base", Some(text(m.base.as_str()))),
                ("kind", Some(NetValue::Number(m.kind as f64))),
                ("slot", Some(NetValue::Number(m.slot as f64))),
                ("level", Some(NetValue::Number((m.level + 1) as f64))),
                ("rarity", Some(NetValue::Number(m.rarity as f64))),
                ("cost", Some(NetValue::Number(m.cost as f64))),
                ("stats", Some(NetValue::Table(stats.collect()))),
                ("rider", m.rider.as_ref().map(|r| text(r.as_str()))),
                ("owned", Some(NetValue::Bool(m.owned))),
                ("equipped", Some(NetValue::Bool(m.equipped))),
                ("offered", Some(NetValue::Bool(m.offered))),
            ])
        })
        .collect();
    let list =
        NetValue::Table(out.into_iter().enumerate().map(|(i, v)| (NetValue::Number((i + 1) as f64), v)).collect());
    Ok(vec![Ret::Value(list)])
}
