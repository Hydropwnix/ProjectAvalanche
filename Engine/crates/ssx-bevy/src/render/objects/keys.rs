use std::any::TypeId;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::path::Path;

use bevy::mesh::skinning::SkinnedMeshInverseBindposes;
use bevy::mesh::{MeshTag, MeshVertexAttributeId, VertexAttributeValues, VertexFormat};
use bevy::pbr::Material;
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use ssx_assets::object_mesh::ObjectMesh;
use ssx_content::material::MaterialDef;

use super::foreground::ForegroundMaterial;
use super::load::bevy_mesh;
use super::material::ObjectMaterial;
use super::specs::BuiltMaterial;
use super::specs::MaterialSpec;
use crate::render::lighting::game::GameLightAssets;
use crate::render::warm_up;
use crate::rider::material::{CharacterMaterial, CharacterShading};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartUse {
    Part,
    Board,
    Placed,
}

pub struct KeyedPart {
    label: String,
    mesh: Mesh,
    skinned: bool,
    material: MaterialSpec,
    use_: PartUse,
}

impl KeyedPart {
    pub fn new(
        big_root: &Path,
        (mesh, label): (&ObjectMesh, &str),
        material: &MaterialDef,
        skinned: bool,
        use_: PartUse,
        problems: &mut Vec<String>,
    ) -> Self {
        let spec = MaterialSpec::keyed(big_root, material, mesh.tangent_signs.is_some(), problems);
        let twin = layout_twin(mesh);
        let uv1 = match use_ {
            PartUse::Part | PartUse::Board => CharacterShading::of(&material.effect).and(twin.uv1.clone()),
            PartUse::Placed => None,
        };
        let mut out = bevy_mesh(twin);
        if let Some(uv1) = uv1 {
            out.insert_attribute(Mesh::ATTRIBUTE_UV_1, uv1);
        }
        if skinned {
            out.insert_attribute(Mesh::ATTRIBUTE_JOINT_INDEX, VertexAttributeValues::Uint16x4(vec![[0; 4]; 3]));
            out.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, vec![[1.0, 0.0, 0.0, 0.0]; 3]);
        }
        KeyedPart { label: label.to_string(), mesh: out, skinned, material: spec, use_ }
    }
}

fn placed_twin(mesh: &ObjectMesh) -> Mesh {
    bevy_mesh(layout_twin(mesh))
}

fn layout_twin(mesh: &ObjectMesh) -> ObjectMesh {
    let three = |v: [f32; 3]| vec![v; 3];
    ObjectMesh {
        name: mesh.name.clone(),
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: mesh.normals.as_ref().map(|_| three([0.0, 0.0, 1.0])),
        tangents: mesh.tangents.as_ref().map(|_| three([1.0, 0.0, 0.0])),
        tangent_signs: mesh.tangent_signs.as_ref().map(|_| vec![1.0; 3]),
        uv0: mesh.uv0.as_ref().map(|_| vec![[0.0, 0.0]; 3]),
        uv1: mesh.uv1.as_ref().map(|_| vec![[0.0, 0.0]; 3]),
        colours: mesh.colours.as_ref().map(|_| vec![[255; 4]; 3]),
        indices: vec![0, 1, 2],
        groups: Vec::new(),
        translucent: mesh.translucent,
        bounds: None,
        skin: None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DrawKey {
    material: TypeId,
    data: u64,
    alpha: u8,
    depth_bias: u32,
    method: String,
    transmission: bool,
    layout: Vec<(MeshVertexAttributeId, VertexFormat)>,
    shadow_caster: bool,
    wanted: Option<u64>,
}

impl DrawKey {
    pub fn of<M: Material>(mesh: &Mesh, material: &M, shadow_caster: bool) -> Self
    where
        <M as AsBindGroup>::Data: Hash,
    {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        material.bind_group_data().hash(&mut h);
        let alpha = match material.alpha_mode() {
            AlphaMode::Opaque => 0,
            AlphaMode::Mask(_) => 1,
            AlphaMode::Blend => 2,
            AlphaMode::Premultiplied => 3,
            AlphaMode::AlphaToCoverage => 4,
            AlphaMode::Add => 5,
            AlphaMode::Multiply => 6,
        };
        let mut layout: Vec<_> = mesh.attributes().map(|(a, _)| (a.id, a.format)).collect();
        layout.sort_by_key(|(id, _)| *id);
        DrawKey {
            material: TypeId::of::<M>(),
            data: h.finish(),
            alpha,
            depth_bias: material.depth_bias().to_bits(),
            method: format!("{:?}", material.opaque_render_method()),
            transmission: material.reads_view_transmission_texture(),
            layout,
            shadow_caster,
            wanted: None,
        }
    }

    pub fn wanting(mut self, hook: Option<u64>) -> Self {
        self.wanted = hook;
        self
    }
}

#[derive(bevy::ecs::system::SystemParam)]
pub struct KeyAssets<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    objects: ResMut<'w, Assets<ObjectMaterial>>,
    foreground: ResMut<'w, Assets<ForegroundMaterial>>,
    characters: ResMut<'w, Assets<CharacterMaterial>>,
    bindposes: ResMut<'w, Assets<SkinnedMeshInverseBindposes>>,
    light: Res<'w, GameLightAssets>,
    post: Option<Res<'w, crate::render::post::PostSettings>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drawn {
    pub keys: usize,
    pub draws: usize,
}

pub fn spawn(commands: &mut Commands, a: &mut KeyAssets, parts: &[KeyedPart], seen: &mut HashSet<DrawKey>) -> Drawn {
    let mut drawn = Drawn::default();
    let images = [a.light.white.clone()];
    let ldr = a.post.is_some();
    for p in parts {
        let mut materials = Vec::new();
        if p.material.character.is_some() || p.use_ == PartUse::Board {
            materials.push(Built::Character(Box::new(p.material.character_material(&images, &a.light))));
        } else {
            materials.push(match p.material.material(&images, &a.light) {
                BuiltMaterial::Object(m) => Built::Object(m),
                BuiltMaterial::Foreground(m) => Built::Foreground(m),
            });
            if p.use_ == PartUse::Placed {
                for (blend, ldr) in [(false, false), (true, ldr)] {
                    let low = p.material.low_material(&images, &a.light, blend, ldr);
                    materials.extend(low.map(|m| Built::Object(Box::new(m))));
                }
            }
        }
        let mut mesh: Option<Handle<Mesh>> = None;
        let mut skin: Option<Handle<SkinnedMeshInverseBindposes>> = None;
        for m in materials {
            let key = match &m {
                Built::Object(m) => DrawKey::of(&p.mesh, &**m, true),
                Built::Foreground(m) => DrawKey::of(&p.mesh, &**m, true),
                Built::Character(m) => DrawKey::of(&p.mesh, &**m, true),
            };
            drawn.keys += 1;
            if !seen.insert(key.wanting(p.material.hook)) {
                continue;
            }
            drawn.draws += 1;
            let mesh = mesh.get_or_insert_with(|| a.meshes.add(p.mesh.clone())).clone();
            let name = Name::new(format!("warm-up key: {}", p.label));
            let e = match m {
                Built::Object(m) => {
                    let m = a.objects.add(*m);
                    commands.spawn((name, Mesh3d(mesh), MeshMaterial3d(m), MeshTag::new(0))).id()
                }
                Built::Foreground(m) => commands.spawn((name, Mesh3d(mesh), MeshMaterial3d(a.foreground.add(*m)))).id(),
                Built::Character(m) => commands.spawn((name, Mesh3d(mesh), MeshMaterial3d(a.characters.add(*m)))).id(),
            };
            if p.skinned {
                let one = || SkinnedMeshInverseBindposes::from(vec![Mat4::IDENTITY]);
                let inverse = skin.get_or_insert_with(|| a.bindposes.add(one())).clone();
                warm_up::skin(commands, e, inverse, 1);
            } else {
                commands.entity(e).insert(warm_up::draw());
            }
        }
    }
    drawn
}

enum Built {
    Object(Box<ObjectMaterial>),
    Foreground(Box<ForegroundMaterial>),
    Character(Box<CharacterMaterial>),
}

// PORT(choice): of the package objects the mounted packages provide, the first 256 (by id) are reduced to keys with the
// disc's 640 game objects (each a package model decoded in full for its streams, as its placement would); a script
// that places one of the others has its pipelines made then. The console had no scripts.
const MAX_PACKAGE_OBJECTS: usize = 256;

struct Placeable {
    root: std::path::PathBuf,
    generation: u64,
    parts: std::sync::Arc<Vec<KeyedPart>>,
}

static PLACEABLE: std::sync::Mutex<Option<Placeable>> = std::sync::Mutex::new(None);

pub fn placeable(big_root: &Path) -> std::sync::Arc<Vec<KeyedPart>> {
    let content = ssx_assets::content::GameContent::of(big_root);
    let generation = content.generation();
    let mut cache = PLACEABLE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(p) = cache.as_ref().filter(|p| p.root == big_root && p.generation == generation) {
        return p.parts.clone();
    }
    let parts = std::sync::Arc::new(placeable_parts(big_root, &content));
    *cache = Some(Placeable { root: big_root.to_path_buf(), generation, parts: parts.clone() });
    parts
}

fn placeable_parts(big_root: &Path, content: &ssx_assets::content::GameContent) -> Vec<KeyedPart> {
    use ssx_assets::content::track_packages::{MeshPass, Usage};
    let start = std::time::Instant::now();
    let mut ids: std::collections::BTreeSet<ssx_content::ContentId> = content
        .disc_object_ids()
        .unwrap_or_else(|e| {
            warn!("placeable keys: the disc's objects are not named: {e}");
            Vec::new()
        })
        .into_iter()
        .collect();
    let disc = ids.len();
    let listed = content.with_registry(|r| r.list(ssx_content::Kind::Object));
    let packaged: Vec<_> = listed.into_iter().filter(|id| id.namespace() != ssx_content::BASE_NAMESPACE).collect();
    if packaged.len() > MAX_PACKAGE_OBJECTS {
        info!("placeable keys: {} package objects, the first {MAX_PACKAGE_OBJECTS} reduced", packaged.len());
    }
    ids.extend(packaged.into_iter().take(MAX_PACKAGE_OBJECTS));
    let mut gather = super::gather::Gather::default();
    let mut stats = super::ObjectStats::default();
    let none = MeshPass::default();
    let mut pairs = std::collections::BTreeSet::new();
    let mut failed = 0;
    for id in &ids {
        let disc = id.namespace() == ssx_content::BASE_NAMESPACE
            && content.with_registry(|r| r.winner(id).is_none_or(|m| m.layer == ssx_content::Layer::Base));
        let parts = if disc {
            content.disc_game_object(id).map(|o| gather.disc_object(content, &none, &o, &mut stats))
        } else {
            super::map::placed_object(&mut gather, content, id, (&none, Usage::default()), &mut stats).map(|(o, _)| o)
        };
        match parts {
            Ok(o) => pairs.extend(o.lods.iter().flatten().copied()),
            Err(_) => failed += 1,
        }
    }
    let gathered = start.elapsed().as_secs_f32();
    let twins = super::load::parallel_map(&gather.meshes, |job| match job {
        super::gather::MeshJob::Disc { id, label } => {
            let found = content.base_model(id).ok()?;
            let mesh = &found.value.lods.first().and_then(|l| l.parts.first())?.mesh;
            Some((placed_twin(mesh), label.clone()))
        }
        super::gather::MeshJob::Ready { mesh, label } => Some((placed_twin(mesh), label.clone())),
    });
    let read = start.elapsed().as_secs_f32();
    let mut problems = Vec::new();
    let mut specs = std::collections::HashMap::new();
    let mut parts = Vec::new();
    for (mesh, material) in pairs {
        let Some((twin, label)) = &twins[mesh] else { continue };
        let spec = specs.entry(material).or_insert_with(|| {
            let (def, sign) = &gather.materials[material];
            MaterialSpec::keyed(big_root, def, *sign, &mut problems)
        });
        let (label, mesh, material) = (label.clone(), twin.clone(), spec.clone());
        parts.push(KeyedPart { label, mesh, skinned: false, material, use_: PartUse::Placed });
    }
    info!(
        "placeable keys: {} objects ({disc} of the disc, {failed} not drawable), {} parts, {} meshes, {} materials in \
         {:.2} s (gathered {gathered:.2} s, meshes read {read:.2} s)",
        ids.len(),
        parts.len(),
        twins.len(),
        specs.len(),
        start.elapsed().as_secs_f32()
    );
    parts
}

static WANTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PREFETCHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn placeable_wanted() -> bool {
    WANTED.load(std::sync::atomic::Ordering::Acquire)
}

pub(super) fn follow_reserves(
    models: Res<super::ScriptModelReserve>,
    props: Res<super::PropModelReserve>,
    root: Option<Res<crate::render::lighting::BigRoot>>,
) {
    let wanted = models.0 > 0 || props.0 > 0;
    WANTED.store(wanted, std::sync::atomic::Ordering::Release);
    if let (true, Some(root)) = (wanted, root) {
        prefetch(&root.0);
    }
}

pub fn prefetch(big_root: &Path) {
    let Some(content) = ssx_assets::content::GameContent::existing(big_root) else { return };
    let generation = content.generation();
    let made = PLACEABLE
        .try_lock()
        .ok()
        .is_none_or(|c| c.as_ref().is_some_and(|p| p.root == big_root && p.generation == generation));
    if made || PREFETCHING.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let root = big_root.to_path_buf();
    bevy::tasks::AsyncComputeTaskPool::get()
        .spawn(async move {
            placeable(&root);
            PREFETCHING.store(false, std::sync::atomic::Ordering::Release);
        })
        .detach();
}

// PORT(choice): a level that reserves model slots for the scripts or the props draws, at its start, one warm-up draw for
// each pipeline key of every object a script may place ([`placeable`]: its parts with the low-LOD variants). Round pipe2
// measured on main a script's model first placed mid-ride asking 3 pipelines (tree_fir_a's foliage cutout, 15 ms each).
// The console had no scripts.
pub(super) fn warm_placeable(
    mut commands: Commands,
    mut pending: ResMut<super::PendingObjects>,
    (models, props): (Res<super::ScriptModelReserve>, Res<super::PropModelReserve>),
    mut assets: KeyAssets,
) {
    let Some(parts) = pending.0.as_mut().and_then(|l| l.placeable.take()) else { return };
    if models.0 == 0 && props.0 == 0 {
        return;
    }
    let mut seen = HashSet::new();
    let drawn = spawn(&mut commands, &mut assets, &parts, &mut seen);
    info!(
        "placeable keys: {} parts, {} distinct pipeline keys, {} warm-up draws",
        parts.len(),
        seen.len(),
        drawn.draws
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(mesh: &Mesh) -> Vec<(MeshVertexAttributeId, VertexFormat)> {
        let mut l: Vec<_> = mesh.attributes().map(|(a, _)| (a.id, a.format)).collect();
        l.sort_by_key(|(id, _)| *id);
        l
    }

    fn mesh_with(streams: u32) -> ObjectMesh {
        let has = |bit: u32| streams & (1 << bit) != 0;
        let four = |v| has(0).then(|| vec![v; 4]);
        ObjectMesh {
            name: "part".to_string(),
            positions: vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [2.0, 2.0, 1.0]],
            normals: four([0.0, 0.0, 1.0]),
            tangents: has(1).then(|| vec![[1.0, 0.0, 0.0]; 4]),
            tangent_signs: (has(1) && has(2)).then(|| vec![-1.0, 1.0, 1.0, -1.0]),
            uv0: has(3).then(|| vec![[0.5, 0.5]; 4]),
            uv1: has(4).then(|| vec![[0.25, 0.75]; 4]),
            colours: has(5).then(|| vec![[1, 2, 3, 4]; 4]),
            indices: vec![0, 1, 2, 2, 1, 3],
            translucent: streams & 1 == 1,
            ..ObjectMesh::default()
        }
    }

    #[test]
    fn a_twin_has_its_meshs_vertex_layout() {
        for streams in 0..64 {
            let mesh = mesh_with(streams);
            let twin = layout_twin(&mesh);
            assert_eq!(twin.positions.len(), 3, "one triangle");
            assert_eq!(twin.translucent, mesh.translucent);
            assert_eq!(layout(&bevy_mesh(twin)), layout(&bevy_mesh(mesh)), "streams {streams:#08b}");
        }
    }

    #[test]
    fn keys_tell_apart_what_specialises_a_pipeline() {
        let mesh = bevy_mesh(layout_twin(&mesh_with(0b1001)));
        let plain = StandardMaterial::default();
        let key = |m: &StandardMaterial| DrawKey::of(&mesh, m, true);
        let textured = StandardMaterial { base_color_texture: Some(Handle::default()), ..default() };
        assert_eq!(key(&plain), key(&textured), "a texture keys no pipeline");
        let masked = StandardMaterial { alpha_mode: AlphaMode::Mask(0.5), ..default() };
        assert_ne!(key(&plain), key(&masked));
        let two_sided = StandardMaterial { cull_mode: None, ..default() };
        assert_ne!(key(&plain), key(&two_sided));
        let no_uv = bevy_mesh(layout_twin(&mesh_with(0b0001)));
        assert_ne!(key(&plain), DrawKey::of(&no_uv, &plain, true), "a layout without UV 0");
        assert_ne!(key(&plain), DrawKey::of(&mesh, &plain, false), "not a shadow caster");
        assert_ne!(key(&plain), key(&plain).wanting(Some(7)));
        assert_eq!(key(&plain).wanting(Some(7)), key(&textured).wanting(Some(7)));
    }
}
