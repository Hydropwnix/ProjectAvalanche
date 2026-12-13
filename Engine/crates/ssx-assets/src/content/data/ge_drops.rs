use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{Context, Result};
use ssx_content::data::vault::{self as vrec, FieldSpec};
use ssx_content::data::{Class, FieldType, RecordSchema, Scalar};
use ssx_content::{Asset, ContentId, Kind, LoadError, Source};
use ssx_formats::attrib::collection::{self, Collection, DecodedCollection, Field, FieldData, FieldSource};
use ssx_formats::attrib::{RefSpec, Schema, Value, Vault};
use ssx_rules::locators::{CLASS_DROP, CLASS_MESHSUBD, FIELD_DROP_MESHES, FIELD_FILE_REF, FIELD_TRACK};

use super::event_fields as ef;
use super::events::Generation;
use crate::content::store::GameContent;

const GE_ATTRIBDB: &str = "bootcache/data/xenon/attribdb/ge_attribdb.vlt";
const SCHEMA: &str = "bootcache/data/xenon/attribdb/attribdb_schema.vlt";
pub const MESHES: &str = "Meshes";
const KEPT: &str = "the disc's value, kept: a package changes a ge_drop's Meshes alone (G22); an override repeats it";

pub struct DiscGeDrops {
    by_path: BTreeMap<String, (u32, usize)>,
    pub fields: Vec<FieldSpec>,
    cols: Vec<Collection>,
    decoded: Vec<DecodedCollection>,
    index: std::collections::HashMap<(u32, u32), usize>,
    ref_names: BTreeMap<(u32, u32), String>,
    ref_keys: BTreeMap<String, RefSpec>,
}

impl DiscGeDrops {
    pub fn load(big: &Path) -> Result<DiscGeDrops> {
        let read = |rel: &str| -> Result<(Vec<u8>, Vec<u8>)> {
            let p = big.join(rel);
            Ok((ssx_rules::read::read_file(&p)?, ssx_rules::read::read_file(&p.with_extension("bin"))?))
        };
        let (svlt, sbin) = read(SCHEMA)?;
        let schema = Schema::from_vault(&Vault::parse(&svlt, &sbin)?).context("reading the schema")?;
        let (vlt, bin) = read(GE_ATTRIBDB)?;
        let vault = Vault::parse(&vlt, &bin).context("parsing ge_attribdb.vlt")?;
        let cols = collection::collections(&vault)?;
        let decoded = cols.iter().map(|c| c.decode(&vault, &schema)).collect::<ssx_formats::Result<Vec<_>>>()?;
        let index = collection::index(&cols);
        let class = schema.class(CLASS_DROP).context("the schema has no ge_drop class")?;
        let keys: Vec<u32> = class.definitions.iter().map(|d| d.key).collect();
        let (ids, names) = super::super::records::ids_and_names(big, &[(CLASS_DROP, Kind::GeDrop)], &keys)?;
        let mut by_path = BTreeMap::new();
        for (i, c) in cols.iter().enumerate() {
            if let Some(id) = ids.get(&(c.class, c.key)) {
                by_path.insert(id.path().to_string(), (c.key, i));
            }
        }
        let ref_names = names.refs.clone();
        let ref_keys =
            ref_names.iter().map(|(&(class, collection), n)| (n.clone(), RefSpec { class, collection })).collect();
        let refs = |r: &RefSpec| ref_text(&ref_names, r);
        let field_names = |k: u32| names.fields.get(&k).cloned();
        let targets = |c: u32| names.refs.iter().filter(|((cc, _), _)| *cc == c).map(|(_, n)| n.clone()).collect();
        let n = ef::Names { fields: &field_names, refs: &refs, targets: &targets };
        let sim =
            |k: u32| (k == FIELD_DROP_MESHES).then_some("the drop's terrain and collision (0x82546E48, 0x82925738)");
        let values: Vec<Vec<(u32, &collection::Field)>> = cols
            .iter()
            .enumerate()
            .filter(|(_, x)| x.class == CLASS_DROP)
            .map(|(i, _)| collection::with_inherited(&cols, &decoded, &index, i))
            .collect::<ssx_formats::Result<_>>()?;
        let mut fields = ef::class_specs(&schema, class, &values, &n, &sim, "ge_drop");
        for f in &mut fields {
            if f.key == FIELD_DROP_MESHES {
                f.name = MESHES.into();
                if let FieldType::List { min, elem, .. } = &mut f.ty {
                    *min = 1;
                    if let FieldType::Scalar(Scalar::Text { one_of, .. }) = elem.as_mut() {
                        let all: BTreeSet<String> = one_of.drain(..).chain(targets(CLASS_MESHSUBD)).collect();
                        *one_of = all.into_iter().collect();
                        f.source = format!(
                            "the disc's lists and every ge_meshsubd of the vaults ({}); the drop's own track's alone",
                            one_of.len()
                        );
                    }
                }
            } else {
                // PORT(choice): G22 lets a package set a ge_drop's Meshes alone; its other fields (its track, scene
                // instances, lighting, post-FX, titles …) keep the disc's values, which an override repeats
                // ([`DiscGeDrops::rules`]). The console reads the disc's ge_drops.
                (f.source, f.class) = (KEPT.into(), Class::Presentation);
            }
        }
        Ok(DiscGeDrops { by_path, fields, cols, decoded, index, ref_names, ref_keys })
    }

    pub fn schema_of(&self, id: &ContentId) -> Option<RecordSchema> {
        self.by_path.get(id.path())?;
        let mut rs = vrec::schema("ge_drop", &self.fields);
        for f in rs.fields.values_mut() {
            f.optional = true;
        }
        Some(rs)
    }

    pub fn record(&self, id: &ContentId) -> Result<toml::Table, String> {
        let &(_, i) = self.by_path.get(id.path()).ok_or_else(|| format!("{id}: no such record"))?;
        let values =
            collection::with_inherited(&self.cols, &self.decoded, &self.index, i).map_err(|e| e.to_string())?;
        Ok(vrec::to_table(&self.fields, &values, &|r| ref_text(&self.ref_names, r)))
    }

    pub fn key_of(&self, id: &ContentId) -> Option<u32> {
        self.by_path.get(id.path()).map(|&(k, _)| k)
    }

    pub fn id_of(&self, key: u32) -> Option<ContentId> {
        let (path, _) = self.by_path.iter().find(|(_, (k, _))| *k == key)?;
        ContentId::new(ssx_content::BASE_NAMESPACE, Kind::GeDrop, path).ok()
    }

    pub fn ref_of(&self, class: u32, s: &str) -> Option<RefSpec> {
        if s.is_empty() {
            return Some(RefSpec { class, collection: 0 });
        }
        self.ref_keys.get(s).copied().filter(|r| class == 0 || r.class == class)
    }

    pub fn track_of(&self, key: u32) -> Option<String> {
        let &i = self.index.get(&(CLASS_DROP, key))?;
        let values = collection::with_inherited(&self.cols, &self.decoded, &self.index, i).ok()?;
        let (_, f) = values.iter().find(|(_, f)| f.key == FIELD_TRACK)?;
        let FieldData::Single(Value::Ref(r)) = &f.data else { return None };
        let name = self.ref_names.get(&(r.class, r.collection))?;
        name.rsplit('/').next()?.strip_suffix("_track").map(str::to_string)
    }
}

fn ref_text(names: &BTreeMap<(u32, u32), String>, r: &RefSpec) -> String {
    if r.collection == 0 {
        return String::new();
    }
    names.get(&(r.class, r.collection)).cloned().unwrap_or_else(|| format!("0x{:08x}/0x{:08x}", r.class, r.collection))
}

impl Source for DiscGeDrops {
    fn name(&self) -> &str {
        ssx_content::BASE_NAMESPACE
    }

    fn has(&self, id: &ContentId) -> bool {
        id.kind() == Kind::GeDrop
            && id.namespace() == ssx_content::BASE_NAMESPACE
            && self.by_path.contains_key(id.path())
    }

    fn load(&self, id: &ContentId) -> Result<Asset, LoadError> {
        self.record(id).map(Asset::Record).map_err(|message| LoadError::Failed { id: id.clone(), message })
    }

    fn list(&self, kind: Kind) -> Vec<ContentId> {
        if kind != Kind::GeDrop {
            return Vec::new();
        }
        self.by_path.keys().filter_map(|p| ContentId::new(ssx_content::BASE_NAMESPACE, kind, p).ok()).collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackMeshes {
    pub track: String,
    pub records: BTreeMap<u32, String>,
}

pub fn track_meshes(big: &Path, track: &str) -> Result<TrackMeshes> {
    ssx_rules::vault_db::with_track_db_unrouted(big, track, |db| {
        let mut records = BTreeMap::new();
        for (key, _) in db.collections_of(0, CLASS_MESHSUBD) {
            let field = db.field(CLASS_MESHSUBD, key, FIELD_FILE_REF)?;
            if let Some(path) = field.and_then(|f| ssx_rules::vault_db::single_text(&f.data)) {
                records.insert(key, path.rsplit(['\\', '/']).next().unwrap_or(&path).to_owned());
            }
        }
        Ok(TrackMeshes { track: track.to_string(), records })
    })
}

impl DiscGeDrops {
    pub fn rules(
        &self,
        big: &Path,
        id: &ContentId,
        table: &toml::Table,
        meshes: &dyn Fn(&str) -> Result<TrackMeshes, String>,
    ) -> GeDropRules {
        let mut out = GeDropRules::default();
        let Ok(base) = self.record(id) else {
            out.refused.push((String::new(), format!("{id}: no such record")));
            return out;
        };
        for (k, v) in table.iter().filter(|(k, _)| *k != MESHES) {
            if base.get(k) != Some(v) {
                out.refused.push((k.clone(), format!("not settable: {KEPT}")));
            }
        }
        let Some(list) = table.get(MESHES).and_then(toml::Value::as_array) else { return out };
        let key = self.key_of(id).unwrap_or(0);
        let Some(track) = self.track_of(key) else {
            out.refused.push((MESHES.into(), format!("{id} names no track whose terrain it could take")));
            return out;
        };
        let own = match meshes(&track) {
            Ok(m) => m,
            Err(why) => {
                out.refused.push((MESHES.into(), format!("the track {track}'s vault cannot be read: {why}")));
                return out;
            }
        };
        let key_of = |text: &str| self.ref_of(CLASS_MESHSUBD, text).map(|r| r.collection);
        let fit = |files: &[String]| files_fit(big, &track, files);
        let (refused, files) = meshes_rules(list, &own, &key_of, &fit);
        out.refused.extend(refused);
        out.files = files.filter(|_| out.refused.is_empty());
        out
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GeDropRules {
    pub refused: Vec<(String, String)>,
    pub files: Option<Vec<String>>,
}

pub fn meshes_rules(
    list: &[toml::Value],
    own: &TrackMeshes,
    key_of: &dyn Fn(&str) -> Option<u32>,
    fit: &dyn Fn(&[String]) -> Result<(), String>,
) -> (Vec<(String, String)>, Option<Vec<String>>) {
    let track = &own.track;
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let mut files = Vec::new();
    for (i, v) in list.iter().enumerate() {
        let at = format!("{MESHES}[{i}]");
        let text = v.as_str().unwrap_or_default();
        let Some((key, file)) = key_of(text).and_then(|k| Some((k, own.records.get(&k)?))) else {
            let why = format!(
                "{}: not a ge_meshsubd of {track}_track.vlt; a drop's terrain is its own track's ({} records)",
                ssx_core::text::quoted(text),
                own.records.len()
            );
            out.push((at, why));
            continue;
        };
        if !seen.insert(key) {
            out.push((at, format!("{}: named twice", ssx_core::text::quoted(text))));
            continue;
        }
        files.push(file.clone());
    }
    if !out.is_empty() {
        return (out, None);
    }
    match fit(&files) {
        Ok(()) => (out, Some(files)),
        Err(why) => (vec![(MESHES.into(), why)], None),
    }
}

fn files_fit(big: &Path, track: &str, files: &[String]) -> Result<(), String> {
    let dir = ssx_rules::data_roots::track_dir(big, track).ok_or_else(|| format!("the track {track} is not there"))?;
    let pieces = crate::terrain::load_track_files(&dir, Some(files)).map_err(|e| format!("{e:#}"))?;
    if pieces.len() != files.len() {
        return Err(format!("{} of its {} terrain files are there", pieces.len(), files.len()));
    }
    crate::terrain::refined_within_budget(track, &pieces).map(|_| ())
}

#[derive(Default)]
pub struct GeDropCache {
    pub(in crate::content) disc: OnceLock<Option<Arc<DiscGeDrops>>>,
    pub(in crate::content) mounted: std::sync::atomic::AtomicBool,
    pub(in crate::content) routed: Mutex<Option<(Generation, Arc<RoutedGeDrops>)>>,
    pub(in crate::content) vaults: Mutex<Option<(Generation, Option<Arc<ssx_rules::vault_db::Routed>>)>>,
}

#[derive(Clone, Debug)]
pub struct RoutedGeDrop {
    pub id: ContentId,
    pub table: toml::Table,
    pub meshes: Field,
    pub files: Vec<String>,
}

pub type RoutedGeDrops = BTreeMap<u32, RoutedGeDrop>;

impl GameContent {
    pub fn disc_ge_drops(&self) -> Option<Arc<DiscGeDrops>> {
        self.data
            .ge_drops
            .disc
            .get_or_init(|| match DiscGeDrops::load(self.big_root()) {
                Ok(d) => Some(Arc::new(d)),
                Err(e) => {
                    self.notice(format!("content: the disc's ge_drops: {e:#}"));
                    None
                }
            })
            .clone()
    }

    pub(in crate::content) fn mount_ge_drops(&self, registry: &mut ssx_content::Registry) -> bool {
        use std::sync::atomic::Ordering::{AcqRel, Acquire};
        if !crate::content::store::provides_kind(registry, Kind::GeDrop) || self.data.ge_drops.mounted.load(Acquire) {
            return false;
        }
        let Some(d) = self.disc_ge_drops() else { return false };
        if self.data.ge_drops.mounted.swap(true, AcqRel) {
            return false;
        }
        registry.mount(ssx_content::Layer::Base, 0, Box::new(crate::content::store::Shared(d)));
        true
    }

    pub fn routed_ge_drops(&self) -> Arc<RoutedGeDrops> {
        let key = (self.generation(), self.sim_policy() as u8);
        if let Some((k, r)) =
            self.data.ge_drops.routed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            && *k == key
        {
            return r.clone();
        }
        let r = Arc::new(self.build_routed_ge_drops());
        *self.data.ge_drops.routed.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((key, r.clone()));
        r
    }

    fn build_routed_ge_drops(&self) -> RoutedGeDrops {
        let mut out = RoutedGeDrops::new();
        if !self.packages_provide(Kind::GeDrop) {
            return out;
        }
        let Some(disc) = self.disc_ge_drops() else { return out };
        let tracks: std::cell::RefCell<BTreeMap<String, Result<TrackMeshes, String>>> = Default::default();
        for id in self.changed_ids(&[Kind::GeDrop]) {
            let Some(key) = disc.key_of(&id).filter(|_| id.namespace() == ssx_content::BASE_NAMESPACE) else {
                self.notice(format!("content: {id} not added (a package changes the disc's ge_drops; it adds none)"));
                continue;
            };
            let Ok(base) = disc.record(&id) else { continue };
            let (t, source) = match self.sim_record(&id, base.clone()) {
                Ok((t, source, _)) => (t, source),
                Err(why) => {
                    self.notice(format!("content: {id} not used ({why}); the disc's values are"));
                    continue;
                }
            };
            if t == base {
                continue;
            }
            let schema = disc.schema_of(&id);
            let mut why: Vec<String> = schema
                .map(|s| ssx_content::data::check_table(&s, &t, &Default::default(), ssx_content::data::Mode::Whole))
                .unwrap_or_default()
                .iter()
                .take(8)
                .map(|p| format!("{}: {}", p.path, p.message))
                .collect();
            let mut files = None;
            if why.is_empty() {
                let meshes = |track: &str| -> Result<TrackMeshes, String> {
                    tracks
                        .borrow_mut()
                        .entry(track.to_string())
                        .or_insert_with(|| track_meshes(self.big_root(), track).map_err(|e| format!("{e:#}")))
                        .clone()
                };
                let rules = disc.rules(self.big_root(), &id, &t, &meshes);
                why.extend(rules.refused.into_iter().map(|(p, w)| format!("{p}: {w}")));
                files = rules.files;
            }
            match (why.is_empty(), disc.meshes_field(&t), files) {
                (true, Ok(meshes), Some(files)) => {
                    self.info(format!("content: {id}: from {source}"));
                    out.insert(key, RoutedGeDrop { id, table: t, meshes, files });
                }
                (true, Err(e), _) => self.notice(format!("content: {id} not used ({e}); the disc's values are")),
                (true, Ok(_), None) => {
                    self.notice(format!("content: {id} not used (it gives no Meshes list); the disc's values are"))
                }
                (false, _, _) => {
                    self.notice(format!("content: {id} not used ({}); the disc's values are", why.join("; ")))
                }
            }
        }
        out
    }
}

impl DiscGeDrops {
    fn meshes_field(&self, table: &toml::Table) -> Result<Field, String> {
        let spec = self.fields.iter().find(|f| f.key == FIELD_DROP_MESHES).ok_or("the schema has no Meshes field")?;
        let mut own: Vec<Field> = Vec::new();
        let only: toml::Table =
            table.iter().filter(|(k, _)| *k == MESHES).map(|(k, v)| (k.clone(), v.clone())).collect();
        vrec::apply(std::slice::from_ref(spec), &mut own, &only, &|c, s| self.ref_of(c, s))?;
        let mut f = own.into_iter().find(|f| f.key == FIELD_DROP_MESHES).ok_or("no Meshes to set")?;
        f.source = FieldSource::Inline;
        Ok(f)
    }
}

thread_local! {
    static ROUTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

struct Routing(bool);

impl Drop for Routing {
    fn drop(&mut self) {
        ROUTING.with(|r| r.set(self.0));
    }
}

pub fn router(big_root: &Path) -> Option<Arc<ssx_rules::vault_db::Routed>> {
    if ROUTING.with(std::cell::Cell::get) || crate::content::store::making_content() {
        return None;
    }
    GameContent::existing(big_root)?.vault_routing()
}

impl GameContent {
    pub fn vault_routing(&self) -> Option<Arc<ssx_rules::vault_db::Routed>> {
        let key = (self.generation(), self.sim_policy() as u8);
        let lock = || self.data.ge_drops.vaults.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((k, r)) = lock().as_ref()
            && *k == key
        {
            return r.clone();
        }
        let built = ssx_content::reads::paused(|| {
            let _was = Routing(ROUTING.with(|r| r.replace(true)));
            let drops = self.routed_ge_drops();
            let added = self.added_places();
            let records = self.routed_vault_records();
            (!drops.is_empty() || !added.starts.is_empty() || !records.is_empty()).then(|| {
                Arc::new(ssx_rules::vault_db::Routed {
                    generation: key.0 << 8 | u64::from(key.1),
                    drop_fields: drops.iter().map(|(&k, d)| (k, vec![d.meshes.clone()])).collect(),
                    starts: added.starts.iter().map(|(&k, (_, p))| (k, *p)).collect(),
                    records: records.iter().map(|(&at, r)| (at, r.fields.clone())).collect(),
                })
            })
        });
        *lock() = Some((key, built.clone()));
        built
    }
}

pub fn unrouted<R>(f: impl FnOnce() -> R) -> R {
    let _was = Routing(ROUTING.with(|r| r.replace(true)));
    f()
}
