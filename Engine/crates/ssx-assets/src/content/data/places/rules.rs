use std::collections::BTreeMap;

use ssx_content::data::schema::{Class, FieldSchema, FieldType, RecordSchema, Scalar};
use ssx_content::data::vault::{self as vrec, FieldSpec};
use ssx_content::{ContentId, Kind};
use ssx_formats::attrib::fnv1;

pub const F_GLOBE: u32 = 0x4963_5FFF;
pub const F_LONLAT: u32 = 0x5A70_806E;
pub const F_RANGE_TITLE: u32 = 0x4A54_73B5;
pub const F_SELECTABLE: u32 = fnv1(b"Selectable");
pub const F_PEAK_RANGE: u32 = 0xAB6B_2547;
pub const F_GE_DROP: u32 = 0xB9C2_CFC5;
pub const F_DROP_PEAK: u32 = 0x8296_DA5A;
pub const F_DROP_TYPE: u32 = 0x555E_EBD2;
pub const F_DROP_POINT: u32 = 0x5A0B_DB1E;

pub const TITLE: &str = "title";

pub fn title_field() -> FieldSchema {
    FieldSchema {
        ty: FieldType::Scalar(Scalar::Id(Kind::String)),
        class: Class::Presentation,
        source: "the port's (round modtitle1): the name the globe's bubble, the drop panel and the recommendations \
                 show, where a disc event shows its ge_drop's title 0x1A329A87 (0x82EAC3E8)"
            .into(),
        note: "a string id of the event's package (`<ns>:string/<key>`), its English text one line of plain text"
            .into(),
        optional: true,
    }
}

pub fn title_named(event: &toml::Table) -> Option<ContentId> {
    let id = event.get(TITLE)?.as_str()?.parse::<ContentId>().ok()?;
    (id.kind() == Kind::String).then_some(id)
}

pub fn title(
    event: &toml::Table,
    ns: &str,
    on_map: bool,
    facts: &BTreeMap<ContentId, Result<(), String>>,
) -> Result<Option<ContentId>, (String, String)> {
    let refused = |why: String| Err((TITLE.to_string(), why));
    let Some(value) = event.get(TITLE) else {
        if on_map {
            let why = format!(
                "an added event on a package's map names its title (`{TITLE} = \"{ns}:string/<key>\"`, a string of its \
                 package): it has no disc ge_drop whose title the game would show"
            );
            return Err((String::new(), why));
        }
        return Ok(None);
    };
    let title = value.as_str().and_then(|s| s.parse::<ContentId>().ok());
    let Some(title) = title.filter(|t| t.kind() == Kind::String) else {
        return refused(format!("a string id of the package (`{ns}:string/<key>`)"));
    };
    if title.namespace() != ns {
        return refused(format!("{title} is not this package's string (`{ns}:string/<key>`)"));
    }
    match facts.get(&title) {
        Some(Ok(())) => Ok(Some(title)),
        Some(Err(why)) => refused(format!("{title}: {why}")),
        None => refused(format!("{title}: no English text of it (strings/en.toml: `{} = \"…\"`)", title.path())),
    }
}

pub const DROP_POSITIONS: &str = "fecache/data/common/fe/droppos.rnf";

pub fn drop_point_type(lo: f64, hi: f64) -> (FieldType, String) {
    let (min, max) = ssx_content::data::ant_schema::float_range(lo, hi);
    let f = FieldType::Scalar(Scalar::Float { min, max, f32: true });
    let source = format!("the drop screen's points of droppos.rnf (0x8257A210): {lo} … {hi}, ×4 with the sign kept");
    (FieldType::Tuple(vec![f.clone(), f]), source)
}

pub const RANGE_REQUIRED: [u32; 4] = [F_GLOBE, F_LONLAT, F_RANGE_TITLE, F_SELECTABLE];
pub const RANGE_PARENT: u32 = 0x2EA8_FB98;

pub const ADDED_DROP_TYPE: i64 = EXPLORE_DROP_TYPE;

pub const EXPLORE_DROP_TYPE: i64 = 0;

pub fn unopened_ranges(ranges: &[u32], peak_ranges: &BTreeMap<u32, u32>, drops: &[(i64, u32)]) -> Vec<u32> {
    let opened: std::collections::BTreeSet<u32> = drops
        .iter()
        .filter(|(ty, _)| *ty == EXPLORE_DROP_TYPE)
        .filter_map(|(_, peak)| peak_ranges.get(peak).copied())
        .collect();
    ranges.iter().copied().filter(|r| !opened.contains(r)).collect()
}

// PORT(choice): a package adds at most 32 ranges, 128 peaks and 512 events (the disc has 11 range, 38 peak and 265
// ui_drop collections, each DLC package one range, one or two peaks and three events); the caps bound the globe's
// nodes, the career's lists and the profile state's entries (16 384 at most). The game reads what its vaults hold.
pub const MAX_ADDED_RANGES: usize = 32;
pub const MAX_ADDED_PEAKS: usize = 128;
pub const MAX_ADDED_EVENTS: usize = 512;

pub const F_PEAK_PICTURE: u32 = 0xC181_C790;

// PORT(choice): an added peak's picture that names no disc peak's picture and no texture of its own package, or one its
// texture checks refuse (`GameContent::texture`, the decoder and caps a package texture is drawn with), shows the
// disc's `assets/campaign/image_dd_whiteout.dds`, with the reason in the log: the picture the game itself gives a
// drop its flow manager's image map (+0x74B8, 0x82579E08, filled by 0x8257B978) has none for. The console has no
// added peaks; a disc peak names its picture in its own record.
pub const PICTURE_FALLBACK: &str = "assets/campaign/image_dd_whiteout.dds";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picture {
    Disc,
    Package(ContentId),
    Refused(String),
}

pub fn picture(value: &str, peak: &ContentId, disc: &std::collections::BTreeSet<String>) -> Picture {
    if disc.contains(value) {
        return Picture::Disc;
    }
    match value.parse::<ContentId>() {
        Ok(id) if id.kind() == Kind::Texture && id.namespace() == peak.namespace() => Picture::Package(id),
        Ok(id) => Picture::Refused(format!("{id} is no texture of the package {}", peak.namespace())),
        Err(_) if value.is_empty() => Picture::Refused("no picture".into()),
        Err(_) => Picture::Refused(format!("{:?} is no disc peak's picture and no texture id", value)),
    }
}

pub fn schema(
    name: &str,
    fields: &[FieldSpec],
    required: &[u32],
    layout: &[u32],
    widen: &dyn Fn(&FieldSpec) -> Vec<String>,
) -> RecordSchema {
    let mut rs = vrec::schema(name, fields);
    for spec in fields {
        let Some(f) = rs.fields.get_mut(&spec.name) else { continue };
        f.optional = !(required.contains(&spec.key) || layout.contains(&spec.key));
        let more = widen(spec);
        if more.is_empty() {
            continue;
        }
        let one_of = match &mut f.ty {
            FieldType::Scalar(Scalar::Text { one_of, .. }) => Some(one_of),
            FieldType::List { elem, .. } => match elem.as_mut() {
                FieldType::Scalar(Scalar::Text { one_of, .. }) => Some(one_of),
                _ => None,
            },
            _ => None,
        };
        if let Some(one_of) = one_of.filter(|o| !o.is_empty()) {
            for m in more {
                if !one_of.contains(&m) {
                    one_of.push(m);
                }
            }
        }
    }
    rs
}

pub fn name_of(fields: &[FieldSpec], key: u32) -> Option<&str> {
    fields.iter().find(|f| f.key == key).map(|f| f.name.as_str())
}

pub fn text<'a>(table: &'a toml::Table, fields: &[FieldSpec], key: u32) -> &'a str {
    name_of(fields, key).and_then(|n| table.get(n)).and_then(toml::Value::as_str).unwrap_or("")
}

pub fn range(table: &toml::Table, fields: &[FieldSpec]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let globe = name_of(fields, F_GLOBE).unwrap_or("0x49635fff");
    if text(table, fields, F_GLOBE).is_empty() {
        out.push((globe.to_string(), "an added range names the globe (no globe, no node: 0x824A0EB0)".into()));
    }
    let place = name_of(fields, F_LONLAT).unwrap_or("0x5a70806e");
    let ll: Vec<f64> = table
        .get(place)
        .and_then(toml::Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64))).collect())
        .unwrap_or_default();
    if let [lon, lat] = ll[..]
        && !((-180.0..=180.0).contains(&lon) && (-90.0..=90.0).contains(&lat))
    {
        out.push((place.to_string(), format!("({lon}, {lat}): a longitude −180 … 180 and a latitude −90 … 90")));
    }
    out
}

pub fn drop_type(table: &toml::Table, fields: &[FieldSpec]) -> Option<(String, String)> {
    let ty = name_of(fields, F_DROP_TYPE).unwrap_or("0x555eebd2");
    match table.get(ty).and_then(toml::Value::as_integer) {
        Some(ADDED_DROP_TYPE) => None,
        t => Some((
            ty.to_string(),
            format!(
                "{}: an added event is an Explore drop (0), which the sign-in opens (0x8258DE58) and Explore's globe \
                 lists; a World Tour drop (1) opens only through campaign.rnf's chapters, a type 3 is an online \
                 Global Events template, and a type 2 is listed only in the free ride's game mode, which no menu of \
                 the game opens (0x825DC168)",
                t.map_or_else(|| "none".to_string(), |t| t.to_string())
            ),
        )),
    }
}

// PORT(choice): an added event on a ge_drop whose Meshes list names no terrain is refused (the package's check and its
// load) instead of offered and failing at its start: the drop's load (0x82924EC0) builds its terrain from that list
// alone, and no ui_drop of the disc (265) or of the DLC names such a drop (the disc's two: intimidator's 0x2596D667
// and the template default_drop 0x9F7A6694, which names no track), so the console never starts one. The game has no
// packages.
pub fn ground(
    table: &toml::Table,
    fields: &[FieldSpec],
    has_ground: &dyn Fn(&str) -> bool,
) -> Option<(String, String)> {
    let ge = text(table, fields, F_GE_DROP);
    (!ge.is_empty() && !has_ground(ge)).then(|| {
        let n = name_of(fields, F_GE_DROP).unwrap_or("0xb9c2cfc5");
        (
            n.to_string(),
            format!(
                "{ge:?} has no ground to ride: its Meshes list names no terrain (.subd) file, and the game builds a \
                 drop's terrain from that list alone (the disc never rides this drop); ride the event on a map of the \
                 package's own instead"
            ),
        )
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropBudget {
    Within(u64),
    Patched,
    Refused(String),
}

pub fn budgets(
    keys: impl IntoIterator<Item = u32>,
    patched: &dyn Fn(u32) -> bool,
    count: &mut dyn FnMut(u32) -> Result<u64, String>,
) -> BTreeMap<u32, DropBudget> {
    let mut out = BTreeMap::new();
    for key in keys {
        if let std::collections::btree_map::Entry::Vacant(slot) = out.entry(key) {
            slot.insert(match patched(key) {
                true => DropBudget::Patched,
                false => count(key).map_or_else(DropBudget::Refused, DropBudget::Within),
            });
        }
    }
    out
}

pub fn budget(
    table: &toml::Table,
    fields: &[FieldSpec],
    key_of: &dyn Fn(&str) -> Option<u32>,
    budgets: &BTreeMap<u32, DropBudget>,
) -> Option<(String, String)> {
    let ge = text(table, fields, F_GE_DROP);
    let key = key_of(ge).filter(|&k| k != 0);
    let shown = ssx_core::text::quoted(ge);
    let why = match key.map(|k| budgets.get(&k)) {
        Some(Some(DropBudget::Within(_) | DropBudget::Patched)) => return None,
        Some(Some(DropBudget::Refused(why))) => format!("{shown}: {why}"),
        Some(None) => format!("{shown}: its terrain was not counted against a level's budget"),
        None => format!("{shown} names no disc ge_drop whose terrain could be counted against a level's budget"),
    };
    Some((name_of(fields, F_GE_DROP).unwrap_or("0xb9c2cfc5").to_string(), why))
}

pub fn drop(table: &toml::Table, fields: &[FieldSpec], peak_ok: &dyn Fn(&str) -> bool) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if text(table, fields, F_GE_DROP).is_empty() {
        let n = name_of(fields, F_GE_DROP).unwrap_or("0xb9c2cfc5");
        out.push((n.to_string(), "an added event is ridden on a ge_drop".into()));
    }
    let peak = text(table, fields, F_DROP_PEAK);
    if !peak_ok(peak) {
        let n = name_of(fields, F_DROP_PEAK).unwrap_or("0x8296da5a");
        out.push((
            n.to_string(),
            format!("{peak:?}: an added event names a peak with a range (no peak, no node: 0x8249FE00)"),
        ));
    }
    out
}
