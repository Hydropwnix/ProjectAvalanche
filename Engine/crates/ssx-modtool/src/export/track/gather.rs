use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use ssx_rules::locators::{
    self, CLASS_SCENE_INSTANCE, FIELD_FILE_REF, drop_scene_instances, instance_placements, instance_refs,
    track_drop_keys, track_scene_instances,
};
use ssx_rules::triggers::{TriggerScope, TriggerVolume};

use ssx_assets::track_lighting::{Drop, disc_track_drops};
use ssx_assets::track_objects::{
    GameObject, Placement, TrackMidground, game_object, load_track_midground, load_track_proxy,
};
use ssx_assets::vault_db::{fnv1, single_text, with_track_db};

const CLASS_SPATIAL: u32 = fnv1("ge_spatialdata");

#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    pub key: u32,
    pub object: usize,
    pub placements: Vec<Placement>,
    pub drops: Vec<u32>,
}

#[derive(Clone, Debug)]
pub struct DropPlaces {
    pub drop: Drop,
    pub terrain_files: Vec<String>,
    pub starts: Vec<Placement>,
    pub at_origin: bool,
    pub end: Option<[f32; 3]>,
    pub own_instances: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spatial {
    pub key: u32,
    pub path: String,
    pub subtype: Option<String>,
}

pub struct Gathered {
    pub instances: Vec<Instance>,
    pub unreached: Vec<u32>,
    pub empty: Vec<u32>,
    pub outside: Vec<u32>,
    pub objects: Vec<GameObject>,
    pub drops: Vec<DropPlaces>,
    pub volumes: Vec<TriggerVolume>,
    pub spatial: Vec<Spatial>,
    pub midground: Option<TrackMidground>,
    pub proxy: Option<String>,
}

pub fn gather(big: &Path, track: &str) -> Result<Gathered> {
    let lighting = disc_track_drops(big, track).with_context(|| format!("{track}: its drops"))?;
    let mut g = with_track_db(big, track, |db| {
        let mut lists: Vec<((u32, u32), Option<u32>)> =
            track_scene_instances(db, track)?.into_iter().map(|i| (i, None)).collect();
        let drop_keys = track_drop_keys(db, track)?;
        let mut own = BTreeMap::new();
        for &d in &drop_keys {
            let list = drop_scene_instances(db, d)?;
            own.insert(d, list.len());
            lists.extend(list.into_iter().map(|i| (i, Some(d))));
        }
        let mut instances: Vec<Instance> = Vec::new();
        let mut at: BTreeMap<u32, usize> = BTreeMap::new();
        let mut objects: Vec<GameObject> = Vec::new();
        let mut by_object: BTreeMap<u32, usize> = BTreeMap::new();
        let mut empty = Vec::new();
        let mut outside = Vec::new();
        let held: std::collections::BTreeSet<u32> =
            db.collections_of(0, CLASS_SCENE_INSTANCE).map(|(k, _)| k).collect();
        for ((class, key), drop) in lists {
            if !held.contains(&key) {
                if !outside.contains(&key) {
                    outside.push(key);
                }
                continue;
            }
            if let Some(i) = at.get(&key).map(|&i| &mut instances[i]) {
                if let Some(d) = drop.filter(|d| !i.drops.is_empty() && !i.drops.contains(d)) {
                    i.drops.push(d);
                }
                continue;
            }
            let Some((obj, data)) = instance_refs(db, (class, key))? else {
                empty.push(key);
                continue;
            };
            let object = match by_object.get(&obj.collection) {
                Some(&o) => o,
                None => {
                    let o = game_object(db, obj.class, obj.collection)
                        .with_context(|| format!("game object {}", db.collection_name(obj.collection)))?;
                    objects.push(o);
                    by_object.insert(obj.collection, objects.len() - 1);
                    objects.len() - 1
                }
            };
            let placements = instance_placements(db, data)?;
            at.insert(key, instances.len());
            instances.push(Instance { key, object, placements, drops: drop.into_iter().collect() });
        }
        let unreached = held.iter().copied().filter(|k| !at.contains_key(k) && !empty.contains(k)).collect();
        let starts = locators::drop_starts(db, track)?;
        let origin = locators::drops_at_origin(db, track)?;
        let mut drops = Vec::new();
        for d in lighting {
            let start = starts.iter().find(|s| s.drop_key == d.key);
            let end = locators::end_locator(db, track, d.key)?.map(|v| v.to_array());
            drops.push(DropPlaces {
                terrain_files: start.map(|s| s.terrain_files.clone()).unwrap_or_default(),
                starts: start.map(|s| s.slots.clone()).unwrap_or_default(),
                at_origin: origin.contains(&d.key),
                end,
                own_instances: own.get(&d.key).copied().unwrap_or(0),
                drop: d,
            });
        }
        let mut volumes = locators::drop_trigger_volumes(db, track, None)?;
        for &d in &drop_keys {
            let all = locators::drop_trigger_volumes(db, track, Some(d))?;
            volumes.extend(all.into_iter().filter(|v| v.scope == TriggerScope::Drop(d)));
        }
        let mut spatial = Vec::new();
        for (key, _) in db.collections_of(0, CLASS_SPATIAL) {
            let path = db.field(CLASS_SPATIAL, key, FIELD_FILE_REF)?.and_then(|f| single_text(&f.data));
            spatial.push(Spatial { key, path: path.unwrap_or_default(), subtype: None });
        }
        Ok(Gathered {
            instances,
            unreached,
            empty,
            outside,
            objects,
            drops,
            volumes,
            spatial,
            midground: None,
            proxy: None,
        })
    })?;
    for s in &mut g.spatial {
        s.subtype = spatial_subtype(big, &s.path);
    }
    g.midground = load_track_midground(big, track)?;
    g.proxy = load_track_proxy(big, track)?;
    Ok(g)
}

fn spatial_subtype(big: &Path, stored: &str) -> Option<String> {
    use std::io::Read;
    let file = ssx_assets::track_objects::asset_file(big, stored)?;
    let mut head = Vec::with_capacity(8);
    std::fs::File::open(&file).ok()?.take(8).read_to_end(&mut head).ok()?;
    match head.as_slice() {
        [b'S', b'D', b'A', b'T', rest @ ..] if rest.len() == 4 && rest.iter().all(u8::is_ascii_alphanumeric) => {
            Some(String::from_utf8_lossy(rest).into_owned())
        }
        _ => Some("not an SDAT file".to_string()),
    }
}
