//! The drop helicopter (`Docs/research/nis.md` §8): the drop's Mi-17 and pilot posed per frame by the helicopter
//! actor's layers (the intro NIS's clip, then `SF_Helicopter`'s flight between the last two steps), drawn with the
//! track objects' material at the LOD its size metric picks, its light nodes and particle nodes switched by its
//! controller (§8.6).

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use bevy::camera::visibility::DynamicSkinnedMeshBounds;
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::prelude::{
    AlphaMode, App, Assets, Camera, ChildOf, Commands, Entity, FixedUpdate, GlobalTransform, Image,
    IntoScheduleConfigs, Mat4, Mesh, Mesh3d, MeshMaterial3d, Name, PostUpdate, Quat, Query, Res, ResMut, Resource,
    Transform, Update, Vec3, Vec4, Visibility, With, World, debug, info, resource_exists, warn,
};
use ssx_assets::helicopter::{HeliAnimator, HeliModel, HeliPose};
use ssx_assets::particles::ParticleNode;
use ssx_assets::track_lights::SceneLight;
use ssx_formats::crsf::SceneGraph;
use ssx_physics::helicopter::downwash::Downwash;
use ssx_physics::nis::IntroAssets;

use ssx_bevy_render::lighting::game::{GameLightAssets, LEVEL_LIGHT};
// the translucent parts' material (the renderer's since pull request #185)
use crate::rider::anim::{JointRecord, interpolate_records, snapshot_block, world_records};
use ssx_bevy_render::materials::heli::{
    HeliTranslucentExtension, HeliTranslucentMaterial, HeliTranslucentParams, HeliTranslucentPlugin,
};
use ssx_bevy_render::objects::foreground::ForegroundMaterial;
use ssx_bevy_render::objects::material::{LDR_TONEMAP_BUFFER, ObjectMaterial};
use ssx_bevy_render::objects::{LoadedPart, MaterialHandle, part_from_mesh};
use ssx_bevy_render::warm_up;

/// The helicopter's render layer besides 0 (kept while `BLN_DisableWorldRender` holds).
pub const HELI_LAYER: usize = 2;

/// One part as loaded: mesh + material, palette nodes, inverse binds, name, the `translucent` glow parameters.
type HeliPartLoad = (LoadedPart, Vec<usize>, Vec<Mat4>, String, Option<(f32, f32)>);

/// One light node of the helicopter's game object on its rig joint (0x8297EAA8).
struct HeliLight {
    group: String,
    joint: usize,
    local: JointRecord,
    light: SceneLight,
}

pub struct LoadedHeli {
    model: HeliModel,
    animator: HeliAnimator,
    /// Per LOD its parts.
    parts: Vec<Vec<HeliPartLoad>>,
    lights: Vec<HeliLight>,
    particles: Vec<ParticleNode>,
    /// The downwash query's joints (`MainRotor`, `WashPosition`).
    wash: Option<(usize, usize)>,
}

#[derive(Resource)]
struct PendingHeli(Option<LoadedHeli>);

#[derive(Resource)]
pub struct HeliVisual {
    model: Arc<HeliModel>,
    root: Entity,
    nodes: Vec<Entity>,
    /// Per LOD its parts' entities, the drawn LOD (`None`: none) and what its bounds read: the rig nodes of every
    /// LOD's palettes and the model box (centre, half extents).
    lods: Vec<Vec<Entity>>,
    lod: Option<usize>,
    bound_joints: Vec<usize>,
    model_box: (Vec3, Vec3),
    /// The steps' pose work ([`HeliSnapshot`]), on the compute pool from the step ([`snapshot`]) to the frame's
    /// [`update`].
    snap: ssx_bevy_core::frame_task::FrameTask<HeliSnapshot, ()>,
    /// The ride's step count of the last snapshot handed to [`Self::snap`] (`None`: none since the helicopter left):
    /// a frame without a new step hands it nothing (its [`HeliSnapshot::step`] would return at once).
    handed: Option<u64>,
    pub drawn_floor: Option<Vec3>,
    lights: Vec<HeliLight>,
    /// The game object's particle nodes (LOD 0).
    pub particle_nodes: Vec<ParticleNode>,
    /// The world joint records of the newest step's pose (the queries, the particle locators; [`update`]'s copy of
    /// the snapshot's) and of the drawn frame.
    pub newest: Vec<JointRecord>,
    drawn: Vec<JointRecord>,
    pub downwash: Option<Downwash>,
}

/// The helicopter's pose after every step ([`HeliSnapshot::step`]): its layers' animator and the pose block.
struct HeliSnapshot {
    model: Arc<HeliModel>,
    animator: HeliAnimator,
    seen_steps: u64,
    /// The NIS pose the gameplay nodes blend away from.
    handover: Option<HeliPose>,
    /// The pose block's last two snapshots (A, B): the world joint records of the step before the newest and of
    /// the newest (`animation.md` §5.1).
    steps: (Vec<JointRecord>, Vec<JointRecord>),
    /// The two snapshots' header warp counts (A, B: [`ssx_physics::helicopter::WarpState::count`] after their step).
    warps: (u32, u32),
    wash: Option<(usize, usize)>,
    newest: Vec<JointRecord>,
    downwash: Option<Downwash>,
}

impl HeliVisual {
    pub fn rig(&self) -> &SceneGraph {
        &self.model.rig
    }
}

// helicopter (content16): `track` None on a map's new track (its vaults: `ge_attribdb` alone)
fn load(root: &Path, track: Option<&str>, intro: &IntroAssets) -> Result<LoadedHeli> {
    let choice = intro.heli.as_ref().map_err(|e| anyhow::anyhow!("{e}"))?;
    let model = ssx_assets::helicopter::load_model_in(root, track, choice.gameobject)?;
    let animator = HeliAnimator::load(root, &choice.name)?;
    let mut parts = Vec::new();
    for lod in &model.lod_parts {
        let mut lod_parts = Vec::new();
        for p in lod {
            let Some(skin) = &p.skin else { continue };
            let material = ssx_assets::content::GameContent::of(root)
                .material_for(&p.material, ssx_assets::content::resolve::MaterialUse::Riders);
            let part = part_from_mesh(root, p.mesh.clone(), &p.mesh_name, &material)
                .and_then(|part| part.with_skin(skin.joints.clone(), skin.weights.clone()))
                .with_context(|| p.mesh_name.clone())?;
            let nodes = skin.palette.iter().map(|j| j.node).collect();
            let inv = skin.palette.iter().map(|j| Mat4::from_cols_array_2d(&j.inverse_bind)).collect();
            let m = &p.material;
            // absent parameters read the value-buffer default 0 (`object-shaders.md`)
            let translucent = (m.technique.as_deref() == Some("translucent"))
                .then(|| (m.float("glowEnable").unwrap_or(0.0), m.float("glowIntensity").unwrap_or(0.0)));
            lod_parts.push((part, nodes, inv, p.mesh_name.clone(), translucent));
        }
        parts.push(lod_parts);
    }
    // the particle and light nodes (LOD 0, as the model)
    let (particles, light_nodes) = match ssx_assets::vault_db::with_level_db(root, track, |db| {
        ssx_assets::track_particles::game_object_nodes(db, choice.gameobject)
    }) {
        Ok((p, l)) => (p.lods.into_iter().next().unwrap_or_default(), l.into_iter().next().unwrap_or_default()),
        Err(e) => {
            warn!("helicopter effects unavailable: {e:#}");
            Default::default()
        }
    };
    let mut lights = Vec::new();
    for n in light_nodes {
        let (Some(light), Some(joint)) = (n.light.clone(), model.rig.find(&n.joint_name)) else {
            warn!("helicopter light node on {:?}: no light or no such joint", n.joint_name);
            continue;
        };
        let [x, y, z, w] = n.orientation;
        let local = JointRecord {
            s: Vec3::new(n.scale[0], n.scale[1], n.scale[2]),
            q: Quat::from_xyzw(x, y, z, w),
            p: Vec3::new(n.position[0], n.position[1], n.position[2]),
        };
        lights.push(HeliLight { group: n.group_name, joint, local, light });
    }
    let wash = match ssx_physics::helicopter::downwash::wash_joints(root) {
        Ok((rotor, wash)) => model.rig.find(&rotor).zip(model.rig.find(&wash)),
        Err(e) => {
            warn!("helicopter downwash query unavailable: {e:#}");
            None
        }
    };
    Ok(LoadedHeli { model, animator, parts, lights, particles, wash })
}

pub type Loaded = LoadedHeli;

impl LoadedHeli {
    /// The parts' textures into the level's queue before its spawn.
    pub fn queue_images(&mut self, uploads: &mut ssx_bevy_render::uploads::LevelUploads, images: &mut Assets<Image>) {
        for p in self.parts.iter_mut().flatten() {
            p.0.queue_images(uploads, images);
        }
    }

    /// What the helicopter's effects read (`particles::LoadedParticles::load_effects`): its particle nodes and its rig's
    /// graph, as the spawned [`HeliVisual`] keeps them.
    pub fn effect_inputs(&self) -> (&[ParticleNode], &SceneGraph) {
        (&self.particles, &self.model.rig)
    }
}

/// Registers the helicopter's spawn (at `LevelStartup`) and its update.
pub fn register(app: &mut App) {
    let (ride, heli) = (resource_exists::<crate::ride::Ride>, resource_exists::<HeliVisual>);
    app.add_plugins(HeliTranslucentPlugin)
        .add_systems(ssx_bevy_core::level_scope::LevelStartup, spawn.run_if(resource_exists::<PendingHeli>))
        // after every step of either clock (`FixedUpdate`, a screenshot ride's `Update`)
        .add_systems(FixedUpdate, snapshot.after(ssx_bevy_core::ride_shared::RideStepSet).run_if(ride).run_if(heli))
        .add_systems(Update, snapshot.after(ssx_bevy_core::ride_shared::RideStepSet).run_if(ride).run_if(heli))
        .add_systems(
            PostUpdate,
            update
                .before(bevy::transform::TransformSystems::Propagate)
                .before(ssx_bevy_render::lighting::local::DynamicLightsUpload),
        )
        .add_systems(
            PostUpdate,
            follow_heli
                .after(update)
                .before(bevy::transform::TransformSystems::Propagate)
                .run_if(resource_exists::<HeliCam>),
        );
    ssx_bevy_core::level_scope::scoped::<PendingHeli>(app);
    ssx_bevy_core::level_scope::scoped::<HeliCam>(app);
    ssx_bevy_core::level_scope::scoped::<HeliVisual>(app);
}

/// Inserts the loaded helicopter; the viewer's `SSX_HELI_CAM=DX,DY,DZ`
/// (`ssx_bevy_core::world_bridge::ViewerCamera::heli`): the fly camera at its drawn trajectory plus this offset.
pub fn insert(world: &mut World, loaded: Loaded) {
    // its light nodes take dynamic local-light records of their own
    if let Some(mut reserve) = world.get_resource_mut::<ssx_bevy_render::lighting::local::DynamicLightReserve>() {
        reserve.0 += loaded.lights.len() as u32;
    }
    world.insert_resource(PendingHeli(Some(loaded)));
    let offset = world.get_resource::<ssx_bevy_core::world_bridge::ViewerCamera>().and_then(|v| v.heli);
    if let Some(offset) = offset {
        world.insert_resource(HeliCam(offset));
    }
}

// helicopter (content16)
/// Loads the drop helicopter of the ride's intro (any thread) from `track`'s vaults (`None`: a map's new track,
/// `ge_attribdb`); `None` without one.
pub fn load_level(big_root: Option<&Path>, track: Option<&str>, intro: Option<Arc<IntroAssets>>) -> Option<Loaded> {
    if ssx_bevy_render::post::env_is("SSX_HELI", "off") {
        info!("helicopter: off (SSX_HELI=off)");
        return None;
    }
    let (Some(root), Some(intro)) = (big_root, intro) else { return None };
    let loaded = match load(root, track, &intro) {
        Ok(l) => l,
        Err(e) => {
            warn!("helicopter unavailable: {e:#}");
            return None;
        }
    };
    if let Ok(c) = &intro.heli {
        info!(
            "helicopter: {} \"{}\" ({:?}; game object {:08x}): parts per LOD {:?} (LODThresholds {:?}), rig {} nodes \
             | {}",
            c.name,
            c.display,
            c.source,
            c.gameobject,
            loaded.parts.iter().map(Vec::len).collect::<Vec<_>>(),
            loaded.model.lod_thresholds,
            loaded.model.rig.nodes.len(),
            loaded.animator.problems.join("; ")
        );
        info!(
            "helicopter effects: {} light nodes, {} particle nodes, downwash query {}",
            loaded.lights.len(),
            loaded.particles.len(),
            if loaded.wash.is_some() { "on its joints" } else { "unavailable" }
        );
    }
    for p in &loaded.model.problems {
        warn!("helicopter model: {p}");
    }
    Some(loaded)
}

#[derive(Resource)]
struct HeliCam(Vec3);

fn follow_heli(
    cam: Res<HeliCam>,
    heli: Option<Res<HeliVisual>>,
    mode: Option<Res<crate::camera::CameraMode>>,
    mut cameras: Query<&mut Transform, With<crate::camera::FlyCam>>,
) {
    let (Some(heli), Some(mode)) = (heli, mode) else { return };
    let Some(at) = heli.drawn_floor else { return };
    if *mode != crate::camera::CameraMode::Fly {
        return;
    }
    for mut t in &mut cameras {
        *t = Transform::from_translation(at + cam.0).looking_at(at, Vec3::Y);
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn(
    mut commands: Commands,
    mut pending: ResMut<PendingHeli>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut objects: ResMut<Assets<ObjectMaterial>>,
    mut foreground: ResMut<Assets<ForegroundMaterial>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut translucent: ResMut<Assets<HeliTranslucentMaterial>>,
    light: Res<GameLightAssets>,
    post: Option<Res<ssx_bevy_render::post::PostSettings>>,
) {
    let Some(loaded) = pending.0.take() else { return };
    let root = commands.spawn((Name::new("helicopter"), Transform::default(), Visibility::Hidden)).id();
    let rig_root = commands.spawn((Name::new("helicopter rig"), Transform::default(), ChildOf(root))).id();
    let rig = &loaded.model.rig;
    let bind = world_records(rig, &loaded.model.bind, Vec3::ZERO);
    let nodes: Vec<Entity> = rig
        .nodes
        .iter()
        .zip(&bind)
        .map(|(n, r)| commands.spawn((Name::new(n.name.clone()), record_transform(r), ChildOf(rig_root))).id())
        .collect();
    // the bounds' joints: every LOD's palettes (the state's mesh list holds all LODs' meshes, 0x829CA390)
    let mut bound_joints: Vec<usize> = loaded.parts.iter().flatten().flat_map(|p| p.1.iter().copied()).collect();
    bound_joints.sort_unstable();
    bound_joints.dedup();
    let mut lods = Vec::new();
    for (lod, (part, palette, inv, name, translucent_glow)) in
        loaded.parts.into_iter().enumerate().flat_map(|(k, parts)| parts.into_iter().map(move |p| (k, p)))
    {
        let joints: Vec<Entity> = palette.iter().map(|&n| nodes[n]).collect();
        let inverse_bindposes = bindposes.add(SkinnedMeshInverseBindposes::from(inv));
        let (mesh, material) = part.add(&mut meshes, &mut images, &light, &mut objects, &mut foreground);
        // drawn while the world is not (`BLN_DisableWorldRender`)
        let layers = bevy::camera::visibility::RenderLayers::from_layers(&[0, HELI_LAYER]);
        // a warm-up draw of the part with its material (`render::warm_up`): a LOD is first drawn mid-ride, as the
        // helicopter flies off
        let (warm, skin) = ((Mesh3d(mesh.clone()), layers.clone()), (inverse_bindposes.clone(), joints.len()));
        let e = commands
            .spawn((
                Name::new(format!("helicopter {name}")),
                Mesh3d(mesh),
                SkinnedMesh { inverse_bindposes, joints },
                DynamicSkinnedMeshBounds,
                Transform::default(),
                // shown when its LOD is drawn ([`update`])
                Visibility::Hidden,
                ChildOf(root),
                layers,
            ))
            .id();
        if lods.len() <= lod {
            lods.resize_with(lod + 1, Vec::new);
        }
        lods[lod].push(e);
        // a `translucent` mesh: its own technique's pass
        let object = match &material {
            MaterialHandle::Object(m) if translucent_glow.is_some() => objects.get(m).cloned(),
            _ => None,
        };
        if let (Some(o), Some((glow_enable, glow_intensity))) = (object, translucent_glow) {
            let mut base = o.base.clone();
            base.alpha_mode = AlphaMode::Blend;
            let m = translucent.add(HeliTranslucentMaterial {
                base,
                extension: HeliTranslucentExtension {
                    light: LEVEL_LIGHT,
                    params: HeliTranslucentParams {
                        shading: Vec4::new(
                            o.extension.params.shading.y,
                            o.extension.params.shading.z,
                            glow_enable,
                            glow_intensity,
                        ),
                        tiles: o.extension.params.tiles,
                    },
                    normal: o.extension.normal.clone(),
                    specular: o.extension.specular.clone(),
                    ldr_tonemap: LDR_TONEMAP_BUFFER,
                    ldr: post.is_some(),
                },
            });
            let shadowless = bevy::light::NotShadowCaster;
            warm_up::spawn_skinned(&mut commands, (warm, MeshMaterial3d(m.clone()), shadowless), skin.0, skin.1);
            commands.entity(e).insert((MeshMaterial3d(m), bevy::light::NotShadowCaster));
            continue;
        }
        match material {
            MaterialHandle::Object(m) => {
                warm_up::spawn_skinned(&mut commands, (warm, MeshMaterial3d(m.clone())), skin.0, skin.1);
                commands.entity(e).insert(MeshMaterial3d(m));
            }
            MaterialHandle::Foreground(m) => {
                warm_up::spawn_skinned(&mut commands, (warm, MeshMaterial3d(m.clone())), skin.0, skin.1);
                commands.entity(e).insert(MeshMaterial3d(m));
            }
        };
    }
    let model_box = ssx_bevy_render::objects::model_box(loaded.model.model_box);
    let model = Arc::new(loaded.model);
    let snap = HeliSnapshot {
        model: model.clone(),
        animator: loaded.animator,
        seen_steps: 0,
        handover: None,
        steps: (Vec::new(), Vec::new()),
        warps: (0, 0),
        wash: loaded.wash,
        newest: Vec::new(),
        downwash: None,
    };
    commands.insert_resource(HeliVisual {
        model,
        root,
        nodes,
        lods,
        lod: None,
        bound_joints,
        model_box,
        snap: ssx_bevy_core::frame_task::FrameTask::new(snap),
        handed: None,
        drawn_floor: None,
        lights: loaded.lights,
        particle_nodes: loaded.particles,
        newest: Vec::new(),
        drawn: Vec::new(),
        downwash: None,
    });
}

fn record_transform(r: &JointRecord) -> Transform {
    Transform { translation: r.p, rotation: r.q, scale: r.s }
}

/// After every step: the step's world joint records (the pose block's snapshot: the render-state updates write the
/// step's world pose into the oldest snapshot and publish it as the newest, 0x829E18E0 → 0x829F0E48 → 0x829E1AE8),
/// the step before it kept as A; the newest step's records with the session's `HeliPhysicsQueriesSceneOp` (scene op
/// 26) are the particle locators.
fn snapshot(ride: Res<crate::ride::Ride>, mut heli: ResMut<HeliVisual>) {
    let heli = &mut *heli;
    let Some(state) = ride.heli.as_ref() else {
        if let Some(h) = heli.snap.settle() {
            (h.steps, h.newest) = ((Vec::new(), Vec::new()), Vec::new());
        }
        heli.handed = None;
        return;
    };
    // the step's records are there already (`HeliSnapshot::step`: the same step count, a snapshot made)
    if heli.handed == Some(ride.steps) {
        return;
    }
    heli.handed = Some(ride.steps);
    // Docs/architecture/performance.md §30
    // PORT(choice): the step's pose of the helicopter (its layers, the pose block's snapshot: 0.9 ms a step on Mount
    // Eddie, traced) is worked out on the compute pool from a copy of its state while the frame goes on, and joined
    // where it is first read (the drawn frame's `update`); the same work in the same order, so the same records. The
    // console's render-state updates ran after the simulation phase on the game thread (0x829E18E0).
    let (state, steps, downwash) = (state.clone(), ride.steps, ride.session.downwash);
    heli.snap.spawn(move |h| h.step(&state, steps, downwash));
}

impl HeliSnapshot {
    /// The step's records (`steps`: the ride's step count, `downwash`: the session's query).
    fn step(&mut self, state: &ssx_physics::helicopter::Helicopter, steps: u64, downwash: Option<Downwash>) {
        let h = self;
        if steps < h.seen_steps {
            (h.seen_steps, h.handover, h.steps) = (0, None, (Vec::new(), Vec::new()));
        }
        if steps == h.seen_steps && !h.steps.1.is_empty() {
            return;
        }
        // the layers' clock: the ride's steps
        let ticks = (steps - h.seen_steps) as f32 * ssx_physics::DT_TICKS;
        h.seen_steps = steps;
        h.animator.update(ticks);
        // the gameplay nodes' `Root` this step
        let root = Quat::from_array(state.gameplay_joint("Root").0.unwrap_or([0.0, 0.0, 0.0, 1.0]));
        let (newest, reference) = pose_records(h, state, root);
        // (the helicopter is a `GameObjectEntity`, created by 0x829930E0, constructor 0x829C8248)
        let before = std::mem::replace(&mut h.steps.1, snapshot_block(&newest, reference));
        let count = state.warp_state.count;
        h.warps = (if before.is_empty() { count } else { h.warps.1 }, count);
        h.steps.0 = if before.is_empty() { h.steps.1.clone() } else { before };
        // the particles' locations read the animation's pose, not the drawn block (`EntityPoseLocation` 0x82995FA0)
        h.newest = newest;
        h.downwash = downwash;
        if let (Some((_, wash)), Some(d)) = (h.wash, h.downwash)
            && let Some((q, p)) = d.wash
        {
            h.newest[wash] = JointRecord { s: Vec3::ONE, q, p };
        }
    }
}

fn update(
    ride: Option<Res<crate::ride::Ride>>,
    heli: Option<ResMut<HeliVisual>>,
    cameras: Query<(&Camera, &GlobalTransform), ssx_bevy_core::model_view::GameCamera3d>,
    mut lights: ResMut<ssx_bevy_render::lighting::local::DynamicLocalLights>,
    mut transforms: Query<&mut Transform>,
    mut visibility: Query<&mut Visibility>,
) {
    let (Some(ride), Some(mut heli)) = (ride, heli) else { return };
    let h = &mut *heli;
    // the step's snapshot joined ([`snapshot`]); `None` only after a panic in it
    let Some(snap) = h.snap.settle() else { return };
    h.newest.clone_from(&snap.newest);
    h.downwash = snap.downwash;
    if ride.heli.is_none() || snap.steps.1.is_empty() {
        if let Ok(mut v) = visibility.get_mut(h.root) {
            *v = Visibility::Hidden;
        }
        h.drawn = Vec::new();
        return;
    }
    // the drawn frame: the pose block's interpolation between the last two steps at the render clock (0x829E17A0's
    // frac; per joint shortest-path nlerp of Q, lerp of S and P, 0x829FE2E0), so the rotors, the pilot and the flight
    // move between the steps as the game draws them; across a warp (the headers' counts differ: a NIS node's
    // `BLN_WarpedThisFrame`, `DO_WarpEntity`) the nearer snapshot whole (0x829F4780)
    let lag_ticks = ((ride.steps as f32 / ssx_physics::SIM_HZ - ride.render_time).max(0.0)) * 60.0;
    let frac = 1.0 - (lag_ticks / ssx_physics::DT_TICKS).clamp(0.0, 1.0);
    let frac = crate::ride::snapshot_fraction(snap.warps.0 == snap.warps.1, frac);
    interpolate_records(&snap.steps.0, &snap.steps.1, frac, &mut h.drawn);
    for (&e, r) in h.nodes.iter().zip(&h.drawn) {
        if let Ok(mut tr) = transforms.get_mut(e) {
            *tr = record_transform(r);
        }
    }
    h.drawn_floor = h.model.rig.find("Floor").map(|f| h.drawn[f].p);
    if let Ok(mut v) = visibility.get_mut(h.root) {
        *v = Visibility::Inherited;
    }
    // the LOD: `GameObjectRenderObj_SubmitCasterAndLod` 0x829C9C10 → `SceneObject_SelectLod` 0x82D474C8 with view 0's
    // size metric of the render object's bounds (`objects::game_object_bounds`)
    // Docs/research/object-shaders.md "The helicopter"
    let view = cameras.iter().find(|(c, _)| c.is_active).and_then(|(c, t)| ssx_bevy_render::objects::metric_view(c, t));
    let lod = match view {
        Some(view) => {
            let joints = h.bound_joints.iter().filter_map(|&j| h.drawn.get(j)).map(|r| r.p);
            let (centre, radius) = ssx_bevy_render::objects::game_object_bounds(joints, h.model_box.0, h.model_box.1);
            let metric = ssx_bevy_render::objects::size_metric(centre, radius, view);
            let lod =
                ssx_bevy_render::objects::select_lod(&h.model.lod_thresholds, metric).filter(|&k| k < h.lods.len());
            if lod != h.lod {
                debug!("helicopter: LOD {lod:?} (size metric {metric:.4}, bounds {centre:.1} r {radius:.2})");
            }
            lod
        }
        // no camera to measure from: the nearest LOD
        None => Some(0),
    };
    if lod != h.lod {
        for (k, parts) in h.lods.iter().enumerate() {
            for &e in parts {
                if let Ok(mut v) = visibility.get_mut(e) {
                    *v = if Some(k) == lod { Visibility::Inherited } else { Visibility::Hidden };
                }
            }
        }
        h.lod = lod;
    }
    // its lights as `DropHeli`'s light tracks switch them
    if let Some(fx) = drop_heli(&ride) {
        for l in &h.lights {
            // static draw test: the light's `Enable` (+0x4C) with the entry's on flag (0x8297EC30)
            let Some(factor) = light_factor(fx, &l.group).filter(|_| l.light.enable) else { continue };
            let Some(j) = h.drawn.get(l.joint) else { continue };
            let r = crate::rider::skin::compose(j, &l.local);
            let world = bevy::math::Affine3A::from_scale_rotation_translation(r.s, r.q, r.p);
            lights.lights.push(ssx_bevy_render::lighting::local::DynamicLight {
                world,
                light: l.light.clone(),
                factor,
            });
        }
    }
}

pub fn drop_heli(ride: &crate::ride::Ride) -> Option<&ssx_physics::controllers::EntityFx> {
    let c = ride.session.controllers.as_ref()?;
    c.entities.iter().find(|e| e.owner.as_ref().is_some_and(|o| o.is("DropHeli"))).map(|e| &e.fx)
}

/// A light entry's factor when on: its group's light track or a node track naming every entry, its mode applied.
fn light_factor(fx: &ssx_physics::controllers::EntityFx, group: &str) -> Option<f32> {
    use ssx_assets::light_script::LightBehaviour;
    use ssx_physics::controllers::LightUpdate;
    let run = fx
        .lights
        .values()
        .find(|r| r.on && !r.head_lamp && if r.group { r.name == group } else { r.name.is_empty() })?;
    match run.update {
        LightUpdate::Blink { strength, frequency, gap } => {
            Some(LightBehaviour::Blink { strength, frequency, gap }.factor(run.time, 0.0))
        }
        LightUpdate::Flicker { .. } => None,
        _ => Some(run.factor),
    }
}

/// The helicopter's world joint records at the newest step and the entity's position — its trajectory
/// (`Helicopter::traj`, `AITrajectory` in the world, which a NIS scene sets from its clip), the snapshot's reference
/// point: the NIS clip in its scene's frame, then `SF_Helicopter`'s trajectory with its pose
/// (`Helicopter::gameplay_pose`: the posing tilt, the hover noise on `Roll`, the clips; `nis.md` §8);
/// `SSX_HELI_POSING=off` drops the tilt and noise.
fn pose_records(
    h: &mut HeliSnapshot,
    state: &ssx_physics::helicopter::Helicopter,
    root: Quat,
) -> (Vec<JointRecord>, Vec3) {
    let mut base;
    let frame = match state.nis_pose() {
        Some(nis) => {
            base = nis;
            h.handover = Some(base.clone());
            state.frame
        }
        None => {
            let posing = !ssx_bevy_render::post::env_is("SSX_HELI_POSING", "off");
            base = state.gameplay_pose();
            let clip_node = matches!(
                state.node,
                ssx_physics::helicopter::HeliNode::IdleEnd { .. } | ssx_physics::helicopter::HeliNode::Trick { .. }
            );
            if posing && !clip_node {
                base.q.insert("Root".into(), root.to_array());
            } else if !clip_node {
                let d = h.animator.default_pose();
                for j in ["Root", "Roll"] {
                    base.q.insert(j.into(), d.q.get(j).copied().unwrap_or([0.0, 0.0, 0.0, 1.0]));
                    base.t.insert(j.into(), d.t.get(j).copied().unwrap_or([0.0; 3]));
                }
            }
            if let (Some(last), ssx_physics::helicopter::HeliPhase::Gameplay { ticks, .. }) = (&h.handover, state.phase)
            {
                // the hand-over's weight at the step (`ticks`: 60 Hz ticks)
                let w = 1.0 - ssx_assets::anim_eval::curve_weight(ticks.max(0.0) / 20.0, 1);
                let mut blended = last.clone();
                blended.blend_from(&base, |_, _| w);
                base = blended;
            }
            base.q.insert("AITrajectory".into(), [0.0, 0.0, 0.0, 1.0]);
            base.t.insert("AITrajectory".into(), [0.0; 3]);
            state.traj
        }
    };
    let pose = h.animator.pose(&base, state.nis_active());
    let (fq, fp) = frame;
    let nodes = h.model.node_pose(&pose, (fq.to_array(), fp.to_array()));
    // The reference point: the game object's 0x93F14317 provider is its `Animatable` component's AnimObject (the
    // `DropHelicopter` schema: Animatable, GameObject, Audio, WorldAo; no `.pob`, so no `SCMComponent`), whose slot
    // +0x14 0x83549A98 is P of the `AITrajectory` record — the trajectory, in a NIS the clip's (`animation.md` §5.1).
    (world_records(&h.model.rig, &nodes, Vec3::ZERO), state.traj.1)
}
