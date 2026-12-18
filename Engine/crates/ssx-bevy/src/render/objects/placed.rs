use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use anyhow::Result;
use bevy::mesh::MeshTag;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use ssx_assets::content::track_packages::Usage;
use ssx_content::ContentId;

use super::load::{ObjectLod, ObjectName, ObjectsSource};
use super::lods::{ObjectLods, Parts, PlacementSlot, SpawnAssets, make_handles, spawn_entities};
use super::{LoadedObjects, MaterialHandle};
use crate::render::objects::material::ObjectMaterial;

#[derive(Resource, Default)]
pub struct ScriptModelReserve(pub usize);

#[derive(Resource, Default)]
pub struct PropModelReserve(pub usize);

#[derive(Clone, Debug, PartialEq)]
pub struct ScriptModel {
    pub key: (String, u32),
    pub version: u64,
    pub object: ContentId,
    pub transform: Transform,
    pub ao: f32,
    pub shown: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScriptLook {
    pub key: (String, u32),
    pub version: u64,
    pub object: ContentId,
    pub near: Option<(Vec3, f32)>,
    pub ao: Option<f32>,
    pub visible: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub ao: Option<f32>,
    pub visible: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ScriptObjectState {
    Loading,
    Shown,
    Failed(String),
}

#[derive(Resource, Default)]
pub struct ScriptObjects {
    pub models: Vec<ScriptModel>,
    pub props: Vec<ScriptModel>,
    pub looks: Vec<ScriptLook>,
    pub locators: Vec<(ContentId, Vec3)>,
    pub states: BTreeMap<(String, u32), (u64, ScriptObjectState)>,
    pub located: HashMap<(ContentId, [u32; 3]), Option<Transform>>,
    loads: BTreeMap<ContentId, Task<Result<LoadedObjects>>>,
    shared: BTreeMap<ContentId, Arc<SharedModel>>,
    failed: BTreeMap<(String, u32), String>,
    failed_objects: BTreeMap<ContentId, String>,
    used: Usage,
    names: Names,
}

#[derive(Default)]
enum Names {
    #[default]
    None,
    Reading(Task<Arc<Vec<Option<ContentId>>>>),
    Read(Arc<HashMap<ContentId, Vec<usize>>>),
}

pub(super) struct SharedModel {
    pub(super) lod: ObjectLod,
    parts: Vec<Vec<(usize, usize)>>,
    meshes: Vec<(Name, Handle<Mesh>)>,
    materials: Vec<MaterialHandle>,
    pub(super) opaque: Vec<Option<Handle<ObjectMaterial>>>,
    pub(super) low: Vec<Option<Handle<ObjectMaterial>>>,
    pub(super) blend: Vec<Option<Handle<ObjectMaterial>>>,
    cost: Usage,
}

pub(super) struct ScriptedModel {
    key: (String, u32),
    object: ContentId,
    pub(super) model: Arc<SharedModel>,
    pub(super) slot: PlacementSlot,
    pub(super) ao: f32,
    pub(super) shown: bool,
}

#[derive(Default)]
pub(super) struct ScriptedRegion {
    pub(super) first: usize,
    pub(super) models: Vec<Option<ScriptedModel>>,
    by_key: HashMap<(String, u32), usize>,
}

impl ScriptedRegion {
    pub(super) fn new(first: usize, reserve: usize) -> Self {
        ScriptedRegion { first, models: (0..reserve).map(|_| None).collect(), by_key: HashMap::new() }
    }
}

fn by_object(slots: &[PlacementSlot], ids: &[Option<ContentId>]) -> HashMap<ContentId, Vec<usize>> {
    let mut by: HashMap<ContentId, Vec<usize>> = HashMap::new();
    for (i, s) in slots.iter().enumerate() {
        if let Some(Some(id)) = ids.get(s.object) {
            by.entry(id.clone()).or_default().push(i);
        }
    }
    by
}

fn read_names(root: std::path::PathBuf, names: Vec<ObjectName>) -> Arc<Vec<Option<ContentId>>> {
    let content = ssx_assets::content::GameContent::of(&root);
    let index = content.disc_records().and_then(|r| r.names().ok());
    Arc::new(
        names
            .into_iter()
            .map(|n| match n {
                ObjectName::Key(k) => index.as_ref().and_then(|i| i.object(k).cloned()),
                ObjectName::Id(id) => Some(id),
                ObjectName::None => None,
            })
            .collect(),
    )
}

pub(super) fn converge(
    mut commands: Commands,
    want: Option<ResMut<ScriptObjects>>,
    lods: Option<ResMut<ObjectLods>>,
    root: Option<Res<crate::render::lighting::BigRoot>>,
    stats: Option<Res<super::ObjectStats>>,
    mut assets: SpawnAssets,
    mut transforms: Query<&mut Transform>,
) {
    let (Some(mut want), Some(mut lods), Some(root)) = (want, lods, root) else { return };
    if lods.is_added() {
        want.names = Names::None;
        want.loads.clear();
        want.shared.clear();
        want.failed.clear();
        want.failed_objects.clear();
    }
    let (want, lods) = (&mut *want, &mut *lods);
    let drawn = stats.map(|s| s.level_drawn).unwrap_or_default();
    models(&mut commands, want, lods, (&root.0, drawn), &mut assets, &mut transforms);
    looks(want, lods, &root.0);
}

fn models(
    commands: &mut Commands,
    want: &mut ScriptObjects,
    lods: &mut ObjectLods,
    (root, drawn): (&std::path::Path, Usage),
    assets: &mut SpawnAssets,
    transforms: &mut Query<&mut Transform>,
) {
    let lists = [std::mem::take(&mut want.models), std::mem::take(&mut want.props)];
    {
        let wanted: [HashMap<&(String, u32), &ScriptModel>; 2] =
            [0, 1].map(|k| lists[k].iter().map(|m| (&m.key, m)).collect());
        for (k, region) in [&mut lods.scripted, &mut lods.props].into_iter().enumerate() {
            for slot in &mut region.models {
                if slot.as_ref().is_some_and(|m| wanted[k].get(&m.key).is_none_or(|w| w.object != m.object)) {
                    let m = slot.take().expect("checked");
                    region.by_key.remove(&m.key);
                    for &(e, _) in m.slot.entities.iter().flatten() {
                        commands.entity(e).despawn();
                    }
                    info!("objects: script model {}#{} taken down", m.key.0, m.key.1);
                }
            }
        }
        let objects: BTreeSet<&ContentId> = lists.iter().flatten().map(|w| &w.object).collect();
        want.shared.retain(|o, _| objects.contains(o));
        want.loads.retain(|o, _| objects.contains(o));
        want.failed_objects.retain(|o, _| objects.contains(o));
        want.failed.retain(|k, _| wanted.iter().any(|w| w.contains_key(k)));
    }
    want.used = want.shared.values().fold(Usage::default(), |u, m| u.plus(&m.cost));
    want.states.clear();
    for (k, list) in lists.iter().enumerate() {
        for w in list {
            converge_model(commands, want, (lods, k == 1), (root, drawn), assets, transforms, w);
        }
    }
    let [models, props] = lists;
    (want.models, want.props) = (models, props);
}

fn converge_model(
    commands: &mut Commands,
    want: &mut ScriptObjects,
    (lods, props): (&mut ObjectLods, bool),
    (root, drawn): (&std::path::Path, Usage),
    assets: &mut SpawnAssets,
    transforms: &mut Query<&mut Transform>,
    w: &ScriptModel,
) {
    let region = if props { &mut lods.props } else { &mut lods.scripted };
    if let Some(m) = region.by_key.get(&w.key).and_then(|&k| region.models[k].as_mut()) {
        if m.slot.current != w.transform {
            m.slot.current = w.transform;
            (m.slot.centre, m.slot.radius) = super::lods::transform_bounds(&m.model.lod, &w.transform);
            for &(e, _) in m.slot.entities.iter().flatten() {
                if let Ok(mut t) = transforms.get_mut(e) {
                    *t = w.transform;
                }
            }
        }
        (m.ao, m.shown) = (w.ao.clamp(0.0, 1.0), w.shown);
        want.states.insert(w.key.clone(), (w.version, ScriptObjectState::Shown));
        return;
    }
    if region.models.is_empty() {
        let why = if props {
            "the level started before props could come: it holds no slots for them"
        } else {
            "the level started before a package of API level 2 ran: it holds no model slots for the scripts"
        };
        want.states.insert(w.key.clone(), (w.version, ScriptObjectState::Failed(why.into())));
        return;
    }
    if let Some(why) = want.failed.get(&w.key).or_else(|| want.failed_objects.get(&w.object)) {
        want.states.insert(w.key.clone(), (w.version, ScriptObjectState::Failed(why.clone())));
        return;
    }
    let model = match want.shared.get(&w.object) {
        Some(m) => m.clone(),
        None => {
            let done = match want.loads.get_mut(&w.object) {
                Some(task) => block_on(poll_once(task)),
                None => {
                    let source = ObjectsSource::Placed { object: w.object.clone(), budget: drawn.plus(&want.used) };
                    let root = root.to_path_buf();
                    let task = AsyncComputeTaskPool::get().spawn(async move { super::load::load_from(&root, &source) });
                    want.loads.insert(w.object.clone(), task);
                    None
                }
            };
            let Some(loaded) = done else {
                want.states.insert(w.key.clone(), (w.version, ScriptObjectState::Loading));
                return;
            };
            want.loads.remove(&w.object);
            let made = loaded.map_err(|e| format!("{e:#}")).and_then(|l| {
                match super::map::over(&drawn.plus(&want.used).plus(&l.stats.level_drawn)) {
                    Some(why) => Err(format!("{}: would bring the level to {why}", w.object)),
                    None => shared_model(l, assets, &w.object),
                }
            });
            match made {
                Ok(m) => {
                    let m = Arc::new(m);
                    want.used = want.used.plus(&m.cost);
                    want.shared.insert(w.object.clone(), m.clone());
                    m
                }
                Err(why) => {
                    info!("objects: script models of {} not placed: {why}", w.object);
                    want.failed_objects.insert(w.object.clone(), why.clone());
                    want.states.insert(w.key.clone(), (w.version, ScriptObjectState::Failed(why)));
                    return;
                }
            }
        }
    };
    let region = if props { &mut lods.props } else { &mut lods.scripted };
    match spawn_model(commands, region, w, model) {
        Ok(()) => {
            want.states.insert(w.key.clone(), (w.version, ScriptObjectState::Shown));
        }
        Err(why) => {
            info!("objects: script model {}#{} ({}) not placed: {why}", w.key.0, w.key.1, w.object);
            want.failed.insert(w.key.clone(), why.clone());
            want.states.insert(w.key.clone(), (w.version, ScriptObjectState::Failed(why)));
        }
    }
}

fn shared_model(
    mut loaded: LoadedObjects,
    assets: &mut SpawnAssets,
    object: &ContentId,
) -> Result<SharedModel, String> {
    let lod = loaded.lods.first().cloned().ok_or("not an object to draw")?;
    let parts = loaded.parts.first().cloned().unwrap_or_default();
    if parts.iter().all(Vec::is_empty) {
        return Err(format!("{object}: nothing of it is drawn"));
    }
    let cost = loaded.stats.level_drawn;
    let h = make_handles(&mut loaded, assets);
    Ok(SharedModel {
        lod,
        parts,
        meshes: h.meshes,
        materials: h.materials,
        opaque: h.opaque,
        low: h.low,
        blend: h.blend,
        cost,
    })
}

fn spawn_model(
    commands: &mut Commands,
    region: &mut ScriptedRegion,
    w: &ScriptModel,
    model: Arc<SharedModel>,
) -> Result<(), String> {
    let Some(k) = region.models.iter().position(Option::is_none) else {
        return Err(format!("the level's {} model slots of its kind are in use", region.models.len()));
    };
    let tag = MeshTag::new((region.first + k) as u32);
    let p = Parts { meshes: &model.meshes, materials: &model.materials };
    let entities = spawn_entities(commands, &model.parts, &p, w.transform, tag, false);
    let (centre, radius) = super::lods::transform_bounds(&model.lod, &w.transform);
    let slot = PlacementSlot {
        centre,
        radius,
        object: 0,
        placement: ssx_assets::track_objects::Placement {
            scale: w.transform.scale.to_array(),
            rotation: w.transform.rotation.to_array(),
            position: w.transform.translation.to_array(),
            unk: [1.0, 1.0, w.ao, 0.0, 0.0, 0.0],
        },
        current: w.transform,
        entities,
        state: None,
    };
    info!(
        "objects: script model {}#{} ({}) in slot {} ({} LODs, {} meshes)",
        w.key.0,
        w.key.1,
        w.object,
        region.first + k,
        model.parts.len(),
        model.meshes.len()
    );
    region.by_key.insert(w.key.clone(), k);
    region.models[k] = Some(ScriptedModel {
        key: w.key.clone(),
        object: w.object.clone(),
        model,
        slot,
        ao: w.ao.clamp(0.0, 1.0),
        shown: w.shown,
    });
    Ok(())
}

fn looks(want: &mut ScriptObjects, lods: &mut ObjectLods, root: &std::path::Path) {
    if want.looks.is_empty() && want.locators.is_empty() {
        if !lods.looks.is_empty() {
            lods.looks.clear();
        }
        want.located.clear();
        return;
    }
    want.located
        .retain(|(o, p), _| want.locators.iter().any(|(lo, lp)| lo == o && lp.to_array().map(f32::to_bits) == *p));
    let placements = match &mut want.names {
        Names::None => {
            let (root, names) = (root.to_path_buf(), lods.names.clone());
            want.names = Names::Reading(AsyncComputeTaskPool::get().spawn(async move { read_names(root, names) }));
            None
        }
        Names::Reading(task) => block_on(poll_once(task)).map(|ids| Arc::new(by_object(&lods.slots, &ids))),
        Names::Read(by) => Some(by.clone()),
    };
    let Some(placements) = placements else {
        for l in &want.looks {
            want.states.insert(l.key.clone(), (l.version, ScriptObjectState::Loading));
        }
        return;
    };
    want.names = Names::Read(placements.clone());
    let of = |object: &ContentId| placements.get(object).into_iter().flatten().map(|&i| (i, &lods.slots[i]));
    let mut on: HashMap<usize, Look> = HashMap::new();
    for l in &want.looks {
        let mut n = 0;
        for (i, s) in of(&l.object) {
            if l.near.is_some_and(|(p, r)| s.current.translation.distance(p) > r) {
                continue;
            }
            on.insert(i, Look { ao: l.ao.map(|a| a.clamp(0.0, 1.0)), visible: l.visible });
            n += 1;
        }
        let state = if n == 0 {
            ScriptObjectState::Failed(format!(
                "{}: no placement of it in this level{}",
                l.object,
                match l.near {
                    Some((p, r)) => format!(" within {r} m of {p}"),
                    None => String::new(),
                }
            ))
        } else {
            ScriptObjectState::Shown
        };
        want.states.insert(l.key.clone(), (l.version, state));
    }
    for (object, near) in &want.locators {
        let nearest = of(object)
            .min_by(|a, b| a.1.current.translation.distance(*near).total_cmp(&b.1.current.translation.distance(*near)))
            .map(|(_, s)| s.current);
        want.located.insert((object.clone(), near.to_array().map(f32::to_bits)), nearest);
    }
    if lods.looks != on {
        lods.looks = on;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(object: usize) -> PlacementSlot {
        PlacementSlot {
            centre: Vec3::ZERO,
            radius: 1.0,
            object,
            placement: ssx_assets::track_objects::Placement {
                scale: [1.0; 3],
                rotation: [0.0, 0.0, 0.0, 1.0],
                position: [0.0; 3],
                unk: [1.0, 1.0, 1.0, 0.0, 0.0, 0.0],
            },
            current: Transform::IDENTITY,
            entities: Vec::new(),
            state: None,
        }
    }

    #[test]
    fn a_levels_placements_are_found_by_their_objects_id_in_slot_order() {
        let id = |s: &str| ContentId::parse(s).expect("an id");
        let ids = vec![Some(id("ssx:object/a")), None, Some(id("ssx:object/b"))];
        let slots: Vec<PlacementSlot> = [0, 2, 1, 0, 7, 2, 0].into_iter().map(slot).collect();
        let by = by_object(&slots, &ids);
        assert_eq!(by.len(), 2);
        assert_eq!(by[&id("ssx:object/a")], [0, 3, 6]);
        assert_eq!(by[&id("ssx:object/b")], [1, 5]);
    }
}
