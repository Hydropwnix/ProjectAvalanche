//! The drop's rival ghosts as `GhostSnowboarderRef` holograms — the fly camera's opt-in (`SSX_GHOSTS=on`,
//! `SSX_GHOST_TIME`; a ride's rivals are the racers of `ride::bots`): the replays on the app clock, in a ride on their
//! racers' slot clocks ([`slot`]), posed by the ghost actor's layers and rig ops, drawn with `ghost.wesl`
//! (`Docs/research/events.md` §11, `file-formats/ghost.md`, `bots.md` §12).

use std::path::Path;

use anyhow::{Context, Result};
use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::DynamicSkinnedMeshBounds;
use bevy::light::NotShadowCaster;
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::{
    App, Assets, ChildOf, Commands, Entity, FixedUpdate, Handle, Image, IntoScheduleConfigs, Mat4, Mesh, Mesh3d,
    MeshMaterial3d, Name, PostUpdate, Quat, Query, Res, ResMut, Resource, Time, Transform, Update, Vec3, Vec4,
    Visibility, World, info, resource_exists, warn,
};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::render::storage::ShaderBuffer;
use ssx_assets::anim_db::AssetDb;
use ssx_assets::ghosts::{
    EXPLORE_GHOST_TINT, GhostAnimation, GhostModel, GhostPlayback, GhostPose, GhostReplay, GhostRig, MEDAL_LABELS,
    tint_rgba,
};
use ssx_assets::texture_slots::{GHOST_EFFECT, GHOST_TEXTURE};
use ssx_physics::event::{Course, EventState, EventType};
use ssx_physics::session::bots::{BotClock, CatchUpCurve, catch_up_factor};

use ssx_bevy_render::hooks::follow::{FollowedHooks, HookSource};
use ssx_bevy_render::hooks::runtime::HookRequest;
// the ghosts' material (the renderer's since pull request #185)
use crate::rider::anim::{JointRecord, world_records};
use ssx_bevy_render::materials::ghost::{GhostFrame, GhostMaterial, GhostMaterialPlugin, GhostParams};

mod slot;

pub struct Rival {
    pub label: &'static str,
    /// The `ghostdb.csv` value (ms for races).
    pub value: u32,
    pub replay: GhostReplay,
    /// The `bot_catchup` curve of its request's key (`ssx_physics::session::bots::explore_requests`: the row's
    /// `catchup`, request +0x78; every disc row's is `none`, 0x2CA33BDB), `None` where the record is not found (the
    /// factor is then 1, `catch_up_factor`).
    pub curve: Option<CatchUpCurve>,
}

impl Rival {
    pub fn short(&self) -> &'static str {
        self.label.trim_start_matches("TXT_EXPLORE_GHOST_MEDAL_")
    }
}

pub(crate) struct GhostRigInfo {
    pub(crate) ghost: GhostRig,
    /// `PropInHands_IceAxe_Left/Right` (source, target, parent).
    pub(crate) axes: Vec<(usize, usize, usize)>,
}

/// The `GhostSnowboarderRef` hologram's model, rig and normal map: the viewer's holograms and the racers of type 0
/// (`Racers_SpawnEntities` 0x82503940 makes a racer without a character game object from the template
/// "GhostSnowboarderRef", 0x825039A0; `ride::bots`).
pub(crate) struct Hologram {
    pub(crate) model: GhostModel,
    pub(crate) info: GhostRigInfo,
    pub(crate) normal: Image,
    /// The data folder and the normal map's path (the hot reload's recipe).
    pub(crate) normal_source: (std::path::PathBuf, String),
    /// The shader hook a package's material in `ghost_character_mat`'s place names (`content.md` §15.14), followed
    /// from the spawn as the content changes.
    pub(crate) hook: HookSource,
}

impl Hologram {
    /// The `ghost_gameobject` (every LOD) as a level on `track` finds it (`None`: a map's new track;
    /// `ssx_assets::ghosts::load_model`), its rig and `ghost_normal`.
    pub(crate) fn load(root: &Path, track: Option<&str>) -> Result<Self> {
        let model = ssx_assets::ghosts::load_model(root, track)?;
        let ghost = GhostRig::new(root, &model)?;
        let rig = &ghost.rig;
        let axes = [("LeftAxeAux", "LeftIceAxe"), ("RightAxeAux", "RightIceAxe")]
            .iter()
            .filter_map(|&(s, t)| {
                let (s, t) = (rig.find(s)?, rig.find(t)?);
                Some((s, t, rig.nodes[t].parent?))
            })
            .collect();
        let info = GhostRigInfo { ghost, axes };
        let normal_rel = model.parts().first().and_then(|p| p.material.textures.get(GHOST_TEXTURE).cloned());
        let normal_rel = normal_rel.with_context(|| format!("ghost_character_mat has no {GHOST_TEXTURE}"))?;
        let normal = load_normal(root, &normal_rel)?;
        let material = model.parts().first().context("the ghost model has no parts")?.material.clone();
        let hook = HookSource::disc_material(
            ssx_assets::content::GameContent::of(root),
            material,
            ssx_assets::content::resolve::MaterialUse::Ghost,
            ssx_content::material::Family::Ghost,
            "the ghosts' materials",
            HookRequest::ghost,
        );
        Ok(Self { model, info, normal, normal_source: (root.to_path_buf(), normal_rel), hook })
    }

    /// `ghost_character_mat` with a racer's frame buffer ([`GhostFrame`]) and the package hook it names (the caller
    /// follows it: [`FollowedHooks::add`]).
    pub(crate) fn material(&self, normal: Handle<Image>, frame: Handle<ShaderBuffer>, ldr: bool) -> GhostMaterial {
        let params = self.params(ldr);
        let hook_wanted = self.hook.found.wanted.clone();
        GhostMaterial { params, normal, frame, ldr, hook: None, hook_wanted, hook_epoch: 0 }
    }

    /// `ghost_character_mat`'s parameters (the racer's `TintColour` and glitch are its [`GhostFrame`]'s); `ldr`: drawn
    /// into the tone-mapped 8-bit frame.
    pub(crate) fn params(&self, ldr: bool) -> GhostParams {
        let mat = &self.model.parts()[0].material;
        let vec4 =
            |name: &str, d: Vec4| mat.vectors.get(name).filter(|v| v.len() == 4).map_or(d, |v| Vec4::from_slice(v));
        let float = |name: &str| mat.float(name).unwrap_or(0.0);
        GhostParams {
            ghost_color: vec4("ghostColor", Vec4::ONE),
            ghost_base_color: vec4("ghostBaseColor", Vec4::splat(0.35)),
            shading: Vec4::new(
                float("ghostIntensity"),
                float("fresnelExponent"),
                float("fresnelSpread"),
                if ldr { 1.0 } else { 0.0 },
            ),
        }
    }

    /// The normal map as an asset with the effect's sampler (`player_ghost.fx`, `translucent`), hot-reloadable.
    pub(crate) fn normal_handle(&self, images: &mut Assets<Image>) -> Handle<Image> {
        let mut normal = self.normal.clone();
        match ssx_bevy_render::fx_states::sampler(GHOST_EFFECT, "translucent", &format!("{GHOST_TEXTURE}Sampler"))
            .and_then(|s| s.surface_sampler())
        {
            Ok(s) => normal.sampler = s,
            Err(e) => warn!("ghost normal sampler: {e:#}"),
        }
        let ((root, rel), sampler) = (self.normal_source.clone(), normal.sampler.clone());
        let id = ssx_assets::content::textures::texture_id(&rel);
        let recipe = id.map(|id| {
            ssx_bevy_render::reload::Recipe::new(vec![id], move || {
                let mut image = load_normal(&root, &rel)?;
                image.sampler = sampler.clone();
                Ok(image)
            })
        });
        ssx_bevy_render::reload::add(images, normal, recipe)
    }
}

/// Everything a level's ghosts need, loaded off the app.
pub struct LoadedGhosts {
    hologram: Hologram,
    rivals: Vec<(Rival, GhostAnimation)>,
    course: Option<Course>,
    event: String,
    riding: bool,
    /// Start slot 0: the explore rivals' level start (0x82480840, `events.md` §11.1).
    slot: Option<(Vec3, Quat)>,
}

#[derive(Resource)]
struct PendingGhosts(Option<LoadedGhosts>);

/// The ghosts of the drop `drop_key` for `ride` (`None`: the asset viewer's fly camera).
fn load(root: &Path, track: &str, drop_key: u32, ride: Option<&crate::ride::Ride>) -> Result<Option<LoadedGhosts>> {
    let (events, end) = ssx_physics::spawn::load_drop_events(root, track, drop_key)?;
    // the ride's own event: in the game the launched `ui_drop`, whose rows alone `GameMode_StartDrop` 0x82483248 →
    // 0x82480840 → 0x8247FD18 → 0x8250CB68 → `GhostManager_RivalsForDrop` 0x824B6648 reads; without a ride the event
    // the asset viewer's `--ride` would take
    let def = match ride {
        Some(r) => r.event_def(),
        None => ssx_physics::event::level_event(&events, None, ssx_bevy_core::ride_shared::viewer_event_choice),
    };
    let Some(def) = def else { return Ok(None) };
    let riding = ride.is_some();
    // the rival requests of 0x82480840: the ghost board's rows (0x8247FD18 → 0x8250CB68), a padding row without a
    // replay
    let board = def.ghost_board();
    let rows: Vec<(usize, &ssx_physics::event::Rival)> =
        board.iter().enumerate().filter_map(|(k, g)| Some((k, def.rivals.get(g.row?)?))).collect();
    if rows.is_empty() {
        return Ok(None);
    }
    let hologram = Hologram::load(root, Some(track))?;
    let floats = ssx_assets::rig_anim::float_dofs(root)?;
    let db = AssetDb::load(root, &[ssx_assets::rig_anim::RIG_BUNDLE])?;
    // each board slot's request (its catch-up key) and the `bot_catchup` records the racers' feed looks it up in
    // (`IRaceInterface::CatchUpFactor` 0x82ACDB28 returns 1 for a racer without a curve)
    let requests = ssx_physics::session::bots::explore_requests(def);
    let curves = match ssx_physics::session::bots::BotData::load(root) {
        Ok(data) => data.curves,
        Err(e) => {
            warn!("ghosts: the catch-up curves not read ({e:#}): every racer's factor is 1");
            Default::default()
        }
    };
    let mut rivals = Vec::new();
    for (k, row) in rows.into_iter().filter(|(k, _)| *k < MEDAL_LABELS.len()) {
        let id = row.ghost_id as u32;
        let replay = match GhostReplay::load(root, id) {
            Ok(r) => r,
            Err(e) => {
                warn!("ghost {id}: {e:#}");
                continue;
            }
        };
        let (anim, problems) = GhostAnimation::new(root, &db, &hologram.info.ghost, &floats)?;
        if rivals.is_empty() {
            for p in problems {
                info!("ghost animation: {p}");
            }
        }
        let curve = requests.get(k).and_then(|r| curves.get(&r.catchup)).cloned();
        rivals.push((Rival { label: MEDAL_LABELS[k], value: row.value(), replay, curve }, anim));
    }
    let slot = ssx_physics::spawn::load_drop_starts(root, track)?
        .iter()
        .find(|s| s.drop_key == drop_key)
        .and_then(|s| s.slot(0));
    let start_y = slot.map(|(p, _)| p.y);
    let course = start_y.zip(end).map(|(start_y, e)| Course { start_y, end_y: e.y });
    Ok(Some(LoadedGhosts { hologram, rivals, course, event: def.name.clone(), riding, slot }))
}

/// A normal map by its texture id (the disc's DXN raw, or a mod's), level 0 with its mip chain, as RGBA8.
fn load_normal(root: &Path, rel: &str) -> Result<Image> {
    let id = ssx_assets::content::textures::texture_id(rel).with_context(|| format!("{rel:?}: not a texture id"))?;
    let found = ssx_assets::content::GameContent::of(root).texture(&id, &ssx_content::texture::Want::NORMAL)?;
    let levels = found.texture.levels;
    let first = levels.first().context("no levels")?;
    let (w, h) = (first.width, first.height);
    let mips = levels
        .iter()
        .enumerate()
        .take_while(|(i, l)| l.width == (w >> i).max(1) && l.height == (h >> i).max(1))
        .count();
    let bytes: Vec<u8> = levels[..mips].iter().flat_map(|l| l.images[0].iter().copied()).collect();
    let size = Extent3d { width: w, height: h, depth_or_array_layers: 1 };
    let mut image =
        Image::new_uninit(size, TextureDimension::D2, TextureFormat::Rgba8Unorm, RenderAssetUsages::RENDER_WORLD);
    image.data = Some(bytes);
    image.texture_descriptor.mip_level_count = mips as u32;
    Ok(image)
}

pub type Loaded = LoadedGhosts;

/// Registers the ghosts' spawn (at `LevelStartup`), their racers' slots after each ride step (the fixed clock's and
/// the screenshot clock's) and their update.
pub fn register(app: &mut App) {
    app.add_plugins(GhostMaterialPlugin)
        .init_resource::<GhostHud>()
        .add_systems(ssx_bevy_core::level_scope::LevelStartup, spawn.run_if(resource_exists::<PendingGhosts>))
        .add_systems(
            FixedUpdate,
            step_clocks.after(ssx_bevy_core::ride_shared::RideStepSet).run_if(resource_exists::<Ghosts>),
        )
        .add_systems(
            Update,
            step_clocks.after(ssx_bevy_core::ride_shared::RideStepSet).run_if(resource_exists::<Ghosts>),
        )
        .add_systems(PostUpdate, update.before(bevy::transform::TransformSystems::Propagate));
    ssx_bevy_core::level_scope::scoped::<PendingGhosts>(app);
    ssx_bevy_core::level_scope::scoped::<Ghosts>(app);
}

pub fn reset_level(world: &mut World) {
    world.insert_resource(GhostHud::default());
}

pub fn insert(world: &mut World, loaded: Loaded) {
    world.insert_resource(PendingGhosts(Some(loaded)));
}

/// Loads the ghosts of the ride's event (any thread): they follow its race clock; without a ride the fly-camera mode.
pub fn load_level(
    big_root: Option<&Path>,
    track: &str,
    drop_key: Option<u32>,
    ride: Option<&crate::ride::Ride>,
) -> Option<Loaded> {
    let riding = ride.is_some();
    if ssx_bevy_render::post::env_is("SSX_GHOSTS", "off") {
        info!("ghosts: off (SSX_GHOSTS=off)");
        return None;
    }
    // without the ride the ghosts are opt-in
    if !riding && !ssx_bevy_render::post::env_is("SSX_GHOSTS", "on") && std::env::var("SSX_GHOST_TIME").is_err() {
        return None;
    }
    let (Some(root), Some(drop_key)) = (big_root, drop_key) else { return None };
    let loaded = match load(root, track, drop_key, ride) {
        Ok(Some(l)) => l,
        Ok(None) => {
            info!("ghosts: the event has no ranked rivals");
            return None;
        }
        Err(e) => {
            warn!("ghosts unavailable: {e:#}");
            return None;
        }
    };
    info!(
        "ghosts: {} rivals of {} | model {} ({} parts, {} problems) | {}",
        loaded.rivals.len(),
        loaded.event,
        loaded.hologram.model.rig_file.display(),
        loaded.hologram.model.parts().len(),
        loaded.hologram.model.problems.len(),
        if riding { "on the race clock" } else { "fly camera: app clock" }
    );
    for (r, _) in &loaded.rivals {
        let h = &r.replay.header;
        info!(
            "ghost {}: {} by {} (build {}, gear {:#x}), value {}, {} samples over {:.2} s, {}",
            r.short(),
            r.replay.id,
            h.gamertag,
            h.build,
            h.gear_flags,
            r.value,
            r.replay.posi.times.len(),
            r.replay.duration(),
            if r.curve.is_some() { "its catch-up curve" } else { "no catch-up curve (factor 1)" }
        );
    }
    for p in &loaded.hologram.model.problems {
        warn!("ghost model: {p}");
    }
    Some(loaded)
}

struct GhostEntity {
    rival: Rival,
    anim: GhostAnimation,
    root: Entity,
    nodes: Vec<Entity>,
    /// The replay's playback, active from the start (`ssx_assets::ghosts::GhostPlayback::running`), and the ghost time
    /// it was last updated at.
    play: GhostPlayback,
    played: f32,
    /// The ghost time it reached each split at, as the racer's `IRaceInterface` +0x2C + 4·split keeps it (written when
    /// its split rises, vt+0x18 0x82ACDA28 at 0x824CC56C; `ssx_physics::event::RacerProgress::split_ms`), and its split.
    split_at: [Option<f32>; ssx_physics::event::SPLITS],
    split: i32,
    /// Its racer's slot in a ride: the clock on its catch-up factor ([`slot::Slot`]).
    slot: slot::Slot,
}

impl GhostEntity {
    /// The ghost time the renderer draws it at on `clock`: a ride's slot clock less the frame's lag behind the newest
    /// execution, `None` before its slot runs; the fly camera's shared time.
    fn drawn_time(&self, clock: DrawnClock) -> Option<f32> {
        match clock {
            DrawnClock::Ride { behind } => {
                let s = &self.slot;
                s.running.then(|| (s.clock.seconds - s.advance * behind).max(0.0))
            }
            DrawnClock::Shared(t) => Some(t),
        }
    }

    /// The playback updated at ghost time `t` (`GhostPlayback::update_at`; again at the same time it changes nothing),
    /// from its start again when `t` runs back (the fly camera's loop, a restart); the split reached, on `course`.
    fn play_to(&mut self, t: f32, course: Option<Course>) {
        if t < self.played {
            self.play = GhostPlayback::running(&self.rival.replay);
            (self.split_at, self.split) = ([None; ssx_physics::event::SPLITS], -1);
        }
        self.play.update_at(&self.rival.replay, t);
        self.played = t;
        if let (Some(c), Some(p)) = (course, self.play.position().filter(|_| self.play.playing())) {
            let k = c.split_index(p[1]);
            if self.split < k {
                self.split = k;
                if let Some(at) = usize::try_from(k).ok().and_then(|k| self.split_at.get_mut(k)) {
                    *at = Some(t);
                }
            }
        }
    }
}

#[derive(Resource)]
pub struct Ghosts {
    list: Vec<GhostEntity>,
    info: GhostRigInfo,
    course: Option<Course>,
    riding: bool,
    /// What the ride's newest execution handed the slots ([`slot::FeedState`]).
    feed: slot::FeedState,
    /// The fly camera's start on the app clock.
    epoch: Option<f32>,
    slot: Option<(Vec3, Quat)>,
    /// The idle's placement: `VEC_OffsetLevelStartPosition` of the slot and its quaternion.
    idle_at: Option<(Vec3, Quat)>,
}

/// The clock the holograms are drawn on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DrawnClock {
    /// A ride's: each racer's slot clock, `behind` (0…1) of its newest execution's advance back — the frame between
    /// the last two executions, at the fraction the renderer draws the last two pose blocks at (`ViewRenderObjState`
    /// 0x828E1F48 → 0x828DC920): it never runs back between two executions.
    Ride { behind: f32 },
    /// The fly camera's (or `SSX_GHOST_TIME`'s): one time for every replay.
    Shared(f32),
}

/// The HUD line.
#[derive(Resource, Default)]
pub struct GhostHud {
    pub line: String,
}

/// A part's mesh in Bevy's layout (unit normals, the stored tangent with w = 1, UV 0) with its skin.
fn part_mesh(p: &ssx_assets::ghosts::GhostPart) -> Result<Mesh> {
    let m = &p.mesh;
    let unit = |n: &[f32; 3]| Vec3::from_array(*n).try_normalize().unwrap_or(Vec3::Y).to_array();
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, m.positions.clone())
        .with_inserted_indices(Indices::U32(m.indices.clone()));
    match &m.normals {
        Some(n) => mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, n.iter().map(unit).collect::<Vec<_>>()),
        None => mesh.compute_smooth_normals(),
    }
    if let Some(uv) = &m.uv0 {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv.clone());
    }
    if let Some(t) = &m.tangents {
        mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, t.iter().map(|&[x, y, z]| [x, y, z, 1.0]).collect::<Vec<_>>());
    }
    mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_INDEX, VertexAttributeValues::Uint16x4(p.skin.joints.clone()));
    mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, p.skin.weights.clone());
    mesh.generate_skinned_mesh_bounds()?;
    Ok(mesh)
}

/// A part's mesh, its inverse bind poses, its palette's rig nodes and its name.
pub(crate) type SpawnPart = (Handle<Mesh>, Handle<SkinnedMeshInverseBindposes>, Vec<usize>, String);

/// The parts' meshes and skins as assets (a part whose mesh cannot be made is left out, logged).
pub(crate) fn spawn_parts(
    parts: &[ssx_assets::ghosts::GhostPart],
    meshes: &mut Assets<Mesh>,
    bindposes: &mut Assets<SkinnedMeshInverseBindposes>,
) -> Vec<SpawnPart> {
    parts
        .iter()
        .filter_map(|p| match part_mesh(p) {
            Ok(m) => {
                let inv: Vec<Mat4> = p.skin.palette.iter().map(|j| Mat4::from_cols_array_2d(&j.inverse_bind)).collect();
                let nodes = p.skin.palette.iter().map(|j| j.node).collect();
                Some((meshes.add(m), bindposes.add(SkinnedMeshInverseBindposes::from(inv)), nodes, p.mesh_name.clone()))
            }
            Err(e) => {
                warn!("ghost part {}: {e:#}", p.mesh_name);
                None
            }
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn spawn(
    mut commands: Commands,
    mut pending: ResMut<PendingGhosts>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<GhostMaterial>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    (post, mut followed): (Option<Res<ssx_bevy_render::post::PostSettings>>, ResMut<FollowedHooks<GhostMaterial>>),
) {
    let Some(loaded) = pending.0.take() else { return };
    let normal = loaded.hologram.normal_handle(&mut images);
    let ldr = post.is_some();
    // viewer-only display: alpha 1, no glitch (one buffer of these values, which nothing writes again)
    let frame = GhostFrame::new(Vec4::from_array(tint_rgba(EXPLORE_GHOST_TINT)), &mut buffers).handle();
    let hologram_material = loaded.hologram.material(normal, frame, ldr);
    let hook = loaded.hologram.hook.clone();
    let mut drawn = Vec::new();
    let parts = spawn_parts(loaded.hologram.model.parts(), &mut meshes, &mut bindposes);
    let info = loaded.hologram.info;
    let bind = world_records(&info.ghost.rig, &info.ghost.bind, Vec3::ZERO);
    let mut list = Vec::new();
    for (rival, anim) in loaded.rivals {
        let material = materials.add(hologram_material.clone());
        drawn.push(material.id());
        let root = commands
            .spawn((Name::new(format!("ghost {}", rival.short())), Transform::default(), Visibility::Hidden))
            .id();
        let rig_root = commands.spawn((Name::new("ghost rig"), Transform::default(), ChildOf(root))).id();
        let nodes: Vec<Entity> = info
            .ghost
            .rig
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let r = bind.get(i).copied().unwrap_or(JointRecord { s: Vec3::ONE, q: Quat::IDENTITY, p: Vec3::ZERO });
                commands.spawn((Name::new(n.name.clone()), record_transform(&r), ChildOf(rig_root))).id()
            })
            .collect();
        for (mesh, inverse_bindposes, palette, name) in &parts {
            let joints: Vec<Entity> = palette.iter().map(|&n| nodes[n]).collect();
            // a warm-up draw of the part (`render::warm_up`): a ghost first comes into view mid-ride
            let warm = (Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()), NotShadowCaster);
            ssx_bevy_render::warm_up::spawn_skinned(&mut commands, warm, inverse_bindposes.clone(), joints.len());
            commands.spawn((
                Name::new(format!("ghost {} {name}", rival.short())),
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material.clone()),
                SkinnedMesh { inverse_bindposes: inverse_bindposes.clone(), joints },
                DynamicSkinnedMeshBounds,
                NotShadowCaster,
                Transform::default(),
                ChildOf(root),
            ));
        }
        let play = GhostPlayback::running(&rival.replay);
        let (split_at, split) = ([None; ssx_physics::event::SPLITS], -1);
        let slot = slot::Slot::new(&rival.replay);
        list.push(GhostEntity { rival, anim, root, nodes, play, played: 0.0, split_at, split, slot });
    }
    followed.add("ghost holograms", &hook, drawn);
    commands.insert_resource(Ghosts {
        list,
        info,
        course: loaded.course,
        riding: loaded.riding,
        feed: slot::FeedState::default(),
        epoch: None,
        slot: loaded.slot,
        idle_at: None,
    });
}

fn record_transform(r: &JointRecord) -> Transform {
    Transform { translation: r.p, rotation: r.q, scale: r.s }
}

/// The world-space joint records of `anim`'s pose for block `p`, then the ice axes at `axe_weight`.
fn ghost_records(
    anim: &mut GhostAnimation,
    info: &GhostRigInfo,
    p: &GhostPose,
    dt_ticks: f32,
    axe_weight: f32,
) -> Vec<JointRecord> {
    let pose = anim.pose(&info.ghost, p, dt_ticks);
    let mut records = world_records(&info.ghost.rig, &pose.nodes, Vec3::from_array(p.trajectory_position));
    for &op in &info.axes {
        crate::rider::skin::prop_in_hands(&info.ghost.rig, &mut records, op, axe_weight);
    }
    records
}

/// The clock the drawn frame's holograms are on: a ride's slots (`None` before the race start), else the fly camera's
/// shared time.
fn ghost_time(g: &mut Ghosts, ride: Option<&crate::ride::Ride>, time: &Time) -> Option<DrawnClock> {
    if let Some(ride) = ride.filter(|_| g.riding) {
        return g.drawn_time(ride);
    }
    if let Some(t) = std::env::var("SSX_GHOST_TIME").ok().and_then(|v| v.parse::<f32>().ok()) {
        return Some(DrawnClock::Shared(t));
    }
    // fly mode: the app clock, looping 3 s after the longest replay
    let now = time.elapsed_secs();
    let epoch = *g.epoch.get_or_insert(now);
    let longest = g.list.iter().map(|e| e.rival.replay.duration()).fold(0.0f32, f32::max);
    Some(DrawnClock::Shared((now - epoch) % (longest + 3.0)))
}

/// Each ride execution's part of the holograms' racers ([`Ghosts::step_clocks`]), after the ride's step.
fn step_clocks(ride: Option<Res<crate::ride::Ride>>, ghosts: Option<ResMut<Ghosts>>) {
    if let (Some(ride), Some(mut ghosts)) = (ride, ghosts) {
        ghosts.step_clocks(&ride);
    }
}

impl Ghosts {
    /// The idle's placement, once the ride's world is there.
    fn place_idle(&mut self, ride: &crate::ride::Ride) {
        if self.idle_at.is_none()
            && let Some((p, q)) = self.slot
        {
            self.idle_at = ssx_physics::levelstart::offset_level_start(ride.world(), p).map(|o| (o, q));
        }
    }

    /// The ride's newest execution for the racers the holograms stand in for ([`slot`]): its head's trigger update
    /// (each racer's "Touch" in `end` where the last feed left it) and feed (each slot's clock on its racer's catch-up
    /// factor), then its score manager's racer loop (the factor's inputs, the finish). Once per execution, whoever
    /// calls first after the step (the step systems, [`Self::drawn_time`]).
    fn step_clocks(&mut self, ride: &crate::ride::Ride) {
        if !self.riding {
            return;
        }
        self.place_idle(ride);
        let (s, ev) = (&ride.session, &ride.session.event);
        let x = slot::Execution {
            steps: ride.steps,
            now: s.recorder.now(),
            race_start: s.last_race_start,
            running: ev.state == EventState::Running,
            waiting: ev.waiting,
            rewinding: ride.rewind_backwards,
            idle: ev.state == EventState::Idle && !ev.clock.running && ev.clock.seconds == 0.0,
        };
        match self.feed.take(&x) {
            slot::Take::Nothing => {}
            slot::Take::Reset => {
                for e in &mut self.list {
                    e.slot = slot::Slot::new(&e.rival.replay);
                }
            }
            slot::Take::Step { dt, race_start, score } => {
                let idle = self.idle_at.map(|(p, _)| p);
                let set = &ride.world().triggers;
                let touches_end = |p: Vec3| {
                    set.touching(p, ssx_physics::triggers::PLAYER_TOUCH_RADIUS, ssx_physics::triggers::IG_GHOST)
                        .any(|i| set.volumes[i].name == "end")
                };
                let (course, player_y) = (ev.setup.course, ride.state.traj.y);
                for e in &mut self.list {
                    let slot = &mut e.slot;
                    slot.touch(slot.place(idle).is_some_and(touches_end));
                    slot.feed(&e.rival.replay, e.rival.curve.as_ref(), race_start, dt);
                    if score {
                        slot.score(course, slot.place(idle).map(|p| p.y), player_y);
                    }
                }
            }
        }
    }

    /// The drawn frame's clock for `ride`: each racer's slot clock less the frame's lag behind the newest execution
    /// ([`DrawnClock::Ride`]); `None` before the race start.
    pub fn drawn_time(&mut self, ride: &crate::ride::Ride) -> Option<DrawnClock> {
        if !self.riding {
            return None;
        }
        self.step_clocks(ride);
        if !self.list.iter().any(|e| e.slot.running) {
            return None;
        }
        let behind =
            ((ride.steps as f32 / ssx_physics::SIM_HZ - ride.render_time) * ssx_physics::SIM_HZ).clamp(0.0, 1.0);
        Some(DrawnClock::Ride { behind })
    }

    /// The ghosts the renderer draws on `t`: each visible rival's replay id and its root position — the
    /// `trajectory_position` of the block its playback gives at its time ([`GhostEntity::play_to`]), or the idle's
    /// start-slot placement before the race. `HUD_GhostList` projects the ghost entity's transform, so the labels use
    /// exactly this pose.
    pub fn drawn(&mut self, t: Option<DrawnClock>) -> Vec<(u64, Vec3)> {
        if t.is_none()
            && self.riding
            && let Some((at, _)) = self.idle_at
        {
            return self.list.iter().map(|e| (u64::from(e.rival.replay.id), at)).collect();
        }
        let course = self.course;
        self.list
            .iter_mut()
            .filter_map(|e| {
                let shown = t.and_then(|c| e.drawn_time(c)).unwrap_or(0.0);
                e.play_to(shown, course);
                let p = e.play.pose(&e.rival.replay).filter(|_| e.play.playing())?.trajectory_position;
                Some((u64::from(e.rival.replay.id), Vec3::from_array(p)))
            })
            .collect()
    }
}

fn update(
    time: Res<Time>,
    ride: Option<Res<crate::ride::Ride>>,
    ghosts: Option<ResMut<Ghosts>>,
    mut transforms: Query<&mut Transform>,
    mut visibility: Query<&mut Visibility>,
    mut hud: ResMut<GhostHud>,
) {
    let Some(mut ghosts) = ghosts else { return };
    let t = ghost_time(&mut ghosts, ride.as_deref(), &time);
    // a held ride: dt 0 (0x829E6860)
    let held = ride.as_deref().is_some_and(|r| r.hold);
    let dt_ticks = if held { 0.0 } else { (time.delta_secs() * 60.0).min(4.0) };
    let g = &mut *ghosts;
    if let Some(ride) = ride.as_deref() {
        g.place_idle(ride);
    }
    let course = g.course;
    for e in &mut g.list {
        // before the race start: the idle at the start slot (`nis.md` §6)
        if t.is_none()
            && g.riding
            && let Some((at, q)) = g.idle_at
            && let Some((pose, p)) = e.anim.idle_pose(&g.info.ghost, dt_ticks, at.to_array(), q.to_array())
        {
            if let Ok(mut v) = visibility.get_mut(e.root) {
                *v = Visibility::Inherited;
            }
            let mut records = world_records(&g.info.ghost.rig, &pose.nodes, Vec3::from_array(p));
            // the ice axes as on the replay path
            for &op in &g.info.axes {
                crate::rider::skin::prop_in_hands(&g.info.ghost.rig, &mut records, op, 0.0);
            }
            for (&entity, r) in e.nodes.iter().zip(&records) {
                if let Ok(mut tr) = transforms.get_mut(entity) {
                    *tr = record_transform(r);
                }
            }
            continue;
        }
        // the block the playback gives at the frame's time (none while its ring holds fewer than two: the element keeps
        // what it had); hidden once its playback ended
        e.play_to(t.and_then(|c| e.drawn_time(c)).unwrap_or(0.0), course);
        let visible = e.play.playing();
        if let Ok(mut v) = visibility.get_mut(e.root) {
            *v = if visible { Visibility::Inherited } else { Visibility::Hidden };
        }
        let Some(pose) = e.play.pose(&e.rival.replay).filter(|_| visible) else { continue };
        // `GhostIceAxeEquipped` (the replay's gear flag bit 1, 0x82501438): weight 1
        let axe = if t.is_some() && e.rival.replay.header.gear_flags & 2 != 0 { 1.0 } else { 0.0 };
        let records = ghost_records(&mut e.anim, &g.info, &pose, dt_ticks, axe);
        for (&entity, r) in e.nodes.iter().zip(&records) {
            if let Ok(mut tr) = transforms.get_mut(entity) {
                *tr = record_transform(r);
            }
        }
    }
    hud.line = hud_line(g, t, ride.as_deref());
}

/// The HUD line (ASCII): per rival its value, progress, the gap at the player's newest split and, in a ride, its slot's
/// clock and catch-up factor.
fn hud_line(g: &Ghosts, t: Option<DrawnClock>, ride: Option<&crate::ride::Ride>) -> String {
    let course = ride.and_then(|r| r.session.event.setup.course).or(g.course);
    let race = ride.and_then(|r| r.session.event.setup.event_type).is_none_or(EventType::is_race);
    let split = ride.and_then(|r| r.session.event.split_times.last().copied());
    let clock = |ms: u32| format!("{}:{:06.3}", ms / 60_000, (ms % 60_000) as f32 / 1000.0);
    let items: Vec<String> = g
        .list
        .iter()
        .map(|e| {
            let r = &e.rival;
            let value = if race { clock(r.value) } else { r.value.to_string() };
            let state = match e.play.position().filter(|_| e.play.playing()) {
                None => "gone".to_string(),
                Some(p) => course.map_or(format!("y {:.0}", p[1]), |c| format!("{:.0}%", 100.0 * c.progress(p[1]))),
            };
            // against the ghost time the rival reached that split at ([`GhostEntity::split_at`]), once it has
            let gap = split
                .and_then(|(k, ms)| Some(ms as f32 / 1000.0 - (*e.split_at.get(usize::try_from(k).ok()?)?)?))
                .map_or(String::new(), |d| format!(" {:+.2} s", d));
            let slot = match t {
                Some(DrawnClock::Ride { .. }) => {
                    let s = &e.slot;
                    format!(" | clock {:.1} s x{:.2} lead {:+.0} m", s.clock.seconds, s.factor, s.lead)
                }
                _ => String::new(),
            };
            format!("{} {value} {state}{gap}{slot}", r.short())
        })
        .collect();
    let when = match t {
        None => "waiting for the start".into(),
        Some(DrawnClock::Ride { .. }) => "racing".into(),
        Some(DrawnClock::Shared(t)) => format!("{t:.1} s"),
    };
    let split = split.map_or(String::new(), |(k, _)| format!(" | gaps at split #{}, + = behind", k + 1));
    format!("\nGHOSTS ({when}{split}): {}\n", items.join(" | "))
}

#[cfg(test)]
mod tests {
    #[test]
    fn channel_tables_match_the_rewind() {
        assert_eq!(ssx_formats::ghost::ROTATION_CHANNELS, ssx_physics::graph::REWIND_ROTATIONS);
        assert_eq!(ssx_formats::ghost::TRANSLATION_CHANNELS, ssx_physics::graph::REWIND_TRANSLATIONS);
    }
}
