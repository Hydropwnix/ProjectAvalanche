use std::collections::{BTreeMap, BTreeSet};

use ssx_content::data::vault::{self as vrec, FieldSpec};
use ssx_content::data::{RecordSchema, check_table};
use ssx_content::{ContentId, Kind};
use ssx_formats::attrib::collection::{Collection, DecodedCollection, Field, FieldData, FieldSource};
use ssx_formats::attrib::{RefSpec, Value, fnv1};

use super::on_map::{self, GhostFacts, MapFacts};
use super::rules::{self, F_DROP_PEAK, F_GE_DROP, F_PEAK_RANGE};
use super::{CLASS_GE_DROP, CLASS_PEAK, CLASS_RANGE, DiscPlaces};
use crate::content::data::event_fields as ef;
use crate::content::data::events::{CLASS_UI_DROP, DiscEvents};

pub fn added_name(id: &ContentId) -> String {
    format!("{}:{}", id.namespace(), id.path())
}

pub fn added_key(id: &ContentId) -> u32 {
    fnv1(added_name(id).as_bytes())
}

#[derive(Clone, Debug, Default)]
pub struct Input {
    pub ranges: Vec<(ContentId, toml::Table)>,
    pub peaks: Vec<(ContentId, toml::Table)>,
    pub events: Vec<(ContentId, toml::Table, Option<toml::Table>)>,
    pub maps: BTreeMap<ContentId, Result<MapFacts, String>>,
    pub ghosts: BTreeMap<ContentId, Result<GhostFacts, String>>,
    pub disc_ghosts: BTreeSet<u32>,
    pub titles: BTreeMap<ContentId, Result<(), String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub id: ContentId,
    pub path: String,
    pub why: String,
}

#[derive(Clone, Debug, Default)]
pub struct Added {
    pub cols: Vec<Collection>,
    pub decoded: Vec<DecodedCollection>,
    pub ids: BTreeMap<(u32, u32), ContentId>,
    pub rivals: BTreeMap<u32, Vec<Vec<i64>>>,
    pub events: BTreeMap<u32, (toml::Table, toml::Table)>,
    pub map_events: BTreeMap<u32, ContentId>,
    pub ghosts: BTreeMap<u32, (ContentId, GhostFacts)>,
    pub titles: BTreeMap<u32, ContentId>,
    pub unopened_ranges: Vec<ContentId>,
}

impl Added {
    pub fn is_empty(&self) -> bool {
        self.cols.is_empty()
    }

    pub fn get(&self, class: u32, key: u32) -> Option<(&Collection, &DecodedCollection)> {
        let i = self.cols.iter().position(|c| c.class == class && c.key == key)?;
        Some((&self.cols[i], self.decoded.get(i)?))
    }

    pub fn id_of(&self, class: u32, key: u32) -> Option<&ContentId> {
        self.ids.get(&(class, key))
    }
}

pub fn build(places: &DiscPlaces, events: &DiscEvents, input: &Input) -> (Added, Vec<Refusal>) {
    let mut b = Builder {
        places,
        events,
        input,
        out: Added::default(),
        refused: Vec::new(),
        taken: BTreeMap::new(),
        peak_ranges: BTreeMap::new(),
        drops: Vec::new(),
    };
    b.ranges(&input.ranges);
    b.peaks(&input.peaks);
    b.events(&input.events);
    let ranges: Vec<u32> =
        b.out.ids.iter().filter(|((class, _), _)| *class == CLASS_RANGE).map(|((_, key), _)| *key).collect();
    for key in rules::unopened_ranges(&ranges, &b.peak_ranges, &b.drops) {
        if let Some(id) = b.out.id_of(CLASS_RANGE, key).cloned() {
            b.out.unopened_ranges.push(id);
        }
    }
    (b.out, b.refused)
}

struct Builder<'a> {
    places: &'a DiscPlaces,
    events: &'a DiscEvents,
    input: &'a Input,
    out: Added,
    refused: Vec<Refusal>,
    taken: BTreeMap<(u32, u32), ContentId>,
    peak_ranges: BTreeMap<u32, u32>,
    drops: Vec<(i64, u32)>,
}

impl Builder<'_> {
    fn refuse(&mut self, id: &ContentId, path: &str, why: impl Into<String>) {
        self.refused.push(Refusal { id: id.clone(), path: path.to_string(), why: why.into() });
    }

    fn added_of(&self, class: u32) -> Vec<String> {
        self.out.ids.iter().filter(|((c, _), _)| *c == class).map(|(_, id)| id.to_string()).collect()
    }

    fn ref_of(&self, class: u32, s: &str) -> Option<RefSpec> {
        if let Ok(id) = s.parse::<ContentId>() {
            if class == CLASS_GE_DROP && id.kind() == Kind::Map {
                let ok = matches!(self.input.maps.get(&id), Some(Ok(_)));
                return ok.then(|| RefSpec { class, collection: on_map::map_drop_key(&id) });
            }
            let key = added_key(&id);
            return (self.out.ids.get(&(class, key)) == Some(&id)).then_some(RefSpec { class, collection: key });
        }
        self.places.ref_of(class, s)
    }

    fn widen(&self, spec: &FieldSpec) -> Vec<String> {
        if spec.key == F_GE_DROP {
            let maps = self.input.maps.iter().filter(|(_, m)| m.is_ok()).map(|(id, _)| id.to_string());
            return self.events.refs_of_class(CLASS_GE_DROP).into_iter().chain(maps).collect();
        }
        match spec.kind {
            ssx_formats::attrib::value::ValueKind::ClassRefSpec(c)
                if [CLASS_RANGE, CLASS_PEAK, CLASS_UI_DROP].contains(&c) =>
            {
                self.added_of(c)
            }
            _ => Vec::new(),
        }
    }

    fn admit(&mut self, id: &ContentId, class: u32, cap: usize) -> Option<u32> {
        if id.namespace() == ssx_content::BASE_NAMESPACE {
            self.refuse(id, "", "the disc has no such record (an added record is in its package's namespace)");
            return None;
        }
        if self.taken.keys().filter(|(c, _)| *c == class).count() >= cap {
            self.refuse(id, "", format!("more than {cap} added records of this kind"));
            return None;
        }
        let key = added_key(id);
        let disc = if class == CLASS_UI_DROP { self.events.has_key(key) } else { self.places.has_key(class, key) };
        if disc {
            self.refuse(id, "", format!("its key 0x{key:08x} (FNV-1 of {:?}) is a disc collection's", added_name(id)));
            return None;
        }
        if let Some(other) = self.taken.get(&(class, key)).cloned() {
            self.refuse(id, "", format!("its key 0x{key:08x} is also {other}'s (FNV-1 of their names)"));
            return None;
        }
        self.taken.insert((class, key), id.clone());
        Some(key)
    }
}

impl Builder<'_> {
    fn fits(
        &mut self,
        id: &ContentId,
        name: &str,
        fields: &[FieldSpec],
        required: &[u32],
        table: &toml::Table,
        map_rows: Option<RecordSchema>,
    ) -> bool {
        let layout = self.places.layout_fields(super::class_of(id.kind()).unwrap_or(0)).to_vec();
        let mut schema = rules::schema(name, fields, required, &layout, &|s| self.widen(s));
        if id.kind() == Kind::Drop
            && let Some(f) = rules::name_of(fields, rules::F_DROP_POINT).and_then(|n| schema.fields.get_mut(n))
        {
            let (lo, hi) = self.places.drop_points;
            (f.ty, f.source) = rules::drop_point_type(lo, hi);
        }
        if id.kind() == Kind::Event {
            let n = table.get("rivals").and_then(toml::Value::as_table).map_or(0, toml::Table::len).min(ef::RIVALS_MAX);
            let rivals = match map_rows {
                Some(row) => on_map::rivals_field(row, n),
                None => {
                    let mut rivals = self.events.rivals_schema(n);
                    rivals.optional = true;
                    rivals
                }
            };
            schema.fields.insert("rivals".into(), rivals);
            schema.fields.insert(rules::TITLE.into(), rules::title_field());
        }
        let problems = check_table(&schema, table, &Default::default(), ssx_content::data::Mode::Whole);
        for p in problems.iter().take(8) {
            self.refuse(id, &p.path, p.message.clone());
        }
        problems.is_empty()
    }

    fn push(&mut self, id: &ContentId, class: u32, key: u32, parent: u32, tables: &[(&[FieldSpec], &toml::Table)]) {
        let mut own: Vec<Field> = Vec::new();
        for (fields, t) in tables {
            let mut t = (*t).clone();
            t.remove("rivals");
            t.remove(rules::TITLE);
            if let Err(e) = vrec::apply(fields, &mut own, &t, &|c, s| self.ref_of(c, s)) {
                return self.refuse(id, "", e);
            }
        }
        if class == CLASS_UI_DROP
            && let Some(&(k, ty)) = self.places.ui_drop_name_field.as_ref()
        {
            let data = FieldData::Single(Value::Text(Some(added_name(id))));
            own.push(Field { key: k, type_hash: ty, source: FieldSource::Layout, data });
        }
        let layout = self.places.layout_fields(class);
        for f in &mut own {
            f.source = if layout.contains(&f.key) { FieldSource::Layout } else { FieldSource::Inline };
        }
        let class_name = match class {
            CLASS_RANGE => "range",
            CLASS_PEAK => "peak",
            _ => "ui_drop",
        };
        self.out.cols.push(Collection {
            key,
            export_key: fnv1(format!("{class_name}/{}", added_name(id)).as_bytes()),
            class,
            parent,
            table_reserve: 0,
            unk_table_param: 0,
            types: Vec::new(),
            types_capacity: 0,
            layout: None,
            entries: Vec::new(),
            offset: 0,
        });
        self.out.decoded.push(DecodedCollection { fields: own, pointer_slots: Vec::new() });
        self.out.ids.insert((class, key), id.clone());
    }

    fn ranges(&mut self, input: &[(ContentId, toml::Table)]) {
        let fields = self.places.range_fields.clone();
        for (id, t) in input {
            let Some(key) = self.admit(id, CLASS_RANGE, rules::MAX_ADDED_RANGES) else { continue };
            if !self.fits(id, "range (added)", &fields, &rules::RANGE_REQUIRED, t, None) {
                continue;
            }
            let why = rules::range(t, &fields);
            if why.is_empty() {
                self.push(id, CLASS_RANGE, key, rules::RANGE_PARENT, &[(&fields, t)]);
            }
            for (p, w) in why {
                self.refuse(id, &p, w);
            }
        }
    }

    fn peak_on_globe(&self, s: &str) -> bool {
        let Some(r) = self.ref_of(CLASS_PEAK, s).filter(|r| r.collection != 0) else { return false };
        if self.out.ids.contains_key(&(CLASS_PEAK, r.collection)) {
            return true;
        }
        self.places.range_of_peak(r.collection).is_some_and(|range| self.places.on_globe(range))
    }

    fn peaks(&mut self, input: &[(ContentId, toml::Table)]) {
        let fields = self.places.peak_fields.clone();
        for (id, t) in input {
            let Some(key) = self.admit(id, CLASS_PEAK, rules::MAX_ADDED_PEAKS) else { continue };
            if !self.fits(id, "peak (added)", &fields, &[], t, None) {
                continue;
            }
            let range = rules::text(t, &fields, F_PEAK_RANGE);
            let on_globe = self.ref_of(CLASS_RANGE, range).filter(|r| r.collection != 0).is_some_and(|r| {
                self.out.ids.contains_key(&(CLASS_RANGE, r.collection)) || self.places.on_globe(r.collection)
            });
            if !on_globe {
                let n = rules::name_of(&fields, F_PEAK_RANGE).unwrap_or("0xab6b2547").to_string();
                self.refuse(id, &n, format!("{range:?}: an added peak names a range on the globe (0x824A0EB0)"));
                continue;
            }
            self.push(id, CLASS_PEAK, key, 0, &[(&fields, t)]);
            if self.out.ids.contains_key(&(CLASS_PEAK, key))
                && let Some(r) = self.ref_of(CLASS_RANGE, range)
            {
                self.peak_ranges.insert(key, r.collection);
            }
        }
    }

    fn events(&mut self, input: &[(ContentId, toml::Table, Option<toml::Table>)]) {
        let (dfields, efields) = (self.events.drop_fields.clone(), self.events.event_fields.clone());
        let layout = self.places.layout_fields(CLASS_UI_DROP).to_vec();
        let required_drop: Vec<u32> = [rules::F_DROP_POINT, F_DROP_PEAK].into_iter().chain(layout).collect();
        for (id, event, drop) in input {
            let Some(drop) = drop else {
                self.refuse(id, "", format!("an added event comes with its drop ({})", drop_of(id)));
                continue;
            };
            let Some(key) = self.admit(id, CLASS_UI_DROP, rules::MAX_ADDED_EVENTS) else { continue };
            let drop_id = drop_of(id);
            if let Some((field, why)) = rules::drop_type(drop, &dfields) {
                self.refuse(&drop_id, &field, why);
                continue;
            }
            let Ok(map) = self.on_map(&drop_id, rules::text(drop, &dfields, F_GE_DROP), &dfields) else { continue };
            let mut event = event.clone();
            let map_rows = match &map {
                Some((map, facts)) => match self.map_rows(id, &mut event, map, facts) {
                    Some(row) => Some(row),
                    None => continue,
                },
                None => None,
            };
            let ok = self.fits(&drop_id, "drop (added ui_drop)", &dfields, &required_drop, drop, None)
                & self.fits(id, "event (added ui_drop)", &efields, &required_drop, &event, map_rows);
            if !ok {
                continue;
            }
            let Ok(title) = self.title(id, &event, map.is_some()) else { continue };
            let why = rules::drop(drop, &dfields, &|s| self.peak_on_globe(s));
            if !why.is_empty() {
                for (p, w) in why {
                    self.refuse(&drop_id, &p, w);
                }
                continue;
            }
            let rows =
                event.get("rivals").and_then(toml::Value::as_table).and_then(ef::rivals_rows).unwrap_or_default();
            if !self.rows_fit(id, &rows, drop, &dfields, map.is_some()) {
                continue;
            }
            self.push(id, CLASS_UI_DROP, key, 0, &[(&dfields, drop), (&efields, &event)]);
            if self.out.ids.contains_key(&(CLASS_UI_DROP, key)) {
                let ty = rules::name_of(&dfields, rules::F_DROP_TYPE).and_then(|n| drop.get(n)?.as_integer());
                let peak = self.ref_of(CLASS_PEAK, rules::text(drop, &dfields, F_DROP_PEAK));
                if let (Some(ty), Some(peak)) = (ty, peak) {
                    self.drops.push((ty, peak.collection));
                }
                if let Some((m, _)) = map {
                    self.out.map_events.insert(key, m);
                    self.keep_ghosts(&rows);
                }
                if let Some(t) = title {
                    self.out.titles.insert(key, t);
                }
                self.out.events.insert(key, (drop.clone(), event));
                if !rows.is_empty() {
                    self.out.rivals.insert(key, rows);
                }
            }
        }
    }

    fn title(&mut self, id: &ContentId, event: &toml::Table, on_map: bool) -> Result<Option<ContentId>, ()> {
        rules::title(event, id.namespace(), on_map, &self.input.titles)
            .map_err(|(path, why)| self.refuse(id, &path, why))
    }

    fn rows_fit(
        &mut self,
        id: &ContentId,
        rows: &[Vec<i64>],
        drop: &toml::Table,
        dfields: &[FieldSpec],
        map: bool,
    ) -> bool {
        if map {
            let Some(i) = rows.iter().position(|r| !on_map::end_position_ok(r)) else { return true };
            let why = format!(
                "the run's end (split1…split3, a float's word each) is no point within ±{} m",
                ssx_content::map::MAX_COORDINATE
            );
            self.refuse(id, &format!("rivals.{i}.split1"), why);
            return false;
        }
        let ghosts = self.events.ghost_ids_on(rules::text(drop, dfields, F_GE_DROP));
        let col = ef::RIVAL_COLUMNS.iter().position(|c| *c == "ghostid").unwrap_or(1);
        let Some((i, g)) =
            rows.iter().enumerate().find_map(|(i, r)| r.get(col).filter(|g| !ghosts.contains(g)).map(|g| (i, *g)))
        else {
            return true;
        };
        let why = format!("ghost {g} is not a rival of the disc's events on this ge_drop (a replay of its course)");
        self.refuse(id, &format!("rivals.{i}.ghostid"), why);
        false
    }
}

pub fn drop_of(id: &ContentId) -> ContentId {
    ContentId::new(id.namespace(), Kind::Drop, id.path()).unwrap_or_else(|_| id.clone())
}

impl Builder<'_> {
    fn on_map(
        &mut self,
        drop_id: &ContentId,
        ge_drop: &str,
        dfields: &[FieldSpec],
    ) -> Result<Option<(ContentId, MapFacts)>, ()> {
        let Some(map) = ge_drop.parse::<ContentId>().ok().filter(|id| id.kind() == Kind::Map) else { return Ok(None) };
        let field = rules::name_of(dfields, F_GE_DROP).unwrap_or("0xb9c2cfc5").to_string();
        // PORT(choice): an added event is ridden on a map of its own package (its namespace) and its rivals are that
        // package's replays: the package carries the course its events and their rivals' runs were made on, and its
        // `mod check` sees all of them; the game has no packages.
        if map.namespace() != drop_id.namespace() {
            let why =
                format!("{map}: an added event is ridden on a map of its own package ({}:map/…)", drop_id.namespace());
            self.refuse(drop_id, &field, why);
            return Err(());
        }
        let facts = match self.input.maps.get(&map) {
            Some(Ok(f)) => f.clone(),
            Some(Err(why)) => {
                self.refuse(drop_id, &field, format!("{map}: {why}"));
                return Err(());
            }
            None => {
                self.refuse(drop_id, &field, format!("{map}: no map of that id is mounted"));
                return Err(());
            }
        };
        let k = on_map::map_drop_key(&map);
        if let Some(n) = self.places.ref_named(CLASS_GE_DROP, k) {
            let why = format!("{map}: its key 0x{k:08x} (FNV-1 of its id) is the disc's {n}");
            self.refuse(drop_id, &field, why);
            return Err(());
        }
        Ok(Some((map, facts)))
    }

    fn map_rows(
        &mut self,
        id: &ContentId,
        event: &mut toml::Table,
        map: &ContentId,
        facts: &MapFacts,
    ) -> Option<RecordSchema> {
        let input = self.input;
        let kept = &self.out.ghosts;
        let mut named: BTreeMap<u32, ContentId> = BTreeMap::new();
        let mut resolve = |g: &ContentId| -> Result<u32, String> {
            let taken = |k: u32| named.get(&k).or_else(|| kept.get(&k).map(|(o, _)| o)).cloned();
            let k = on_map::replay_key(g, id.namespace(), input.ghosts.get(g), &input.disc_ghosts, &taken)?;
            named.insert(k, g.clone());
            Ok(k)
        };
        let mut why = on_map::start_slots_refused(event, facts.starts, map);
        why.extend(on_map::resolve_ghost_names(event, &mut resolve));
        if !why.is_empty() {
            for (p, w) in why {
                self.refuse(id, &p, w);
            }
            return None;
        }
        let mut ghosts: BTreeSet<i64> = named.keys().map(|&k| i64::from(k)).collect();
        if let Some(base) = facts.base_ge_drop.and_then(|k| self.places.ref_named(CLASS_GE_DROP, k)) {
            ghosts.extend(self.events.ghost_ids_on(base));
        }
        let row = on_map::disc_row(self.events.rivals_schema(1))?;
        Some(on_map::map_row_schema(row, facts.starts, &ghosts))
    }

    fn keep_ghosts(&mut self, rows: &[Vec<i64>]) {
        let col = ef::RIVAL_COLUMNS.iter().position(|c| *c == "ghostid").unwrap_or(1);
        for g in rows.iter().filter_map(|r| r.get(col)).filter_map(|&g| u32::try_from(g).ok()) {
            let found = self.input.ghosts.iter().find(|(id, f)| f.is_ok() && on_map::ghost_key(id) == g);
            if let Some((id, Ok(facts))) = found {
                self.out.ghosts.insert(g, (id.clone(), facts.clone()));
            }
        }
    }
}
