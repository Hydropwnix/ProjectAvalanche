pub mod added;
pub mod look;
pub mod on_map;
pub mod routed;
pub mod rules;
pub mod start;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{Context, Result};
use ssx_content::data::vault::{self as vrec, FieldSpec};
use ssx_content::data::{Mode, RecordSchema, check_table};
use ssx_content::{Asset, ContentId, Kind, LoadError, Source};
use ssx_formats::attrib::collection::{self, Collection, DecodedCollection};
use ssx_formats::attrib::{RefSpec, Schema, Vault};

use super::event_fields as ef;
use super::events::Generation;

pub const CLASS_RANGE: u32 = 0x71F1_D77C;
pub const CLASS_PEAK: u32 = 0x56F1_7E20;
pub const CLASS_GE_DROP: u32 = 0x21D3_2837;
pub const KINDS: [Kind; 2] = [Kind::Peak, Kind::Range];
const ATTRIBDB: &str = "bootcache/data/xenon/attribdb/attribdb.vlt";
const SCHEMA: &str = "bootcache/data/xenon/attribdb/attribdb_schema.vlt";

pub const fn class_of(kind: Kind) -> Option<u32> {
    match kind {
        Kind::Peak => Some(CLASS_PEAK),
        Kind::Range => Some(CLASS_RANGE),
        Kind::Event | Kind::Drop => Some(super::events::CLASS_UI_DROP),
        _ => None,
    }
}

pub struct DiscPlaces {
    by_path: BTreeMap<(Kind, String), (u32, usize)>,
    pub range_fields: Vec<FieldSpec>,
    pub peak_fields: Vec<FieldSpec>,
    cols: Vec<Collection>,
    decoded: Vec<DecodedCollection>,
    index: std::collections::HashMap<(u32, u32), usize>,
    layout: BTreeMap<u32, Vec<u32>>,
    pub ui_drop_name_field: Option<(u32, u32)>,
    ref_names: BTreeMap<(u32, u32), String>,
    ref_keys: BTreeMap<String, RefSpec>,
    pub drop_points: (f64, f64),
}

impl DiscPlaces {
    pub fn load(big: &Path) -> Result<DiscPlaces> {
        let read = |rel: &str| -> Result<(Vec<u8>, Vec<u8>)> {
            let p = big.join(rel);
            Ok((ssx_rules::read::read_file(&p)?, ssx_rules::read::read_file(&p.with_extension("bin"))?))
        };
        let (svlt, sbin) = read(SCHEMA)?;
        let schema = Schema::from_vault(&Vault::parse(&svlt, &sbin)?).context("reading the schema")?;
        let (vlt, bin) = read(ATTRIBDB)?;
        let vault = Vault::parse(&vlt, &bin).context("parsing attribdb.vlt")?;
        let cols = collection::collections(&vault)?;
        let decoded = cols.iter().map(|c| c.decode(&vault, &schema)).collect::<ssx_formats::Result<Vec<_>>>()?;
        let index = collection::index(&cols);
        let classes = [(CLASS_RANGE, Kind::Range), (CLASS_PEAK, Kind::Peak)];
        let mut keys = Vec::new();
        let mut layout = BTreeMap::new();
        for (c, _) in classes {
            let class = schema.class(c).with_context(|| format!("the schema has no class 0x{c:08x}"))?;
            keys.extend(class.definitions.iter().map(|d| d.key));
            layout.insert(c, class.definitions.iter().filter(|d| d.in_layout()).map(|d| d.key).collect());
        }
        let ui = schema.class(super::events::CLASS_UI_DROP).context("the schema has no ui_drop class")?;
        layout.insert(
            super::events::CLASS_UI_DROP,
            ui.definitions.iter().filter(|d| d.in_layout()).map(|d| d.key).collect(),
        );
        let ui_drop_name_field = ui.definitions.iter().find(|d| d.key == ef::NAME_FIELD).map(|d| (d.key, d.type_hash));
        let (ids, names) = super::super::records::ids_and_names(big, &classes, &keys)?;
        let mut by_path = BTreeMap::new();
        for (i, c) in cols.iter().enumerate() {
            if let Some(id) = ids.get(&(c.class, c.key)) {
                by_path.insert((id.kind(), id.path().to_string()), (c.key, i));
            }
        }
        let ref_names = names.refs.clone();
        let ref_keys =
            ref_names.iter().map(|(&(class, collection), n)| (n.clone(), RefSpec { class, collection })).collect();
        let refs = |r: &RefSpec| ref_text(&ref_names, r);
        let field_names = |k: u32| names.fields.get(&k).cloned();
        let targets = |c: u32| names.refs.iter().filter(|((cc, _), _)| *cc == c).map(|(_, n)| n.clone()).collect();
        let n = ef::Names { fields: &field_names, refs: &refs, targets: &targets };
        let presentation = |_: u32| None;
        let specs = |c: u32, what: &str| -> Result<Vec<FieldSpec>> {
            let class = schema.class(c).with_context(|| format!("the schema has no class 0x{c:08x}"))?;
            let values: Vec<Vec<(u32, &collection::Field)>> = cols
                .iter()
                .enumerate()
                .filter(|(_, x)| x.class == c)
                .map(|(i, _)| collection::with_inherited(&cols, &decoded, &index, i))
                .collect::<ssx_formats::Result<_>>()?;
            Ok(ef::class_specs(&schema, class, &values, &n, &presentation, what))
        };
        let range_fields = specs(CLASS_RANGE, "range")?;
        let peak_fields = specs(CLASS_PEAK, "peak")?;
        let points =
            ssx_formats::rnf::DropPositions::parse(&ssx_rules::read::read_file(&big.join(rules::DROP_POSITIONS))?)
                .context("reading droppos.rnf")?;
        let drop_points = points
            .entries
            .iter()
            .flat_map(|&(_, x, y)| [f64::from(x), f64::from(y)])
            .fold(None, |r: Option<(f64, f64)>, v| Some(r.map_or((v, v), |(a, b)| (a.min(v), b.max(v)))))
            .unwrap_or((0.0, 0.0));
        Ok(DiscPlaces {
            by_path,
            range_fields,
            peak_fields,
            cols,
            decoded,
            index,
            layout,
            ui_drop_name_field,
            ref_names,
            ref_keys,
            drop_points,
        })
    }

    pub fn fields(&self, kind: Kind) -> &[FieldSpec] {
        if kind == Kind::Peak { &self.peak_fields } else { &self.range_fields }
    }

    pub fn layout_fields(&self, class: u32) -> &[u32] {
        self.layout.get(&class).map_or(&[], Vec::as_slice)
    }

    pub fn schema_of(&self, id: &ContentId) -> Option<RecordSchema> {
        self.by_path.get(&(id.kind(), id.path().to_string()))?;
        let mut rs = vrec::schema(if id.kind() == Kind::Peak { "peak" } else { "range" }, self.fields(id.kind()));
        let own = self.record(id).ok()?;
        for (name, f) in rs.fields.iter_mut() {
            f.optional = !own.contains_key(name);
        }
        Some(rs)
    }

    pub fn record(&self, id: &ContentId) -> Result<toml::Table, String> {
        let &(_, i) =
            self.by_path.get(&(id.kind(), id.path().to_string())).ok_or_else(|| format!("{id}: no such record"))?;
        let values =
            collection::with_inherited(&self.cols, &self.decoded, &self.index, i).map_err(|e| e.to_string())?;
        Ok(vrec::to_table(self.fields(id.kind()), &values, &|r| ref_text(&self.ref_names, r)))
    }

    pub fn checked(&self, id: &ContentId, table: &toml::Table) -> Result<(), String> {
        let schema = self.schema_of(id).ok_or_else(|| format!("{id}: no such record"))?;
        let problems = check_table(&schema, table, &Default::default(), Mode::Whole);
        if problems.is_empty() {
            return Ok(());
        }
        Err(problems.iter().take(8).map(|p| format!("{}: {}", p.path, p.message)).collect::<Vec<_>>().join("; "))
    }

    pub fn key_of(&self, id: &ContentId) -> Option<u32> {
        self.by_path.get(&(id.kind(), id.path().to_string())).map(|&(k, _)| k)
    }

    pub fn has_key(&self, class: u32, key: u32) -> bool {
        self.index.contains_key(&(class, key))
    }

    pub fn ref_of(&self, class: u32, s: &str) -> Option<RefSpec> {
        if s.is_empty() {
            return Some(RefSpec { class, collection: 0 });
        }
        self.ref_keys.get(s).copied().filter(|r| class == 0 || r.class == class)
    }

    pub fn ref_named(&self, class: u32, key: u32) -> Option<&str> {
        self.ref_names.get(&(class, key)).map(String::as_str)
    }

    pub fn ref_name(&self, r: &RefSpec) -> String {
        ref_text(&self.ref_names, r)
    }

    pub fn range_of_peak(&self, key: u32) -> Option<u32> {
        self.values_of(CLASS_PEAK, key)?.iter().find(|(_, f)| f.key == rules::F_PEAK_RANGE).and_then(|(_, f)| match &f
            .data
        {
            collection::FieldData::Single(ssx_formats::attrib::Value::Ref(r)) if r.collection != 0 => {
                Some(r.collection)
            }
            _ => None,
        })
    }

    pub fn peak_pictures(&self) -> std::collections::BTreeSet<String> {
        let mut out = std::collections::BTreeSet::new();
        for i in self.cols.iter().enumerate().filter(|(_, c)| c.class == CLASS_PEAK).map(|(i, _)| i) {
            let Ok(values) = collection::with_inherited(&self.cols, &self.decoded, &self.index, i) else { continue };
            for (_, f) in values.iter().filter(|(_, f)| f.key == rules::F_PEAK_PICTURE) {
                if let collection::FieldData::Single(ssx_formats::attrib::Value::Text(Some(t))) = &f.data
                    && !t.is_empty()
                {
                    out.insert(t.clone());
                }
            }
        }
        out
    }

    pub fn on_globe(&self, key: u32) -> bool {
        self.values_of(CLASS_RANGE, key).is_some_and(|v| {
            v.iter().any(|(_, f)| {
                f.key == rules::F_GLOBE
                    && matches!(&f.data, collection::FieldData::Single(ssx_formats::attrib::Value::Ref(r)) if r.collection != 0)
            })
        })
    }

    pub(crate) fn values_of(&self, class: u32, key: u32) -> Option<Vec<(u32, &collection::Field)>> {
        let &i = self.index.get(&(class, key))?;
        collection::with_inherited(&self.cols, &self.decoded, &self.index, i).ok()
    }
}

fn ref_text(names: &BTreeMap<(u32, u32), String>, r: &RefSpec) -> String {
    if r.collection == 0 {
        return String::new();
    }
    names.get(&(r.class, r.collection)).cloned().unwrap_or_else(|| format!("0x{:08x}/0x{:08x}", r.class, r.collection))
}

impl Source for DiscPlaces {
    fn name(&self) -> &str {
        ssx_content::BASE_NAMESPACE
    }

    fn has(&self, id: &ContentId) -> bool {
        KINDS.contains(&id.kind())
            && id.namespace() == ssx_content::BASE_NAMESPACE
            && self.by_path.contains_key(&(id.kind(), id.path().to_string()))
    }

    fn load(&self, id: &ContentId) -> Result<Asset, LoadError> {
        self.record(id).map(Asset::Record).map_err(|message| LoadError::Failed { id: id.clone(), message })
    }

    fn list(&self, kind: Kind) -> Vec<ContentId> {
        self.by_path
            .keys()
            .filter(|(k, _)| *k == kind)
            .filter_map(|(k, p)| ContentId::new(ssx_content::BASE_NAMESPACE, *k, p).ok())
            .collect()
    }
}

#[derive(Default)]
pub struct PlaceCache {
    pub(in crate::content) disc: OnceLock<Option<Arc<DiscPlaces>>>,
    pub(in crate::content) mounted: std::sync::atomic::AtomicBool,
    pub(in crate::content) added: Mutex<Option<(Generation, Arc<added::Added>)>>,
}
