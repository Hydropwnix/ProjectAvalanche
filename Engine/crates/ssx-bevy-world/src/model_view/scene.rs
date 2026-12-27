use bevy::asset::RenderAssetUsages;
use bevy::camera::{Hdr, RenderTarget};
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::ecs::system::SystemParam;
use bevy::light::cluster::ClusterConfig;
use bevy::mesh::skinning::SkinnedMeshInverseBindposes;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
use bevy::render::storage::ShaderBuffer;
use bevy::render::view::NoIndirectDrawing;
use ssx_assets::character::Srt;
use ssx_assets::rig_anim::RigClip;

use super::caps::SubjectCost;
use super::gpu::ViewParts;
use super::layer;
use super::load::{Loaded, Rig};
use super::spec::Orbit;
use crate::rider::anim::{JointRecord, world_records};
use crate::rider::skin::{PartAssets, spawn_parts};
use ssx_bevy_core::model_view::ModelViewCamera;
use ssx_bevy_render::lighting::game::GameLightAssets;
use ssx_bevy_render::materials::character::CharacterMaterial;
use ssx_bevy_render::objects::MaterialHandle;
use ssx_bevy_render::objects::foreground::ForegroundMaterial;
use ssx_bevy_render::objects::material::ObjectMaterial;

const CAMERA_ORDER: isize = -100;
// PORT(choice): a view (and a render) shows only once the render world has found its meshes, textures and pipelines
// ready for three frames in a row (the render world runs up to two frames behind), so a half-loaded subject is never
// drawn or read back; the console had no model view.
pub(super) const READY_FRAMES: u32 = 3;

#[derive(SystemParam)]
pub(super) struct SceneAssets<'w> {
    pub images: ResMut<'w, Assets<Image>>,
    pub meshes: ResMut<'w, Assets<Mesh>>,
    pub characters: ResMut<'w, Assets<CharacterMaterial>>,
    pub objects: ResMut<'w, Assets<ObjectMaterial>>,
    pub foreground: ResMut<'w, Assets<ForegroundMaterial>>,
    pub bindposes: ResMut<'w, Assets<SkinnedMeshInverseBindposes>>,
    pub buffers: ResMut<'w, Assets<ShaderBuffer>>,
}

pub(super) struct Shared {
    light: GameLightAssets,
    blank: Handle<Image>,
    frame: Handle<ShaderBuffer>,
}

impl Shared {
    pub fn new(a: &mut SceneAssets) -> Shared {
        let light = GameLightAssets::standalone(&mut a.images, Default::default(), "model view".into());
        let blank = a.images.add(ssx_bevy_render::lighting::local::unlit_textures());
        let frame = ssx_bevy_render::materials::character::idle_frame_bytes().to_vec();
        let frame = a.buffers.add(ShaderBuffer::new(frame, RenderAssetUsages::RENDER_WORLD));
        Shared { light, blank, frame }
    }
}

pub(super) struct Scene {
    pub camera: Entity,
    pub root: Entity,
    pub parts: Vec<Entity>,
    pub nodes: Vec<Entity>,
    pub rig: Option<Rig>,
    pub clip: Option<RigClip>,
    pub pose: Vec<Srt>,
    pub records: Vec<JointRecord>,
    pub bounds: (Vec3, Vec3),
    pub cost: SubjectCost,
    pub target: Handle<Image>,
    pub size: UVec2,
    pub shown: Option<(Handle<Image>, UVec2)>,
    pub images: Vec<AssetId<Image>>,
    pub ready_frames: u32,
    pub serial: u64,
    pub drawn_as: Option<(Orbit, UVec2)>,
    pub materials: Vec<AssetId<CharacterMaterial>>,
    pub objects: Vec<AssetId<ObjectMaterial>>,
    pub settling: bool,
    _buffers: [Handle<ShaderBuffer>; 2],
}

impl Scene {
    pub fn shown(&self) -> bool {
        self.shown.is_some()
    }

    pub fn current(&self) -> bool {
        self.shown.as_ref().is_some_and(|(h, _)| h.id() == self.target.id())
    }

    pub fn count_ready(&mut self, ready: bool) {
        self.ready_frames = if ready { self.ready_frames.saturating_add(1) } else { 0 };
        if self.ready_frames >= READY_FRAMES && !self.current() {
            self.shown = Some((self.target.clone(), self.size));
        }
    }

    pub fn held(&self) -> u64 {
        let previous =
            self.shown.as_ref().filter(|_| !self.current()).map_or(0, |(_, s)| super::caps::target_bytes(*s));
        super::caps::target_bytes(self.size).saturating_add(previous).saturating_add(self.cost.gpu_bytes())
    }

    pub fn despawn(self, commands: &mut Commands) {
        commands.entity(self.root).try_despawn();
        commands.entity(self.camera).try_despawn();
    }
}

pub(super) fn target_image(size: UVec2) -> Image {
    let extent = Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 };
    let mut image =
        Image::new_uninit(extent, TextureDimension::D2, TextureFormat::Rgba8Unorm, RenderAssetUsages::RENDER_WORLD);
    image.texture_descriptor.usage =
        TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_SRC;
    image
}

fn record_transform(r: &JointRecord) -> Transform {
    Transform { translation: r.p, rotation: r.q, scale: r.s }
}

pub(super) fn spawn(
    commands: &mut Commands,
    a: &mut SceneAssets,
    shared: &Shared,
    slot: usize,
    mut loaded: Loaded,
    size: UVec2,
) -> Scene {
    let layers = layer(slot);
    let usage = RenderAssetUsages::RENDER_WORLD;
    let level_light = a.buffers.add(ShaderBuffer::new(std::mem::take(&mut loaded.light.level_light), usage));
    let local = a.buffers.add(ShaderBuffer::new(std::mem::take(&mut loaded.light.local_lights), usage));
    let light = GameLightAssets { uniform: loaded.light.uniform, ..shared.light.clone() };
    let root =
        commands.spawn((Name::new(format!("model view {slot}")), Transform::default(), Visibility::default())).id();
    let (nodes, pose) = match &loaded.rig {
        Some(rig) => {
            let records = world_records(&rig.graph, &rig.bind, Vec3::ZERO);
            let nodes = (rig.graph.nodes.iter().zip(&records))
                .map(|(n, r)| commands.spawn((Name::new(n.name.clone()), record_transform(r), ChildOf(root))).id())
                .collect();
            (nodes, rig.bind.clone())
        }
        None => (Vec::new(), Vec::new()),
    };
    let mut images: Vec<AssetId<Image>> = Vec::new();
    for p in &mut loaded.skinned {
        images.extend(p.part_mut().add_images(&mut a.images).iter().map(Handle::id));
        images.extend(p.add_look_mask(&mut a.images).map(|h| h.id()));
    }
    for p in &mut loaded.statics {
        images.extend(p.add_images(&mut a.images).iter().map(Handle::id));
    }
    let mut pa = PartAssets {
        meshes: &mut a.meshes,
        images: &mut a.images,
        light: &light,
        objects: &mut a.objects,
        foreground: &mut a.foreground,
        characters: &mut a.characters,
        bindposes: &mut a.bindposes,
    };
    let spawned = spawn_parts(commands, root, &nodes, std::mem::take(&mut loaded.skinned), &mut pa, None);
    let (mut parts, mut characters, mut others) =
        (spawned.entities, spawned.character_materials, spawned.other_materials);
    for p in std::mem::take(&mut loaded.statics) {
        let base = (loaded.place, ChildOf(root));
        if p.is_character() {
            let (mesh, m) = p.add_character(pa.meshes, pa.images, &light, pa.characters);
            parts.push(commands.spawn((base, Mesh3d(mesh), MeshMaterial3d(m.clone()))).id());
            characters.push(m);
            continue;
        }
        let (mesh, m) = p.add(pa.meshes, pa.images, &light, pa.objects, pa.foreground);
        let mut e = commands.spawn((base, Mesh3d(mesh)));
        match &m {
            MaterialHandle::Object(h) => e.insert(MeshMaterial3d(h.clone())),
            MaterialHandle::Foreground(h) => e.insert(MeshMaterial3d(h.clone())),
        };
        parts.push(e.id());
        others.push(m);
    }
    for &e in &parts {
        commands.entity(e).insert(layers.clone());
    }
    for h in &characters {
        if let Some(mut m) = a.characters.get_mut(h) {
            m.extension.level_light = level_light.clone();
            m.extension.local_lights = local.clone();
            m.extension.local_light_textures = shared.blank.clone();
            m.extension.frame = shared.frame.clone();
        }
    }
    for m in &others {
        match m {
            MaterialHandle::Object(h) => {
                if let Some(mut m) = a.objects.get_mut(h) {
                    m.extension.light = loaded.light.uniform;
                    m.extension.local_lights = local.clone();
                    m.extension.local_light_textures = shared.blank.clone();
                }
            }
            MaterialHandle::Foreground(h) => {
                if let Some(mut m) = a.foreground.get_mut(h) {
                    m.extension.light = level_light.clone();
                }
            }
        }
    }
    let target = a.images.add(target_image(size));
    // PORT(choice): a view's camera draws HDR with 4× multisampling over a clear (transparent) background, on render
    // layers of its own (no level object, light, shadow, sky or particle of the game's reaches it), and its resolve
    // writes straight alpha, so the UI or a package's image composites the subject's edges. Like the level camera
    // (`camera::spawn_camera`) it draws directly with CPU culling and clusters no lights (`NoIndirectDrawing`,
    // `ClusterConfig::None`): on Bevy 0.20's GPU-driven path two views cost, in a traced alps ride, 0.6 ms a frame of
    // bin and instance-buffer writes, 0.6 ms of GPU preprocessing and 0.5 ms of clustering the level's (unused) lights.
    // The game draws its scene without multisampling (FXAA after the tone map) and over its sky, and had no model view.
    let camera = commands
        .spawn((
            Name::new(format!("model view {slot} camera")),
            Camera3d::default(),
            Camera {
                order: CAMERA_ORDER - slot as isize,
                clear_color: ClearColorConfig::Custom(Color::NONE),
                ..default()
            },
            RenderTarget::Image(target.clone().into()),
            (Hdr, Msaa::Sample4, Tonemapping::None, DebandDither::Disabled),
            Projection::Perspective(PerspectiveProjection::default()),
            Transform::default(),
            (layers, ModelViewCamera, loaded.light.tone, ViewParts::default()),
            (NoIndirectDrawing, ClusterConfig::None),
        ))
        .id();
    Scene {
        camera,
        root,
        parts,
        nodes,
        rig: loaded.rig,
        clip: loaded.clip,
        pose,
        records: Vec::new(),
        bounds: loaded.bounds,
        cost: loaded.cost,
        target,
        size,
        shown: None,
        images,
        ready_frames: 0,
        serial: 1,
        drawn_as: None,
        materials: characters.iter().map(Handle::id).collect(),
        objects: others
            .iter()
            .filter_map(|m| match m {
                MaterialHandle::Object(h) => Some(h.id()),
                MaterialHandle::Foreground(_) => None,
            })
            .collect(),
        settling: false,
        _buffers: [level_light, local],
    }
}
