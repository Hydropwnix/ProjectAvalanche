use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use ssx_assets::content::GameContent;
use ssx_assets::content::models::{DiscModels, model_id};
use ssx_assets::vault_db::Material;
use ssx_content::ContentId;
use ssx_content::model::write_scene::{SceneMesh, SceneNode, ScenePart, WriteScene, glb};
use ssx_content::model::{Limits, Mesh, Model};
use ssx_rules::placement::Placement;
use ssx_rules::triggers::{TriggerScope, VolumeShape};

use super::gather::Gathered;
use super::terrain::DrawnFile;
use super::{Ids, leaf};

pub struct SceneMaterial {
    pub name: String,
    pub id: Option<ContentId>,
    pub key: u32,
    pub record: Material,
    pub file: Option<String>,
}

pub trait ModelSource {
    fn model(&self, id: &ContentId) -> Option<Result<(Arc<Model>, String), String>>;
}

pub struct BaseModels<'a>(pub &'a GameContent);

impl ModelSource for BaseModels<'_> {
    fn model(&self, id: &ContentId) -> Option<Result<(Arc<Model>, String), String>> {
        match self.0.base_model(id) {
            Ok(found) => Some(Ok((found.value, found.source))),
            Err(ssx_content::LoadError::Missing(_)) => None,
            Err(e) => Some(Err(e.to_string())),
        }
    }
}

impl ModelSource for DiscModels {
    fn model(&self, id: &ContentId) -> Option<Result<(Arc<Model>, String), String>> {
        if !ssx_content::Source::has(self, id) {
            return None;
        }
        let source = ssx_content::Source::name(self).to_string();
        Some(self.decode(id).map(|m| (Arc::new(m), source)).map_err(|e| e.to_string()))
    }
}

pub struct MeshEntry {
    pub geometry: String,
    pub model: Option<ContentId>,
    pub source: Option<String>,
    pub material: Option<usize>,
}

#[derive(Default)]
pub struct ObjectEntry {
    pub meshes: Vec<MeshEntry>,
    pub mesh: Option<usize>,
    pub placed: usize,
}

pub const FILES: [(&str, &[&str]); 2] = [("glb", &["terrain", "volumes", "starts"]), ("objects.glb", &["objects"])];

pub struct BuiltFile {
    pub file: String,
    pub holds: &'static [&'static str],
    pub glb: Vec<u8>,
    pub nodes: usize,
    pub meshes: usize,
    pub primitives: usize,
    pub materials: usize,
    pub placed_vertices: u64,
    pub placed_triangles: u64,
    pub max_rotation_error: f64,
}

pub struct Built {
    pub files: Vec<BuiltFile>,
    pub materials: Vec<SceneMaterial>,
    pub material_files: Vec<(String, Vec<u8>)>,
    pub objects: Vec<ObjectEntry>,
    pub object_meshes: Vec<String>,
    pub volume_nodes: Vec<String>,
    pub drop_nodes: Vec<String>,
}

#[derive(Default)]
struct Materials {
    list: Vec<SceneMaterial>,
    by_key: BTreeMap<(u32, String), usize>,
}

impl Materials {
    fn slot(&mut self, record: &Material, ids: &Ids) -> usize {
        let at = (record.key, record.name.clone());
        if let Some(&i) = self.by_key.get(&at) {
            return i;
        }
        let id = ids.material(record.key).cloned();
        let mut name = id.as_ref().map_or_else(|| record.name.clone(), |id| leaf(id).to_string());
        if self.list.iter().any(|m| m.name == name) {
            name = format!("{name}#{:08x}", record.key);
        }
        self.list.push(SceneMaterial { name, id, key: record.key, record: record.clone(), file: None });
        self.by_key.insert(at, self.list.len() - 1);
        self.list.len() - 1
    }

    fn files(&mut self) -> Vec<(String, Vec<u8>)> {
        let mut out = Vec::new();
        for m in &mut self.list {
            let Some(id) = &m.id else { continue };
            let mut def = ssx_assets::content::objects::material_def(&m.record);
            def.name = id.path().to_string();
            if let Ok(text) = crate::export_records::material_toml(&def) {
                let path = format!("materials/{}.toml", leaf(id));
                m.file = Some(path.clone());
                out.push((path, text.into_bytes()));
            }
        }
        out
    }
}

type ObjectMesh = (String, Vec<(Arc<Mesh>, Option<usize>)>);

fn object_meshes(
    g: &Gathered,
    models: &dyn ModelSource,
    ids: &Ids,
    materials: &mut Materials,
) -> Result<(Vec<ObjectEntry>, Vec<ObjectMesh>)> {
    let mut decoded: BTreeMap<ContentId, (Arc<Mesh>, String)> = BTreeMap::new();
    let mut entries = Vec::with_capacity(g.objects.len());
    let mut parts_of: Vec<ObjectMesh> = Vec::new();
    let mut shared: BTreeMap<Vec<(ContentId, Option<usize>)>, usize> = BTreeMap::new();
    for o in &g.objects {
        let mut entry = ObjectEntry::default();
        let mut parts = Vec::new();
        let mut same = Vec::new();
        for m in o.lods.first().into_iter().flatten() {
            let model = model_id(&m.geometry);
            let material = (m.material_key != 0).then(|| materials.slot(&m.material, ids));
            let mut source = None;
            if let Some(id) = &model {
                let mesh = match decoded.get(id) {
                    Some((mesh, from)) => Some((mesh.clone(), from.clone())),
                    None => match models.model(id) {
                        None => None,
                        Some(found) => {
                            let (model, from) = found.map_err(|e| anyhow::anyhow!("{id}: {e}"))?;
                            let part = model
                                .lods
                                .first()
                                .and_then(|l| l.parts.first())
                                .with_context(|| format!("{id}: no mesh"))?;
                            decoded.insert(id.clone(), (part.mesh.clone(), from.clone()));
                            Some((part.mesh.clone(), from))
                        }
                    },
                };
                if let Some((mesh, from)) = mesh {
                    parts.push((mesh, material));
                    same.push((id.clone(), material));
                    source = Some(from);
                }
            }
            entry.meshes.push(MeshEntry { geometry: m.geometry.clone(), model, source, material });
        }
        if !parts.is_empty() {
            let next = parts_of.len();
            let at = *shared.entry(same).or_insert(next);
            if at == next {
                parts_of.push((ids.object(o.key).map_or_else(|| o.name.clone(), |id| leaf(id).to_string()), parts));
            }
            entry.mesh = Some(at);
        }
        entries.push(entry);
    }
    Ok((entries, parts_of))
}

fn hex(key: u32) -> String {
    format!("0x{key:08x}")
}

// PORT(choice): a stored rotation is written divided by its length, in f64, because glTF 2.0 wants a node's rotation
// unit (the port's validator allows |‖q‖ − 1| up to 1e-5); the disc's placements and start slots are unit to within
// 1.75e-7 (the largest error over the 61 tracks, rockies0705), the listing records the largest error per file, and
// each node's `ssx_stored` keeps the placement as stored. The console had no export; the port's renderer
// (`placement_transform`) uses the stored quaternion as is.
fn unit(q: [f32; 4]) -> Option<([f32; 4], f64)> {
    let n = q.iter().map(|&c| f64::from(c) * f64::from(c)).sum::<f64>().sqrt();
    (n.is_finite() && n > 0.0).then(|| (q.map(|c| (f64::from(c) / n) as f32), (n - 1.0).abs()))
}

fn placed(name: String, p: &Placement, error: &mut f64) -> Result<SceneNode> {
    let (rotation, e) = unit(p.rotation).with_context(|| format!("{name}: rotation {:?} has no length", p.rotation))?;
    *error = error.max(e);
    let mut n = SceneNode::named(name);
    (n.translation, n.rotation, n.scale) = (p.position, rotation, p.scale);
    Ok(n)
}

fn stored(p: &Placement) -> Value {
    json!({"scale": p.scale, "rotation": p.rotation, "position": p.position, "words": p.unk})
}

fn weights(c: &super::terrain::Chunk) -> Vec<(&'static str, &[[f32; 4]])> {
    vec![("_AVA_TERRAIN_A", &c.weights[0][..]), ("_AVA_TERRAIN_B", &c.weights[1][..])]
}

fn add(nodes: &mut Vec<SceneNode>, parent: usize, node: SceneNode) -> usize {
    nodes.push(node);
    let i = nodes.len() - 1;
    nodes[parent].children.push(i);
    i
}

pub fn build(
    track: &str,
    g: &Gathered,
    terrain: &[DrawnFile],
    models: &dyn ModelSource,
    ids: &Ids,
    limits: &Limits,
) -> Result<Built> {
    let mut materials = Materials::default();
    let (mut objects, object_parts) = object_meshes(g, models, ids, &mut materials)?;
    let mut nodes: Vec<SceneNode> = ["terrain", "objects", "volumes", "starts"].map(SceneNode::named).into();
    let mut meshes: Vec<SceneMesh<'_>> = Vec::new();
    let drop_ref = |key: u32| ids.ge_drop(key).map_or_else(|| hex(key), ToString::to_string);
    let names: Vec<&str> = terrain.iter().map(|f| f.file.as_str()).collect();
    for f in terrain {
        let slot = f.material.as_ref().map(|m| materials.slot(m, ids));
        let drops: Vec<String> = g
            .drops
            .iter()
            .filter(|d| {
                ssx_assets::terrain::select_drop_files(&names, Some(&d.terrain_files)).contains(&f.file.as_str())
            })
            .map(|d| drop_ref(d.drop.key))
            .collect();
        let material = slot.and_then(|s| materials.list[s].id.as_ref()).map(ToString::to_string);
        let mut file = SceneNode::named(f.stem.clone());
        file.extras = Some(json!({"ssx_terrain": f.file, "ssx_material": material, "ssx_drops": drops}));
        let at = add(&mut nodes, 0, file);
        for (group, gm) in &f.groups {
            let mut n = SceneNode::named(format!("{}#group{group}", f.stem));
            n.extras = Some(json!({"ssx_collision_group": group, "ssx_meshes": gm.meshes}));
            if !gm.chunks.is_empty() {
                let parts = gm.chunks.iter().map(|c| ScenePart { mesh: &c.mesh, material: slot, custom: weights(c) });
                meshes.push(SceneMesh { name: n.name.clone(), parts: parts.collect() });
                n.mesh = Some(meshes.len() - 1);
            }
            add(&mut nodes, at, n);
        }
    }
    let first_object_mesh = meshes.len();
    for (name, parts) in &object_parts {
        let parts = parts.iter().map(|(m, s)| ScenePart { mesh: m, material: *s, custom: Vec::new() });
        meshes.push(SceneMesh { name: name.clone(), parts: parts.collect() });
    }
    let (mut error, mut start_error) = (0.0f64, 0.0f64);
    for inst in &g.instances {
        let o = &g.objects[inst.object];
        let id = ids.object(o.key);
        let base = id.map_or(o.name.as_str(), leaf);
        let drops: Vec<String> = inst.drops.iter().map(|&d| drop_ref(d)).collect();
        for (k, p) in inst.placements.iter().enumerate() {
            let mut n = placed(format!("{base}#{:08x}-{k}", inst.key), p, &mut error)?;
            n.mesh = objects[inst.object].mesh.map(|k| first_object_mesh + k);
            n.extras = Some(json!({
                "ssx_object": id.map(ToString::to_string), "ssx_object_key": hex(o.key), "ssx_instance": hex(inst.key),
                "ssx_placement": k, "ssx_drops": drops, "ssx_stored": stored(p),
            }));
            add(&mut nodes, 1, n);
            objects[inst.object].placed += 1;
        }
    }
    let mut volume_nodes = Vec::with_capacity(g.volumes.len());
    for v in &g.volumes {
        let name = format!("{}#{:08x}-{}", v.name, v.instance, v.placement);
        let (rotation, _) = unit(v.rotation.to_array()).with_context(|| format!("{name}: rotation has no length"))?;
        let mut n = SceneNode::named(name.clone());
        let (shape, scale) = match v.shape {
            VolumeShape::Box { half_extents } => ("box", (half_extents * 2.0).to_array()),
            VolumeShape::Sphere { radius } => ("sphere", [radius; 3]),
        };
        (n.translation, n.rotation, n.scale) = (v.centre.to_array(), rotation, scale);
        let scope = match v.scope {
            TriggerScope::Drop(d) => drop_ref(d),
            _ => "track".to_string(),
        };
        n.extras = Some(json!({
            "ssx_volume": v.name, "ssx_shape": shape, "ssx_type": v.type_text, "ssx_groups": v.groups,
            "ssx_interacts": v.interacts, "ssx_object_key": hex(v.object), "ssx_instance": hex(v.instance),
            "ssx_placement": v.placement, "ssx_scope": scope,
        }));
        add(&mut nodes, 2, n);
        volume_nodes.push(name);
    }
    let mut drop_nodes = Vec::with_capacity(g.drops.len());
    for d in &g.drops {
        let name =
            ids.ge_drop(d.drop.key).map_or_else(|| format!("drop#{:08x}", d.drop.key), |id| leaf(id).to_string());
        let mut n = SceneNode::named(name.clone());
        n.extras = Some(json!({"ssx_ge_drop": drop_ref(d.drop.key), "ssx_at_origin": d.at_origin}));
        let at = add(&mut nodes, 3, n);
        for (i, p) in d.starts.iter().enumerate() {
            let mut slot = placed(format!("{name}#slot{i}"), p, &mut start_error)?;
            slot.extras = Some(json!({"ssx_start_slot": i, "ssx_stored": stored(p)}));
            add(&mut nodes, at, slot);
        }
        if let Some(end) = d.end {
            let mut e = SceneNode::named(format!("{name}#end"));
            e.translation = end;
            e.extras = Some(json!({"ssx_end_locator": 0}));
            add(&mut nodes, at, e);
        }
        drop_nodes.push(name);
    }
    let material_files = materials.files();
    let scene = WriteScene {
        meshes,
        nodes,
        roots: vec![0, 1, 2, 3],
        materials: materials.list.iter().map(|m| m.name.clone()).collect(),
    };
    let mut files = Vec::with_capacity(FILES.len());
    for (suffix, holds) in FILES {
        let roots: Vec<usize> =
            holds.iter().filter_map(|h| scene.nodes[..4].iter().position(|n| n.name == *h)).collect();
        let part = scene.subset(&roots).map_err(|e| anyhow::anyhow!("the scene: {e}"))?;
        let file = format!("{track}.{suffix}");
        let mut built = counted(&part, file, holds);
        built.max_rotation_error = if holds.contains(&"objects") { error } else { start_error };
        let counts = [
            ("nodes", built.nodes as u64, limits.max_items as u64),
            ("meshes", built.meshes as u64, limits.max_items as u64),
            ("materials", built.materials as u64, limits.max_items as u64),
            ("primitives", built.primitives as u64, limits.max_primitives as u64),
            ("vertices (each node's mesh once per node)", built.placed_vertices, limits.max_vertices),
            ("triangles (each node's mesh once per node)", built.placed_triangles, limits.max_triangles),
        ];
        if let Some((what, n, cap)) = counts.iter().find(|(_, n, cap)| n > cap) {
            bail!(
                "{}: holds {n} {what}, past the {cap} the model reader takes (content.md §13.3): not written ({} \
                 nodes, {} placed vertices, {} placed triangles)",
                built.file,
                built.nodes,
                built.placed_vertices,
                built.placed_triangles
            );
        }
        built.glb = glb(&part).map_err(|e| anyhow::anyhow!("{}: {e}", built.file))?;
        files.push(built);
    }
    Ok(Built {
        files,
        materials: materials.list,
        material_files,
        objects,
        object_meshes: object_parts.iter().map(|(name, _)| name.clone()).collect(),
        volume_nodes,
        drop_nodes,
    })
}

fn counted(scene: &WriteScene<'_>, file: String, holds: &'static [&'static str]) -> BuiltFile {
    let (mut placed_vertices, mut placed_triangles) = (0u64, 0u64);
    for parts in scene.nodes.iter().filter_map(|n| n.mesh).map(|m| &scene.meshes[m].parts) {
        placed_vertices += parts.iter().map(|p| p.mesh.positions.len() as u64).sum::<u64>();
        placed_triangles += parts.iter().map(|p| p.mesh.triangle_count() as u64).sum::<u64>();
    }
    BuiltFile {
        file,
        holds,
        glb: Vec::new(),
        nodes: scene.nodes.len(),
        meshes: scene.meshes.len(),
        primitives: scene.meshes.iter().map(|m| m.parts.len()).sum(),
        materials: scene.materials.len(),
        placed_vertices,
        placed_triangles,
        max_rotation_error: 0.0,
    }
}

pub struct Checked {
    pub bytes: u64,
    pub nodes: usize,
    pub reader: &'static str,
    pub parts: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub notes: usize,
    pub seconds: f64,
}

pub fn check(built: &Built, limits: &Limits) -> Result<Vec<Checked>> {
    let mut out = Vec::with_capacity(built.files.len());
    for f in &built.files {
        let started = std::time::Instant::now();
        let extras = ssx_content::map::MAX_EXTRAS_BYTES;
        let scene = ssx_content::model::scene::read_scene(&f.file, &f.glb, &(), limits, extras)
            .map_err(|e| anyhow::anyhow!("{}: the port's scene reader refuses it: {}", f.file, e.message))?;
        let mut c = Checked {
            bytes: f.glb.len() as u64,
            nodes: scene.nodes.len(),
            reader: "scene",
            parts: 0,
            vertices: 0,
            triangles: 0,
            notes: 0,
            seconds: 0.0,
        };
        if f.meshes > 0 {
            let model = ssx_content::model::decode_file(&f.file, &f.glb, &(), limits)
                .map_err(|e| anyhow::anyhow!("{}: the port's model reader refuses it: {}", f.file, e.message))?;
            c.reader = "model";
            c.parts = model.lods.iter().map(|l| l.parts.len()).sum();
            c.vertices = model.vertex_count();
            c.triangles = model.triangle_count();
            c.notes = model.notes.len();
        }
        c.seconds = started.elapsed().as_secs_f64();
        out.push(c);
    }
    Ok(out)
}
