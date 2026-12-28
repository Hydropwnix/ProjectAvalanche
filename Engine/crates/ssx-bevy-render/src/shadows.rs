//! The game's shadows: the sun's three orthographic cascades fitted like `ShadowManagerRenderObj` (FUN_82FC3DC8) into
//! Bevy's directional shadow map (one 1024² layer each, depth stored as the game's 1 − z_ndc), the character shadow's
//! and the contact shadow's 128² maps as two more shadows-only lights drawing only the rider (`Docs/research/
//! keylight.md` §3, §11c; the fit: §"Moved from the code").

use bevy::camera::visibility::RenderLayers;
use bevy::light::cascade::Cascade;
use bevy::light::{CascadeShadowConfig, Cascades, DirectionalLightShadowMap, SimulationLightSystems};
use bevy::mesh::skinning::SkinnedMesh;
use bevy::pbr::MeshPipelineKey;
use bevy::prelude::*;
use bevy::render::render_resource::{Face, RenderPipelineDescriptor};
use bevy::shader::ShaderDefVal;
use ssx_config::port_options::ShadowQuality;
use ssx_formats::fxo::state;

use crate::fx_states;
use ssx_bevy_core::camera::GameProjection;
use ssx_bevy_core::ride_shared::{RideRenderState, RideRenderSync, RiderRoot};

/// Split blend λ and cascade count (0x8219E848); the shadow distance D (400 m) and the map size (scrape: 1024²) are
/// [`ShadowQuality::Original`]'s, the player's level ([`ShadowSettings`]) chooses them.
const SPLIT_LAMBDA: f32 = 0.65;
pub const CASCADES: usize = 3;
/// Depth range of every cascade box toward the light (0x8219E504).
const DEPTH_RANGE: f32 = 1000.0;

/// The light-view rotation of `Doff` (rows R0, R1, R2).
pub(crate) fn light_view(doff: Vec3) -> Mat3 {
    let r2 = doff.normalize();
    let r0 = Vec3::Y.cross(r2).normalize();
    let r1 = r2.cross(r0);
    Mat3::from_cols(r0, r1, r2).transpose()
}

/// Bevy's cascades of the boxes [`game_cascade_boxes`] fitted for `doff`.
fn cascades_of(doff: Vec3, boxes: &[(Vec3, Vec3, f32)]) -> Vec<Cascade> {
    let world_from_light = Mat4::from_mat3(light_view(doff).transpose());
    boxes.iter().map(|&(min, max, t)| cascade(world_from_light, ortho(min, max, 1.0), t)).collect()
}

/// The game's three cascades' boxes for a camera (world transform, near and far plane distances; FUN_82FC1700,
/// FUN_82FC2470) in the light view ([`light_view`]: no translation, the light view's eye is the world's origin,
/// 0x82FC3E38) and their texel sizes, over the shadow distance `reach` in maps of `map_size`² (the game's: 400 m, 1024).
pub fn game_cascade_boxes(
    doff: Vec3,
    camera: &GlobalTransform,
    (near, far): (f32, f32),
    reach: f32,
    map_size: u32,
) -> [(Vec3, Vec3, f32); CASCADES] {
    let lv = light_view(doff);
    let axis = |z: f32| lv * camera.transform_point(Vec3::new(0.0, 0.0, z));
    let (n, a) = (-near, -far);
    let f = n - reach;
    let split = |p: f32| {
        let c = SPLIT_LAMBDA * n * (f / n).powf(p) + (1.0 - SPLIT_LAMBDA) * (n + (f - n) * p);
        (c - n) / (f - n)
    };
    let s = [0.0, split(1.0 / 3.0), split(2.0 / 3.0), 1.0];
    let ratio = reach / (a - n).abs();
    let zf = a * ratio;
    let zr = axis((zf + n) / 2.0).z - (zf - n).abs() / 2.0;
    std::array::from_fn(|i| {
        let (zf_i, zn_i) = (a * s[i + 1] * ratio, if i == 0 { n } else { 0.0 });
        let span = (zf_i - zn_i).abs();
        let r = span / 2.0;
        let c = axis((zf_i + zn_i) / 2.0);
        let t = span / map_size as f32;
        let snap = |v: Vec3| (v / t).floor() * t;
        let min = snap(Vec3::new(c.x - r, c.y - r, -zr - DEPTH_RANGE));
        let max = snap(Vec3::new(c.x + r, c.y + r, -zr));
        (min, max, t)
    })
}

/// The game's off-centre D3DX ortho of a light-space box with z stored
/// as 1 − z_ndc; `viewport` < 1: the top-left fraction.
fn ortho(min: Vec3, max: Vec3, viewport: f32) -> Mat4 {
    let (w, h, dz, s) = (max.x - min.x, max.y - min.y, min.z - max.z, viewport);
    Mat4::from_cols(
        Vec4::new(2.0 * s / w, 0.0, 0.0, 0.0),
        Vec4::new(0.0, 2.0 * s / h, 0.0, 0.0),
        Vec4::new(0.0, 0.0, -1.0 / dz, 0.0),
        Vec4::new(-s * (min.x + max.x) / w + s - 1.0, -s * (min.y + max.y) / h + 1.0 - s, 1.0 - min.z / dz, 1.0),
    )
}

fn cascade(world_from_light: Mat4, clip_from_light: Mat4, texel_size: f32) -> Cascade {
    Cascade {
        world_from_cascade: world_from_light,
        clip_from_cascade: clip_from_light,
        clip_from_world: clip_from_light * world_from_light.transpose(),
        texel_size,
    }
}

/// The character shadow map (main.scrape `RenderCharacterShadow`: 128², gShadowPass 3).
pub const CHARACTER_MAP_SIZE: usize = 128;
const CHARACTER_MARGIN: f32 = 1.5;
const CHARACTER_DEPTH: f32 = 500.0;
/// Render layer of the character shadow light (the rider's meshes; the cameras carry it too, or Bevy gives no map).
pub const CHARACTER_LAYER: usize = 1;

/// The character shadow's box (FUN_82FC2BB0): the character's AABB in the light view ×1.5, 500 m deep, a 128² viewport
/// of the `map_size`² map.
pub fn character_cascade(doff: Vec3, min: Vec3, max: Vec3, map_size: u32) -> Cascade {
    let lv = light_view(doff);
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for i in 0..8 {
        let corner = Vec3::select(BVec3::new(i & 1 != 0, i & 2 != 0, i & 4 != 0), max, min);
        lo = lo.min(lv * corner);
        hi = hi.max(lv * corner);
    }
    let (centre, half) = ((lo + hi) * 0.5, (hi - lo).abs() * 0.5 * CHARACTER_MARGIN);
    let (lo, hi) = (centre - half, centre + half);
    let top = hi.z;
    let min = Vec3::new(lo.x, lo.y, -top);
    let max = Vec3::new(hi.x, hi.y, -top + CHARACTER_DEPTH);
    let viewport = CHARACTER_MAP_SIZE as f32 / map_size as f32;
    cascade(Mat4::from_mat3(lv.transpose()), ortho(min, max, viewport), (max.x - min.x) / CHARACTER_MAP_SIZE as f32)
}

/// The contact shadow map (main.scrape `RenderContactShadow`, gShadowPass 4) and its box depth (0x8219E508).
pub const CONTACT_MAP_SIZE: usize = 128;
const CONTACT_DEPTH: f32 = 0.55;
/// The contact box's half size per axis: × half the character box's extent (0x82FC3718–0x82FC372C, 0x8219E510).
const CONTACT_MARGIN: f32 = 1.5;
/// `shadow_depth_bias` that tells the receivers the contact light from the character light (`game_lighting.wesl`).
pub const CONTACT_LIGHT_MARK: f32 = 1.0;

/// The contact shadow's view and box (0x82FC4078–0x82FC44D4, FUN_82FC34C0; `keylight.md` §11c), a 128² viewport of the
/// `map_size`² map: the contact `p`, the ground orientation `ground` (its matrix's columns X, N, Z:
/// [`ssx_bevy_core::ride_shared::ground_orientation`]) and the depth below the snow.
pub fn contact_cascade(p: Vec3, ground: Quat, depth: f32, (min, max): (Vec3, Vec3), map_size: u32) -> Cascade {
    let (x, n, z) = (ground * Vec3::X, ground * Vec3::Y, ground * Vec3::Z);
    let rotation = Mat4::from_mat3(Mat3::from_cols(x, z, -n).transpose());
    let light_from_world = Mat4::from_translation(Vec3::new(0.0, 0.0, depth)) * rotation * Mat4::from_translation(-p);
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN_POSITIVE));
    for i in 0..8 {
        let corner = Vec3::select(BVec3::new(i & 1 != 0, i & 2 != 0, i & 4 != 0), max, min);
        let c = light_from_world.transform_point3(corner);
        lo = lo.min(c);
        hi = hi.max(c);
    }
    let half = (hi - lo).abs() * 0.5 * CONTACT_MARGIN;
    let viewport = CONTACT_MAP_SIZE as f32 / map_size as f32;
    let clip_from_light = ortho(Vec3::new(-half.x, -half.y, 0.0), Vec3::new(half.x, half.y, CONTACT_DEPTH), viewport);
    Cascade {
        world_from_cascade: light_from_world.inverse(),
        clip_from_cascade: clip_from_light,
        clip_from_world: clip_from_light * light_from_world,
        texel_size: 2.0 * half.x / CONTACT_MAP_SIZE as f32,
    }
}

/// The shadow-casting sun with the game's cascade count and map size.
pub fn sun_components(travel: Vec3, illuminance: f32) -> impl Bundle {
    (
        DirectionalLight {
            illuminance,
            shadow_maps_enabled: true,
            // the receiver applies the game's bias (`game_lighting.wesl`)
            shadow_depth_bias: 0.0,
            shadow_normal_bias: 0.0,
            ..default()
        },
        Transform::default().looking_to(travel, Vec3::Y),
        // only the cascade count is used: `fit_cascades` replaces Bevy's fit
        CascadeShadowConfig {
            bounds: vec![ShadowQuality::GAME_REACH; CASCADES],
            overlap_proportion: 0.0,
            minimum_distance: 0.5,
        },
        GameSun { doff: -travel },
        CascadeFit::default(),
    )
}

/// The cascades as last fitted, for the terrain's per-view choice (`render::terrain`, the views 1–3 of
/// `VisManager_SetupFrameViews` 0x82FB66F0): the camera, the light view (world → light) and each cascade's box in it.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct CascadeFit {
    pub camera: Option<Entity>,
    pub light: Mat3,
    pub boxes: [(Vec3, Vec3); CASCADES],
}

/// The light direction the cascades are fitted to (`Doff`, towards the light).
#[derive(Component, Clone, Copy, Debug)]
pub struct GameSun {
    pub doff: Vec3,
}

/// The character shadow's light: shadows only, one cascade = the character box, the rider's meshes only.
pub fn character_light_components(travel: Vec3) -> impl Bundle {
    (
        DirectionalLight {
            illuminance: 0.0,
            shadow_maps_enabled: false,
            shadow_depth_bias: 0.0,
            shadow_normal_bias: 0.0,
            ..default()
        },
        Transform::default().looking_to(travel, Vec3::Y),
        CascadeShadowConfig { bounds: vec![CHARACTER_DEPTH], overlap_proportion: 0.0, minimum_distance: 0.5 },
        RenderLayers::layer(CHARACTER_LAYER),
        GameCharacterShadow { doff: -travel },
    )
}

#[derive(Component, Clone, Copy, Debug)]
pub struct GameCharacterShadow {
    pub doff: Vec3,
}

/// The contact shadow's light: shadows only, one cascade = the contact box, marked by [`CONTACT_LIGHT_MARK`].
fn contact_light_components() -> impl Bundle {
    (
        Name::new("contact shadow light"),
        DirectionalLight {
            illuminance: 0.0,
            shadow_maps_enabled: false,
            shadow_depth_bias: CONTACT_LIGHT_MARK,
            shadow_normal_bias: 0.0,
            ..default()
        },
        Transform::default().looking_to(Vec3::NEG_Y, Vec3::Z),
        CascadeShadowConfig { bounds: vec![CHARACTER_DEPTH], overlap_proportion: 0.0, minimum_distance: 0.5 },
        RenderLayers::layer(CHARACTER_LAYER),
        GameContactShadow,
    )
}

#[derive(Component, Clone, Copy, Debug)]
pub struct GameContactShadow;

/// The rig's `Board` joint: the board item's bone palette.
#[derive(Resource, Default)]
struct CharacterBoardJoint(Option<Entity>);

/// The character's world AABB of this frame (shadow manager +0x3B0 / +0x3C0); `None` without a drawn character.
#[derive(Resource, Default)]
struct CharacterAabb(Option<(Vec3, Vec3)>);

/// The player's shadow level (`settings.json`'s `shadow_quality`, `--shadow-quality`): the cascades' map size and reach.
/// Set before the plugin's build or at any time later (the map follows the next frame).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShadowSettings(pub ShadowQuality);

pub struct GameShadowPlugin;

/// The game's cascades fitted, for the `Camera3d` views alone ([`lit_views_only`]): after Bevy's cascades are built,
/// before the lights' frusta are made from them.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShadowFitSystems;

impl Plugin for GameShadowPlugin {
    fn build(&self, app: &mut App) {
        let quality = app.world().get_resource::<ShadowSettings>().copied().unwrap_or_default();
        app.insert_resource(quality)
            .insert_resource(DirectionalLightShadowMap { size: quality.0.map_size() as usize })
            .add_systems(Update, follow_shadow_settings.run_if(resource_changed::<ShadowSettings>))
            .init_resource::<CharacterBoardJoint>()
            .init_resource::<CharacterAabb>()
            .add_systems(ssx_bevy_core::level_scope::LevelStartup, |mut commands: Commands| {
                commands.spawn(contact_light_components());
            })
            .add_systems(
                PostUpdate,
                (lit_views_only, tag_character_casters, fit_cascades, fit_character, fit_contact)
                    .chain()
                    .in_set(ShadowFitSystems)
                    // the contact shadow's fit reads the frame's copy of the ride's caster
                    .after(RideRenderSync)
                    .after(SimulationLightSystems::UpdateDirectionalLightCascades)
                    .before(SimulationLightSystems::UpdateLightFrusta),
            );
        // a lighting cross-fade's frame: the shadows' light follows `Doff`
        use crate::lighting::fade::{LightingFadeSet, faded};
        app.add_systems(Update, follow_lighting.after(LightingFadeSet).run_if(faded));
    }
}

/// Bevy's cascades of the views that draw no lit 3-D geometry taken out: every camera but the game's `Camera3d`s.
// Docs/architecture/performance.md §50.2
// PORT(choice): only `Camera3d` views keep the lights' cascades. Bevy 0.20 builds cascades for every active camera
// with a `Projection` (bevy_light 0.20 `build_directional_light_cascades`; `Camera2d` requires an orthographic one),
// culls every shadow caster against each view's cascade frusta (`check_dir_light_mesh_visibility`, which also marks
// what they keep visible, so it is extracted), and the terrain filters its parts for each of them
// (`terrain::path::terrain_views`); bevy_pbr 0.20 copies their lists to the render world (`extract_lights`) but makes
// shadow views for `Camera3d` views alone (`prepare_lights`' view query, `With<Camera3d>`), so a 2-D camera's
// cascades are never drawn. The game's 2-D cameras (the level's UI at a resolution scale, the present camera with a
// render height, the movie, the performance overlay) lose them after Bevy's build and before the frusta are made from
// them, and the game's fits below are made for `Camera3d` views only. A model view's camera (world's `model_view`, a
// `Camera3d` on render layers of its own, which no light shares, so `prepare_lights` makes it no shadow view) loses
// them too, and no fit is made for it. The console's visibility manager had four
// views, the camera and its three cascades (`VisManager_SetupFrameViews` 0x82FB66F0; the cascades fitted by
// FUN_82FC3DC8), and its UI none.
fn lit_views_only(views: Query<(), ssx_bevy_core::model_view::GameCamera3d>, mut lights: Query<&mut Cascades>) {
    for mut cascades in &mut lights {
        // (changed only when a view is taken out)
        if cascades.cascades.keys().any(|view| !views.contains(*view)) {
            cascades.cascades.retain(|view, _| views.contains(*view));
        }
    }
}

/// The player's level changed: Bevy's map size follows (its directional shadow texture is made at that size).
fn follow_shadow_settings(settings: Res<ShadowSettings>, mut map: ResMut<DirectionalLightShadowMap>) {
    let size = settings.0.map_size() as usize;
    if map.size != size {
        map.size = size;
        info!("shadows: {} ({size}² maps, {} m)", settings.0, settings.0.reach());
    }
}

/// The lighting changed: the cascades' and the character shadow's light direction (0x82FC3E2C).
fn follow_lighting(
    lighting: Res<crate::lighting::GameLighting>,
    mut suns: Query<(&mut GameSun, &mut Transform), Without<GameCharacterShadow>>,
    mut characters: Query<(&mut GameCharacterShadow, &mut Transform), Without<GameSun>>,
) {
    let doff = lighting.sun_offset;
    for (mut sun, mut transform) in &mut suns {
        sun.doff = doff;
        *transform = Transform::default().looking_to(-doff, Vec3::Y);
    }
    for (mut light, mut transform) in &mut characters {
        light.doff = doff;
        *transform = Transform::default().looking_to(-doff, Vec3::Y);
    }
}

/// A level starts or ends: the character's joint and box start over.
pub fn reset_level(world: &mut World) {
    world.insert_resource(CharacterBoardJoint::default());
    world.insert_resource(CharacterAabb::default());
}

/// The rider's meshes into the character shadow's layer alone: no
/// caster of the sun's cascades (0x829A8988 → 0x829A8098).
fn tag_character_casters(
    mut commands: Commands,
    meshes: Query<Entity, (Added<Mesh3d>, Without<RenderLayers>)>,
    cameras: Query<Entity, (Added<Camera3d>, Without<RenderLayers>)>,
    names: Query<(Entity, &Name), Added<Name>>,
    parents: Query<&ChildOf>,
    roots: Query<(), With<RiderRoot>>,
    mut board: ResMut<CharacterBoardJoint>,
) {
    let layers = || RenderLayers::from_layers(&[0, CHARACTER_LAYER]);
    let in_rider = |e: Entity| parents.iter_ancestors(e).any(|a| roots.contains(a));
    for e in meshes.iter().filter(|&e| in_rider(e)) {
        commands.entity(e).insert(RenderLayers::layer(CHARACTER_LAYER));
    }
    for e in &cameras {
        commands.entity(e).insert(layers());
    }
    if let Some((e, _)) = names.iter().find(|(e, n)| n.as_str() == "Board" && in_rider(*e)) {
        board.0 = Some(e);
    }
}

/// The character's world AABB as the game builds it (0x829A8650, FUN_829F2630), then [`character_cascade`] per active
/// `Camera3d`.
#[allow(clippy::too_many_arguments)]
fn fit_character(
    cameras: Query<(Entity, &Camera), ssx_bevy_core::model_view::GameCamera3d>,
    mut lights: Query<(&GameCharacterShadow, &mut Cascades, &mut DirectionalLight)>,
    parts: Query<(Entity, &SkinnedMesh, &InheritedVisibility)>,
    transforms: Query<&GlobalTransform>,
    parents: Query<&ChildOf>,
    roots: Query<(), With<RiderRoot>>,
    (board, map): (Res<CharacterBoardJoint>, Res<DirectionalLightShadowMap>),
    mut aabb: ResMut<CharacterAabb>,
) {
    let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    let mut skinned = false;
    // the player character's items alone, as 0x829A8650 takes its own instance's
    let in_rider = |e: Entity| parents.iter_ancestors(e).any(|a| roots.contains(a));
    for (_, mesh, visibility) in parts.iter().filter(|(e, ..)| in_rider(*e)) {
        if !visibility.get() {
            continue;
        }
        skinned = true;
        for t in mesh.joints.iter().chain(board.0.iter()).filter_map(|&j| transforms.get(j).ok()) {
            min = min.min(t.translation());
            max = max.max(t.translation());
        }
    }
    aabb.0 = (skinned && min.x <= max.x).then_some((min, max));
    // `SSX_CHARACTER_SHADOW=off` (a debug switch)
    let enabled = std::env::var("SSX_CHARACTER_SHADOW").map_or(true, |v| v != "off");
    let active = enabled && aabb.0.is_some();
    for (light, mut cascades, mut directional) in &mut lights {
        if directional.shadow_maps_enabled != active {
            directional.shadow_maps_enabled = active;
        }
        if !active {
            continue;
        }
        let cascade = character_cascade(light.doff, min, max, map.size as u32);
        for (entity, camera) in &cameras {
            if camera.is_active {
                cascades.cascades.insert(entity, vec![cascade.clone()]);
            }
        }
    }
}

/// The contact the shadow is fitted to (P, the ground orientation, d): what 0x829A8650 copies into the shadow manager
/// each drawn frame, the character render state's ground contact at the render clock
/// ([`CasterContact`](ssx_bevy_core::ride_shared::CasterContact), interpolated with the drawn pose; the world's ride
/// copies it, [`RideRenderState`]); `None` while its flag is clear (`gShadowContactEnabled` off).
fn contact_of(ride: &RideRenderState) -> Option<(Vec3, Quat, f32)> {
    let c = ride.contact;
    c.active.then_some((c.position, c.ground, c.depth))
}

/// The contact shadow's cascade for every active `Camera3d` while `gShadowContactEnabled` and a character is drawn.
fn fit_contact(
    ride: Option<Res<RideRenderState>>,
    aabb: Res<CharacterAabb>,
    cameras: Query<(Entity, &Camera), ssx_bevy_core::model_view::GameCamera3d>,
    mut lights: Query<(&mut Cascades, &mut DirectionalLight), With<GameContactShadow>>,
    map: Res<DirectionalLightShadowMap>,
) {
    // `SSX_CONTACT_SHADOW=off` (a debug switch)
    let enabled = std::env::var("SSX_CONTACT_SHADOW").map_or(true, |v| v != "off");
    let contact = ride.as_deref().and_then(contact_of).filter(|_| enabled);
    let fit = contact.zip(aabb.0);
    for (mut cascades, mut directional) in &mut lights {
        if directional.shadow_maps_enabled != fit.is_some() {
            directional.shadow_maps_enabled = fit.is_some();
        }
        let Some(((p, ground, depth), (min, max))) = fit else { continue };
        let cascade = contact_cascade(p, ground, depth, (min, max), map.size as u32);
        for (entity, camera) in &cameras {
            if camera.is_active {
                cascades.cascades.insert(entity, vec![cascade.clone()]);
            }
        }
    }
}

pub(crate) fn fit_cascades(
    cameras: Query<(Entity, &GlobalTransform, &Projection, &Camera), ssx_bevy_core::model_view::GameCamera3d>,
    mut suns: Query<(&GameSun, &mut Cascades, Option<&mut CascadeFit>)>,
    settings: Res<ShadowSettings>,
    map: Res<DirectionalLightShadowMap>,
) {
    for (sun, mut cascades, mut fit) in &mut suns {
        for (entity, transform, projection, camera) in &cameras {
            if !camera.is_active {
                continue;
            }
            // the near / far corners of the game's projection, A.z = −far, C.z = −near
            let (near, far) = match projection {
                Projection::Custom(c) => match c.get::<GameProjection>() {
                    Some(p) => (p.near, p.far),
                    None => continue,
                },
                Projection::Perspective(p) => (p.near, p.far),
                Projection::Orthographic(_) => continue,
            };
            let boxes = game_cascade_boxes(sun.doff, transform, (near, far), settings.0.reach(), map.size as u32);
            cascades.cascades.insert(entity, cascades_of(sun.doff, &boxes));
            if let Some(fit) = fit.as_deref_mut() {
                *fit = CascadeFit {
                    camera: Some(entity),
                    light: light_view(sun.doff),
                    boxes: boxes.map(|(min, max, _)| (min, max)),
                };
            }
        }
    }
}

/// The cull mode of a material's shadow-cascade pass (a pipeline key).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Reflect)]
pub struct ShadowPassKey {
    /// 0 none, 1 back faces, 2 front faces culled.
    cull: u8,
}

impl ShadowPassKey {
    pub fn new(cull: Option<Face>) -> Self {
        ShadowPassKey { cull: cull.map_or(0, |f| if f == Face::Back { 1 } else { 2 }) }
    }

    /// Both faces: a map's own surfaces (SSX Tricky's are one-sided, the inside of a tunnel or a hall facing in, so the
    /// sun seeing their backs would shine through them).
    pub fn two_sided() -> Self {
        Self::new(None)
    }

    /// The CULLMODE of the cascade pass `technique`, back faces culled if the effect is unavailable.
    pub fn of(effect: &str, technique: &str) -> Self {
        match fx_states::cull(effect, technique) {
            Ok(cull) => Self::new(cull),
            Err(e) => {
                warn!("{effect} shadow pass: {e:#}; back faces culled");
                Self::new(Some(Face::Back))
            }
        }
    }

    fn face(self) -> Option<Face> {
        match self.cull {
            0 => None,
            1 => Some(Face::Back),
            _ => Some(Face::Front),
        }
    }
}

/// The game's shadow-pass states on Bevy's directional shadow
/// pipeline: the cull mode, depth clipping at the near plane. Every game family calls it for every pipeline, so the
/// level camera's depth prepass is turned off here too (`render::gbuffer::depth_prepass_writes`: no depth written by
/// the families not made exact for it; the terrain and the objects turn it on again).
pub fn specialize_shadow_pass(
    descriptor: &mut RenderPipelineDescriptor,
    mesh_key: MeshPipelineKey,
    key: ShadowPassKey,
) {
    if crate::gbuffer::is_depth_prepass(descriptor, mesh_key) {
        crate::gbuffer::depth_prepass_writes(descriptor, false);
        return;
    }
    if !mesh_key.contains(MeshPipelineKey::UNCLIPPED_DEPTH_ORTHO) {
        return;
    }
    descriptor.primitive.cull_mode = key.face();
    descriptor.primitive.unclipped_depth = false;
    // the emulation's frag_depth output was the only reason for PREPASS_FRAGMENT in a shadow pass
    let emulation = |defs: &mut Vec<ShaderDefVal>| {
        defs.retain(|d| {
            let (ShaderDefVal::Bool(name, _) | ShaderDefVal::Int(name, _) | ShaderDefVal::UInt(name, _)) = d;
            name != "UNCLIPPED_DEPTH_ORTHO_EMULATION" && name != "PREPASS_FRAGMENT"
        })
    };
    emulation(&mut descriptor.vertex.shader_defs);
    if let Some(fragment) = &mut descriptor.fragment {
        emulation(&mut fragment.shader_defs);
    }
}

/// The shadow pass's alpha test (`shadow_alpha.wesl`): x = ALPHAREF / 255 or −1; y = 1 for max(diffuse.a, glowEnable).
pub fn shadow_alpha(effect: &str, technique: &str, glow_enable: f32) -> Vec4 {
    let get = |s| fx_states::render_state(effect, technique, s);
    let (Ok(test), Ok(reference), Ok(func)) =
        (get(state::ALPHATESTENABLE), get(state::ALPHAREF), get(state::ALPHAFUNC))
    else {
        return Vec4::new(-1.0, 0.0, 0.0, 0.0);
    };
    if test == 0 || func != 4 {
        return Vec4::new(-1.0, 0.0, 0.0, 0.0);
    }
    let reads_glow = fx_states::pixel_shader_reads(effect, technique, "glowEnable").unwrap_or(false);
    Vec4::new(reference as f32 / 255.0, if reads_glow { glow_enable } else { 0.0 }, 0.0, 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only `Camera3d` views keep the lights' cascades (Bevy draws shadow views for those alone); a light whose
    /// cascades are all a `Camera3d`'s is left as it is, its change detection not fired.
    #[test]
    fn only_the_3d_views_keep_cascades() {
        use bevy::ecs::entity::EntityHashMap;
        use bevy::ecs::system::RunSystemOnce;
        let mut world = World::new();
        let level = world.spawn(Camera3d::default()).id();
        let ui = world.spawn(Camera2d).id();
        let present = world.spawn(Camera2d).id();
        let three = || vec![Cascade::default(); 3];
        let cascades: EntityHashMap<_> = [(level, three()), (ui, three()), (present, three())].into_iter().collect();
        let light = world.spawn(Cascades { cascades }).id();
        world.run_system_once(lit_views_only).expect("lit_views_only runs");
        let kept = &world.get::<Cascades>(light).expect("the light's cascades").cascades;
        assert_eq!(kept.keys().copied().collect::<Vec<_>>(), [level]);
        assert_eq!(kept.get(&level).map(Vec::len), Some(3));
        world.clear_trackers();
        world.run_system_once(lit_views_only).expect("lit_views_only runs");
        assert!(!world.entity(light).get_ref::<Cascades>().expect("the light's cascades").is_changed());
    }

    /// The cascade (0, 1, 2; 3 = none) ss_shadow picks for a world point.
    fn pick(cascades: &[Cascade], p: Vec3) -> usize {
        let edge = 0.5 - 2.0 / 1024.0;
        cascades
            .iter()
            .position(|c| {
                let clip = c.clip_from_world * p.extend(1.0);
                let ci = Vec3::new(0.5 * clip.x, -0.5 * clip.y, 0.5 - clip.z);
                ci.x.abs() < edge && ci.y.abs() < edge && ci.z.abs() < 0.5
            })
            .unwrap_or(3)
    }

    #[test]
    fn cascades_cover_the_view_axis() {
        // Camera 1000 m up looking north and slightly down; light from the south-west, 30° high.
        let camera = GlobalTransform::from(
            Transform::from_xyz(0.0, 1000.0, 0.0).looking_to(Vec3::new(0.0, -0.2, -1.0), Vec3::Y),
        );
        let doff = Vec3::new(-0.6, 0.5, 0.6).normalize();
        let cascades = cascades_of(doff, &game_cascade_boxes(doff, &camera, (0.5, 8000.0), 400.0, 1024));
        let forward = camera.forward().as_vec3();
        let at = |d: f32| pick(&cascades, camera.translation() + forward * d);
        assert_eq!((at(5.0), at(30.0)), (0, 0));
        assert_eq!(at(80.0), 1);
        assert_eq!((at(200.0), at(350.0)), (2, 2));
        assert_eq!(at(600.0), 3);
        // Light-view depth: the receiver's z_ndc grows away from the light.
        let p = camera.translation() + forward * 20.0;
        let z = |q: Vec3| 1.0 - (cascades[0].clip_from_world * q.extend(1.0)).z;
        assert!(z(p - doff * 10.0) > z(p));
    }

    #[test]
    fn character_box_fills_its_viewport() {
        let doff = Vec3::new(0.3, 0.8, 0.2).normalize();
        let (min, max) = (Vec3::new(10.0, 100.0, -5.0), Vec3::new(11.0, 101.8, -4.4));
        let c = character_cascade(doff, min, max, 1024);
        let clip = |p: Vec3| (c.clip_from_world * p.extend(1.0)).truncate();
        let edge = -1.0 + 2.0 * CHARACTER_MAP_SIZE as f32 / 1024.0;
        for i in 0..8 {
            let corner = Vec3::select(BVec3::new(i & 1 != 0, i & 2 != 0, i & 4 != 0), max, min);
            let q = clip(corner);
            // Inside the ×1.5 box: strictly within the 128² viewport, below the near plane (z' < 1).
            assert!(q.x > -1.0 && q.x < edge && q.y < 1.0 && q.y > -edge && q.z > 0.0 && q.z < 1.0, "{q}");
        }
        // Stored depth 1 − z_ndc falls away from the light; 500 m below the top is the far plane.
        let centre = (min + max) * 0.5;
        assert!(clip(centre - doff).z < clip(centre).z);
        assert!(clip(centre - doff * 600.0).z < 0.0);
    }

    #[test]
    fn ground_frame_matches_the_game() {
        // 0x82AC5CD8 emulated for N = normalize(0.3, 0.9, 0.1): rows X, N, Z of the quaternion's matrix.
        let frame = |n: Vec3| {
            let q = ssx_bevy_core::ride_shared::ground_orientation(n);
            (q * Vec3::X, q * Vec3::Y, q * Vec3::Z)
        };
        let (x, n, z) = frame(Vec3::new(0.3, 0.9, 0.1));
        assert!(x.abs_diff_eq(Vec3::new(-0.0331, -0.0994, 0.9945), 2e-4), "{x}");
        assert!(n.abs_diff_eq(Vec3::new(0.3145, 0.9435, 0.1048), 2e-4), "{n}");
        assert!(z.abs_diff_eq(Vec3::new(-0.9487, 0.3162, 0.0), 2e-4), "{z}");
        // N.z >= N.x: the reference axis is +X.
        let (x, _, z) = frame(Vec3::new(0.0, 0.8, 0.6));
        assert!(x.abs_diff_eq(Vec3::X, 1e-6) && z.abs_diff_eq(Vec3::new(0.0, -0.6, 0.8), 1e-6));
    }

    #[test]
    fn contact_box_matches_the_emulated_fit() {
        // FUN_82FC34C0 emulated (P = 0, N = +Y, d = 0, AABB (−0.5, 0, −0.3)…(0.5, 1.8, 0.3)): world → game
        // clip u = 1.3333·x, v = 2.2222·z, z_ndc = 1.8182·y (half sizes 0.75, 0.45; depth 0.55).
        let up = ssx_bevy_core::ride_shared::ground_orientation(Vec3::Y);
        let c = contact_cascade(Vec3::ZERO, up, 0.0, (Vec3::new(-0.5, 0.0, -0.3), Vec3::new(0.5, 1.8, 0.3)), 1024);
        let q = (c.clip_from_world * Vec4::new(0.3, 0.2, -0.1, 1.0)).truncate();
        let s = CONTACT_MAP_SIZE as f32 / 1024.0;
        let (xc, yc, zn) = (0.3 * 4.0 / 3.0, -0.1 / 0.45, 0.2 / 0.55);
        let expected = Vec3::new(s * xc + s - 1.0, s * yc + 1.0 - s, 1.0 - zn);
        assert!(q.abs_diff_eq(expected, 1e-5), "{q} vs {expected}");
        // The near plane sits d up the normal from P: stored depth 1 there, 0 at 0.55 m above it.
        let (p, n, d) = (Vec3::new(10.0, 20.0, 30.0), Vec3::new(0.2, 0.9, -0.1).normalize(), 0.25);
        let c = contact_cascade(
            p,
            ssx_bevy_core::ride_shared::ground_orientation(n),
            d,
            (p - Vec3::ONE, p + Vec3::ONE),
            1024,
        );
        let z = |h: f32| (c.clip_from_world * (p + n * (d + h)).extend(1.0)).z;
        assert!((z(0.0) - 1.0).abs() < 1e-5 && z(CONTACT_DEPTH).abs() < 1e-5);
        // Bevy's view transform agrees with the clip matrix.
        let recomposed = c.clip_from_cascade * c.world_from_cascade.inverse();
        assert!(recomposed.abs_diff_eq(c.clip_from_world, 1e-4));
    }
}
