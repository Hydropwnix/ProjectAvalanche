use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use bevy::camera::visibility::{DynamicSkinnedMeshBounds, RenderLayers};
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::prelude::{
    AlphaMode, Assets, ChildOf, Commands, Component, Entity, Handle, Image, Mat4, Mesh, Mesh3d, MeshMaterial3d, Name,
    Quat, Query, Resource, Transform, Vec3, Visibility,
};
use ssx_assets::character::{Character, Loadout, PartLook, PartMaterial, Srt, model_matrix};
use ssx_assets::content::characters::dress::{DressRequest, dress};
use ssx_assets::texture_slots;
use ssx_assets::track_lights::SceneLight;
use ssx_formats::crsf::SceneGraph;

use crate::rider::anim::{JointRecord, RiderAnimation, world_records};
use crate::rider::look::LookHook;
use ssx_bevy_render::lighting::game::GameLightAssets;
use ssx_bevy_render::materials::character::CharacterMaterial;
use ssx_bevy_render::objects::foreground::ForegroundMaterial;
use ssx_bevy_render::objects::material::ObjectMaterial;
use ssx_bevy_render::objects::{LoadedPart, MaterialHandle, part_from_mesh};

pub(crate) struct SkinnedPart {
    slot: String,
    diffuse: Option<ssx_content::ContentId>,
    wingsuit: bool,
    look: Option<ItemLookPart>,
    part: LoadedPart,
    palette: Vec<usize>,
    inverse_binds: Vec<Mat4>,
}

impl SkinnedPart {
    pub(crate) fn part(&self) -> &LoadedPart {
        &self.part
    }

    pub(crate) fn part_mut(&mut self) -> &mut LoadedPart {
        &mut self.part
    }

    pub(crate) fn add_look_mask(&mut self, images: &mut Assets<Image>) -> Option<Handle<Image>> {
        let l = self.look.as_mut()?;
        if let Some(image) = l.image.take() {
            l.mask = Some(images.add(image));
        }
        l.mask.clone()
    }

    pub(crate) fn look_mask_bytes(&self) -> u64 {
        let image = self.look.as_ref().and_then(|l| l.image.as_ref());
        image.map_or(0, |i| u64::from(i.width()) * u64::from(i.height()) * 4)
    }
}

pub(crate) struct ItemLookPart {
    look: PartLook,
    image: Option<Image>,
    mask: Option<Handle<Image>>,
}

impl ItemLookPart {
    fn read(big_root: &Path, look: PartLook, label: &str, problems: &mut Vec<String>) -> Self {
        let image = look.mask.as_ref().and_then(|id| {
            let read = crate::rider::look::load_mask(&ssx_assets::content::GameContent::of(big_root), id);
            read.map_err(|e| problems.push(format!("{label}: {}'s look's mask not drawn: {e}", look.item))).ok()
        });
        ItemLookPart { look, image, mask: None }
    }

    fn bake(&mut self, m: &mut CharacterMaterial, slot: u32, images: &mut Assets<Image>) -> Option<LookHook> {
        if let Some(image) = self.image.take() {
            self.mask = Some(images.add(image));
        }
        let l = &self.look;
        let hook = match (&l.values.hook, &l.hook) {
            (Some(file), Some(Ok(text))) => Some((file.as_str(), text)),
            _ => None,
        };
        let applied = crate::rider::look::apply(m, &l.values, hook, self.mask.clone(), slot);
        LookHook::of(&applied, l.item.package())
    }

    fn summary(&self) -> String {
        let l = &self.look;
        let hook = match (&l.values.hook, &l.hook) {
            (Some(file), Some(Ok(_))) => format!("hook {file}"),
            (Some(file), Some(Err(why))) => format!("hook {file} not drawn ({why})"),
            _ => "no hook".to_string(),
        };
        let mask = match (&l.mask, self.image.is_some() || self.mask.is_some()) {
            (Some(id), true) => format!("mask {id}"),
            (Some(id), false) => format!("mask {id} not drawn"),
            (None, _) => "no mask".to_string(),
        };
        let v = &l.values;
        format!("{}: whole {:?}, parts {:?}, {hook}, {mask}", l.item, v.whole, v.parts)
    }
}

pub struct LoadedRider {
    pub summary: String,
    rig: SceneGraph,
    bind: Vec<Srt>,
    board: usize,
    parts: Vec<SkinnedPart>,
    anim: RiderAnimation,
    gear_lights: Vec<GearLight>,
    source: (PathBuf, Option<String>, DressRequest),
    loadout: Loadout,
    pub riders: Option<ssx_assets::content::characters::budget::RiderLooks>,
    pub problems: Vec<String>,
    pub load_secs: f32,
}

#[derive(Clone, Debug)]
pub struct GearLight {
    pub slot: String,
    pub group: String,
    joint: usize,
    local: JointRecord,
    pub light: SceneLight,
}

pub fn load_rider(big_root: &Path, track: Option<&str>, req: &DressRequest, on_foot: bool) -> Result<LoadedRider> {
    let start = Instant::now();
    let name = req.stand_in.as_str();
    let character = dress(big_root, track, req, &Loadout::default())?;
    if character.parts.is_empty() {
        anyhow::bail!("{}: no part loaded ({})", req.id, character.problems.join("; "));
    }
    let summary = character.summary();
    let mut problems = character.problems.clone();
    let loaded = RiderAnimation::load(big_root, &character, name)?;
    problems.extend(loaded.problems);
    let (mut anim, rig, bind) = (loaded.anim, loaded.rig, loaded.bind);
    if on_foot {
        anim.prepare_foot(super::foot::Fit::of(&character, &rig, &bind));
    }
    let board = rig.find("Board").context("the rig has no Board joint")?;
    let (parts, gear_lights) = load_parts(big_root, character, &rig, &mut problems);
    let source = (big_root.to_path_buf(), track.map(str::to_string), req.clone());
    let load_secs = start.elapsed().as_secs_f32();
    let loadout = Loadout::default();
    Ok(LoadedRider {
        summary,
        rig,
        bind,
        board,
        parts,
        anim,
        gear_lights,
        source,
        loadout,
        riders: None,
        problems,
        load_secs,
    })
}

pub(crate) fn load_parts(
    big_root: &Path,
    character: Character,
    rig: &SceneGraph,
    problems: &mut Vec<String>,
) -> (Vec<SkinnedPart>, Vec<GearLight>) {
    let mut parts = Vec::new();
    for p in character.parts {
        let label = p.mesh_name.clone();
        let wingsuit = p.material.effect() == Some(texture_slots::PLAYER_WINGSUIT_EFFECT);
        let material = match &p.material {
            PartMaterial::Disc(m) => ssx_assets::content::GameContent::of(big_root)
                .material_for(m, ssx_assets::content::resolve::MaterialUse::Riders),
            PartMaterial::Def(d) => (**d).clone(),
        };
        let diffuse = match material.textures.get(texture_slots::DIFFUSE_TEXTURE) {
            Some(ssx_content::material::TextureRef::Id(id)) => Some(id.clone()),
            _ => None,
        };
        let palette: Option<Vec<usize>> = p.skin.palette.iter().map(|j| rig.find(&j.name)).collect();
        let Some(palette) = palette else {
            problems.push(format!("{label}: a palette joint the rig lacks"));
            continue;
        };
        let loaded = part_from_mesh(big_root, p.mesh, &label, &material)
            .and_then(|part| part.with_skin(p.skin.joints, p.skin.weights));
        match loaded {
            Ok(part) => {
                problems.extend(part.problems.iter().map(|e| format!("{label}: {e}")));
                let look = p.item_look.map(|l| ItemLookPart::read(big_root, l, &label, problems));
                if let Some(l) = &look {
                    bevy::log::info!("{label} wears the look of {}", l.summary());
                }
                parts.push(SkinnedPart {
                    slot: p.slot,
                    diffuse,
                    wingsuit,
                    look,
                    part,
                    palette,
                    inverse_binds: p.skin.palette.iter().map(|j| Mat4::from_cols_array_2d(&j.inverse_bind)).collect(),
                });
            }
            Err(e) => problems.push(format!("{label}: {e:#}")),
        }
    }
    let mut lights = Vec::new();
    for g in character.light_nodes {
        let n = &g.node;
        let (Some(light), Some(joint)) = (n.light.clone(), rig.find(&n.joint_name)) else {
            problems.push(format!("{} light node on {:?}: no light or no such joint", g.slot, n.joint_name));
            continue;
        };
        let [x, y, z, w] = n.orientation;
        let local = JointRecord {
            s: Vec3::new(n.scale[0], n.scale[1], n.scale[2]),
            q: Quat::from_xyzw(x, y, z, w),
            p: Vec3::new(n.position[0], n.position[1], n.position[2]),
        };
        lights.push(GearLight { slot: g.slot, group: n.group_name.clone(), joint, local, light });
    }
    (parts, lights)
}

impl LoadedRider {
    pub fn queue_images(&mut self, uploads: &mut ssx_bevy_render::uploads::LevelUploads, images: &mut Assets<Image>) {
        for p in &mut self.parts {
            p.part.queue_images(uploads, images);
        }
    }

    pub fn rig(&self) -> &SceneGraph {
        &self.rig
    }

    pub fn build_intro_ahead(&mut self, intro: &std::sync::Arc<ssx_physics::nis::IntroAssets>) -> Result<()> {
        self.anim.graph_mut().build_intro_ahead(intro)
    }

    pub fn has_board_part(&self) -> bool {
        self.parts.iter().any(|p| p.slot == "snowboard")
    }

    pub fn dress(&mut self, loadout: &Loadout) -> Result<()> {
        let start = Instant::now();
        let (big_root, track, req) = self.source.clone();
        let character = dress(&big_root, track.as_deref(), &req, loadout)?;
        if character.parts.is_empty() {
            anyhow::bail!("{}: no part loaded ({})", req.id, character.problems.join("; "));
        }
        self.summary = character.summary();
        let mut problems = character.problems.clone();
        let (parts, lights) = load_parts(&big_root, character, &self.rig, &mut problems);
        (self.parts, self.gear_lights) = (parts, lights);
        self.loadout = loadout.clone();
        self.problems.extend(problems);
        self.load_secs += start.elapsed().as_secs_f32();
        Ok(())
    }
}

#[derive(Resource)]
pub struct RiderRig {
    nodes: Vec<Entity>,
    rig: SceneGraph,
    bind: Vec<Srt>,
    board: usize,
    board_entity: Option<(Entity, Vec3)>,
    pub anim: RiderAnimation,
    pub drawn_trajectory: (Vec3, Quat),
    pub drawn_board: Vec3,
    pub summary: String,
    pub anim_ms: f32,
    pub character_materials: Vec<Handle<CharacterMaterial>>,
    pub wingsuit_materials: Vec<Handle<CharacterMaterial>>,
    pub gear_lights: Vec<GearLight>,
    pub drawn_gear_lights: Vec<JointRecord>,
    props: Vec<PropInHands>,
    pub(super) root: Entity,
    pub(super) part_entities: Vec<Entity>,
    pub(super) goggle_parts: Vec<Entity>,
    pub(super) redress: Redress,
}

#[derive(Clone)]
pub(super) struct Redress {
    pub big_root: PathBuf,
    pub track: Option<String>,
    pub request: DressRequest,
    pub loadout: Loadout,
    pub riders: Option<ssx_assets::content::characters::budget::RiderLooks>,
}

impl RiderRig {
    pub(super) fn rig(&self) -> &SceneGraph {
        &self.rig
    }

    pub(super) fn nodes(&self) -> &[Entity] {
        &self.nodes
    }

    pub fn hides_goggles(&self) -> bool {
        !self.goggle_parts.is_empty()
    }

    pub fn show_goggles(&self, hide: bool, visibility: &mut Query<&mut Visibility>) {
        let want = if hide { Visibility::Hidden } else { Visibility::Inherited };
        for &e in &self.goggle_parts {
            if let Ok(mut v) = visibility.get_mut(e)
                && *v != want
            {
                *v = want;
            }
        }
    }
}

const GOGGLE_SLOTS: [&str; 2] = ["goggles", "oxygentank"];

pub(crate) struct SpawnedParts {
    pub entities: Vec<Entity>,
    pub goggles: Vec<Entity>,
    pub character_materials: Vec<Handle<CharacterMaterial>>,
    pub wingsuit_materials: Vec<Handle<CharacterMaterial>>,
    pub other_materials: Vec<MaterialHandle>,
}

pub(crate) struct PartAssets<'a> {
    pub meshes: &'a mut Assets<Mesh>,
    pub images: &'a mut Assets<Image>,
    pub light: &'a GameLightAssets,
    pub objects: &'a mut Assets<ObjectMaterial>,
    pub foreground: &'a mut Assets<ForegroundMaterial>,
    pub characters: &'a mut Assets<CharacterMaterial>,
    pub bindposes: &'a mut Assets<SkinnedMeshInverseBindposes>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct PartSlot {
    pub slot: u32,
    pub diffuse: Option<ssx_content::ContentId>,
}

pub(crate) fn spawn_parts(
    commands: &mut Commands,
    root: Entity,
    nodes: &[Entity],
    parts: Vec<SkinnedPart>,
    a: &mut PartAssets,
    warm: Option<&RenderLayers>,
) -> SpawnedParts {
    let mut out = SpawnedParts {
        entities: Vec::new(),
        goggles: Vec::new(),
        character_materials: Vec::new(),
        wingsuit_materials: Vec::new(),
        other_materials: Vec::new(),
    };
    for mut p in parts {
        let goggles = GOGGLE_SLOTS.contains(&p.slot.as_str());
        let inverse_bindposes = a.bindposes.add(SkinnedMeshInverseBindposes::from(p.inverse_binds));
        let joints: Vec<Entity> = p.palette.iter().filter_map(|&n| nodes.get(n).copied()).collect();
        let warm_skin = warm.map(|layers| (layers.clone(), inverse_bindposes.clone(), joints.len()));
        let slot =
            ssx_content::shader::look::slot_index(&p.slot).map_or(ssx_content::shader::look::NO_SLOT, |i| i as u32);
        let bundle = (
            Name::new(format!("rider {}", p.slot)),
            PartSlot { slot, diffuse: p.diffuse.clone() },
            SkinnedMesh { inverse_bindposes, joints },
            DynamicSkinnedMeshBounds,
            Transform::default(),
            ChildOf(root),
        );
        if p.part.is_character() {
            let (mesh, material) = p.part.add_character(a.meshes, a.images, a.light, a.characters);
            if let Some(mut m) = a.characters.get_mut(&material) {
                m.extension.look = ssx_bevy_render::materials::character::CharacterLook::none(slot);
            }
            if p.wingsuit {
                if let Some(mut m) = a.characters.get_mut(&material) {
                    m.base.alpha_mode = AlphaMode::Mask(0.25);
                }
                out.wingsuit_materials.push(material.clone());
            }
            let look_hook = match (p.look.as_mut(), a.characters.get_mut(&material)) {
                (Some(l), Some(mut m)) => l.bake(&mut m, slot, a.images),
                _ => None,
            };
            out.character_materials.push(material.clone());
            if let Some((layers, skin, n)) = warm_skin {
                let draw = (Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()), layers);
                ssx_bevy_render::warm_up::spawn_skinned(commands, draw, skin, n);
            }
            let mut entity = commands.spawn((bundle, Mesh3d(mesh), MeshMaterial3d(material)));
            if let Some(h) = look_hook {
                entity.insert(h);
            }
            let e = entity.id();
            out.entities.push(e);
            if goggles {
                out.goggles.push(e);
            }
            continue;
        }
        let (mesh, material) = p.part.add(a.meshes, a.images, a.light, a.objects, a.foreground);
        if let Some((layers, skin, n)) = warm_skin {
            match &material {
                MaterialHandle::Object(m) => {
                    let draw = (Mesh3d(mesh.clone()), MeshMaterial3d(m.clone()), layers);
                    ssx_bevy_render::warm_up::spawn_skinned(commands, draw, skin, n)
                }
                MaterialHandle::Foreground(m) => {
                    let draw = (Mesh3d(mesh.clone()), MeshMaterial3d(m.clone()), layers);
                    ssx_bevy_render::warm_up::spawn_skinned(commands, draw, skin, n)
                }
            };
        }
        let mut entity = commands.spawn((bundle, Mesh3d(mesh)));
        match &material {
            MaterialHandle::Object(m) => entity.insert(MeshMaterial3d(m.clone())),
            MaterialHandle::Foreground(m) => entity.insert(MeshMaterial3d(m.clone())),
        };
        out.other_materials.push(material);
        out.entities.push(entity.id());
        if goggles {
            out.goggles.push(entity.id());
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PropWeight {
    IceAxe,
    WingsuitHandles,
}

const PROPS_IN_HANDS: [(&str, &str, PropWeight); 4] = [
    ("LeftAxeAux", "LeftIceAxe", PropWeight::IceAxe),
    ("RightAxeAux", "RightIceAxe", PropWeight::IceAxe),
    ("LeftHandleAux", "LeftHandle", PropWeight::WingsuitHandles),
    ("RightHandleAux", "RightHandle", PropWeight::WingsuitHandles),
];

#[derive(Clone, Copy, Debug)]
struct PropInHands {
    source: usize,
    target: usize,
    parent: usize,
    weight: PropWeight,
}

pub(crate) fn compose(parent: &JointRecord, local: &JointRecord) -> JointRecord {
    JointRecord {
        s: parent.s * local.s,
        q: (parent.q * local.q).normalize(),
        p: parent.p + parent.q * (parent.s * local.p),
    }
}

fn relative(parent: &JointRecord, x: &JointRecord) -> JointRecord {
    let inv = parent.q.conjugate();
    JointRecord { s: x.s / parent.s, q: (inv * x.q).normalize(), p: (inv * (x.p - parent.p)) / parent.s }
}

// TODO(guess): applied to the frame's interpolated records with the newest step's weights, the game runs it per step in `RigOpList_Rigamate` before the record; settle: move it into the per-step pose of `rider::anim` (the deploy ramps' 10–15 ticks).
fn props_in_hands(rig: &RiderRig, records: &mut [JointRecord], state: &ssx_physics::rider::RiderState) {
    for op in &rig.props {
        let w = match op.weight {
            PropWeight::IceAxe => state.ice_axe.blend_weight,
            PropWeight::WingsuitHandles => state.wingsuit.handle_weight,
        };
        prop_in_hands(&rig.rig, records, (op.source, op.target, op.parent), w);
    }
}

pub fn prop_in_hands(
    rig: &SceneGraph,
    records: &mut [JointRecord],
    (source, target, parent): (usize, usize, usize),
    w: f32,
) {
    if w == 0.0 || target >= records.len() || source >= records.len() {
        return;
    }
    let parent = records[parent];
    let local = relative(&parent, &records[target]);
    let src = relative(&parent, &records[source]);
    let q = if local.q.dot(src.q) > 0.0 { local.q + (src.q - local.q) * w } else { local.q - (src.q + local.q) * w };
    let moved = JointRecord { s: local.s, q: q.normalize(), p: local.p + (src.p - local.p) * w };
    let old = records[target];
    records[target] = compose(&parent, &moved);
    let mut changed = vec![(target, old)];
    for (i, node) in rig.nodes.iter().enumerate().skip(target + 1) {
        let Some(p) = node.parent else { continue };
        if let Some(&(_, before)) = changed.iter().find(|(c, _)| *c == p) {
            let child = records[i];
            records[i] = compose(&records[p], &relative(&before, &child));
            changed.push((i, child));
        }
    }
}

fn record_transform(r: &JointRecord) -> Transform {
    Transform { translation: r.p, rotation: r.q, scale: r.s }
}

fn board_transform(rig: &RiderRig, board: &JointRecord, extra: Vec3) -> Transform {
    let w = Mat4::from_scale_rotation_translation(board.s, board.q, board.p);
    let b0 = Mat4::from_cols_array_2d(&model_matrix(&rig.rig, &rig.bind, rig.board));
    Transform::from_matrix(w * b0.inverse() * Mat4::from_translation(extra))
}

#[allow(clippy::too_many_arguments)]
pub fn spawn(
    commands: &mut Commands,
    root: Entity,
    rider: LoadedRider,
    board: Option<(Entity, bool)>,
    meshes: &mut Assets<Mesh>,
    images: &mut Assets<Image>,
    light: &GameLightAssets,
    objects: &mut Assets<ObjectMaterial>,
    foreground: &mut Assets<ForegroundMaterial>,
    characters: &mut Assets<CharacterMaterial>,
    bindposes: &mut Assets<SkinnedMeshInverseBindposes>,
) -> RiderRig {
    let rig_root = commands.spawn((Name::new("rig"), Transform::default(), ChildOf(root))).id();
    let bind_records = world_records(&rider.rig, &rider.bind, Vec3::ZERO);
    let nodes: Vec<Entity> = (rider.rig.nodes.iter().zip(&bind_records))
        .map(|(node, r)| commands.spawn((Name::new(node.name.clone()), record_transform(r), ChildOf(rig_root))).id())
        .collect();
    let mut assets = PartAssets { meshes, images, light, objects, foreground, characters, bindposes };
    let warm = RenderLayers::layer(ssx_bevy_render::shadows::CHARACTER_LAYER);
    let spawned = spawn_parts(commands, root, &nodes, rider.parts, &mut assets, Some(&warm));
    let SpawnedParts {
        entities: part_entities, goggles: goggle_parts, character_materials, wingsuit_materials, ..
    } = spawned;
    let props = PROPS_IN_HANDS
        .iter()
        .filter_map(|&(source, target, weight)| {
            let (source, target) = (rider.rig.find(source)?, rider.rig.find(target)?);
            Some(PropInHands { source, target, parent: rider.rig.nodes[target].parent?, weight })
        })
        .collect();
    let board_bind = model_matrix(&rider.rig, &rider.bind, rider.board)[3];
    let box_extra = Vec3::new(board_bind[0], board_bind[1], board_bind[2]);
    let board_entity = board.map(|(e, mesh)| (e, if mesh { Vec3::ZERO } else { box_extra }));
    RiderRig {
        nodes,
        rig: rider.rig,
        bind: rider.bind,
        board: rider.board,
        board_entity,
        anim: rider.anim,
        drawn_trajectory: (Vec3::ZERO, Quat::IDENTITY),
        drawn_board: Vec3::ZERO,
        summary: rider.summary,
        anim_ms: 0.0,
        character_materials,
        wingsuit_materials,
        gear_lights: rider.gear_lights,
        drawn_gear_lights: Vec::new(),
        props,
        root,
        part_entities,
        goggle_parts,
        redress: Redress {
            big_root: rider.source.0,
            track: rider.source.1,
            request: rider.source.2,
            loadout: rider.loadout,
            riders: rider.riders,
        },
    }
}

pub fn animate(rig: &mut RiderRig, input: &crate::rider::anim::AnimInput, transforms: &mut Query<&mut Transform>) {
    let start = Instant::now();
    let mut records = rig.anim.update(input).to_vec();
    props_in_hands(rig, &mut records, input.state);
    rig.drawn_gear_lights = rig.gear_lights.iter().map(|g| compose(&records[g.joint], &g.local)).collect();
    for (&entity, r) in rig.nodes.iter().zip(&records) {
        if let Ok(mut t) = transforms.get_mut(entity) {
            *t = record_transform(r);
        }
    }
    let root = input.roots.0.lerp(input.roots.1, input.frac.clamp(0.0, 1.0));
    rig.drawn_trajectory =
        rig.anim.trajectory_joint().and_then(|t| records.get(t)).map_or((root, Quat::IDENTITY), |r| (r.p, r.q));
    let board = records.get(rig.board).copied();
    rig.drawn_board = board.map_or(root, |r| r.p);
    if let Some((entity, extra)) = rig.board_entity
        && let Some(board) = board
        && let Ok(mut t) = transforms.get_mut(entity)
    {
        *t = board_transform(rig, &board, extra);
    }
    let ms = start.elapsed().as_secs_f32() * 1000.0;
    rig.anim_ms = if rig.anim_ms == 0.0 { ms } else { rig.anim_ms + 0.05 * (ms - rig.anim_ms) };
}
