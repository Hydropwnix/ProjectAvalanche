//! The game's particle effects (`Docs/research/particles.md`): the rider's snow spray and other effects, the bots',
//! the helicopter's, the track's own (flares, smoke, clouds, mist, weather), the geotags', the tombstones', the sun's
//! glare and the avalanche trails — their records written once per 30 Hz update, stepped by the Lynx runtime ([`sim`])
//! every drawn frame on the last two updates' records interpolated at the render clock ([`snapshot`]) and drawn in the
//! post chain ([`render`]). The player's Particles off (`SSX_PARTICLES=off`) keeps the effects that show the player
//! something ([`Scope`]).

pub mod geotag;
pub mod inputs;
pub mod light;
mod live_spray;
mod load;
mod watched_spray;
pub use load::reload_textures;
pub mod render;
pub mod rider;
// API level 2 (modorders1): the scripts' placed effects
#[cfg(feature = "scripts")]
pub mod scripted;
pub mod shadow_query;
pub mod sim;
mod snapshot;
pub mod spray;
pub mod tombstone;
pub mod track;
mod update;
pub mod weather;

use std::sync::Arc;

use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use ssx_assets::particles::ParticleNode;

use crate::particles::sim::{EffectInstance, Registry, Rng, SetArena};
use crate::particles::spray::SnowSprayDriver;
use crate::particles::track::{DefCache, TrackEffects};
use crate::particles::weather::WeatherManager;
use crate::ride::Ride;
use load::build;
use ssx_bevy_render::post::GamePostCamera;
use update::update;

pub struct ParticlesPlugin;

impl Plugin for ParticlesPlugin {
    fn build(&self, app: &mut App) {
        // `RenderParticleFX` in the post chain's pass (the renderer's crate is below this one)
        ssx_bevy_render::post::set_particle_draw(render::draw);
        app.add_plugins(ExtractResourcePlugin::<ParticleFrame>::default()).init_resource::<ParticleFrame>();
        ssx_bevy_core::level_scope::scoped::<ParticleWorld>(app);
        app.add_systems(Update, sample_depth)
            .add_systems(PostUpdate, update.after(bevy::transform::TransformSystems::Propagate))
            .add_systems(Last, update::finish);
        crate::particles::render::build(app);
        shadow_query::plugin(app);
    }
}

/// A level starts or ends: nothing to draw.
pub fn reset_level(world: &mut World) {
    world.insert_resource(ParticleFrame::default());
}

pub struct ParticleTexture {
    pub name: String,
    pub size: UVec2,
    pub levels: Vec<Vec<u8>>,
}

/// What the render world draws this frame (extracted when changed).
#[derive(Resource, Clone, ExtractResource)]
#[extract_app(RenderApp)]
pub struct ParticleFrame {
    /// The draws, their uniforms (the light of a `bUseGlobalLighting` render action in them) and records.
    pub draws: Arc<render::FrameDraws>,
    pub textures: Arc<Vec<ParticleTexture>>,
    /// The lighting preset's constants the particle shaders read (ramp colours, attenuations, fog).
    pub light: ssx_bevy_render::lighting::game::GameLightUniform,
    /// Changes with every particle update (re-upload).
    pub serial: u64,
}

/// `vLightPosition`, `vLightColor`, `fLightRadius`, `fLightFalloff` for `bUseGlobalLighting` draws.
#[derive(Clone, Copy, Debug)]
pub struct ParticleLight {
    pub position: Vec3,
    pub colour: Vec4,
    pub radius: f32,
    pub falloff: f32,
}

impl Default for ParticleLight {
    fn default() -> Self {
        ParticleLight { position: Vec3::ZERO, colour: Vec4::ZERO, radius: 1.0, falloff: 1.0 }
    }
}

impl Default for ParticleFrame {
    fn default() -> Self {
        ParticleFrame {
            draws: Default::default(),
            textures: Default::default(),
            light: ssx_bevy_render::lighting::game::GameLightUniform::viewer_default(),
            serial: 0,
        }
    }
}

/// One effect slot of the rider's particle component: its node, Lynx instance and start / stop times.
struct SlotEffect {
    node: ParticleNode,
    instance: EffectInstance,
    behaviour: Option<Arc<inputs::Script>>,
    /// Slot +4 / +8 (s, −1 = none) and +0xC (switched off instantly).
    start: f32,
    stop: f32,
    instant: bool,
}

/// The rider's `SnowSpray` component and its slots.
struct Spray {
    effects: Vec<SlotEffect>,
    /// `[surface][kind]` → effect (the kickoff nodes are shared by the three rows).
    table: [[Option<usize>; 6]; 3],
    driver: SnowSprayDriver,
    inputs: crate::particles::inputs::Trackers,
}

/// A Global Event ride's racers' pool entry's spray: the entity whose component it is ([`Entry::entity_serial`] while
/// the entry has one) and the component.
///
/// [`Entry::entity_serial`]: ssx_physics::session::bots::spawner::Entry::entity_serial
struct StreamedSpray {
    entity: Option<u32>,
    spray: Spray,
}

/// The trail of one avalanche entity: its node slot, switched and blended by `MeshParticles_Apply` 0x82955578.
struct TrailSlot {
    set: usize,
    chunk: usize,
    node: ParticleNode,
    instance: EffectInstance,
    /// Slot +4 / +8 (s, −1 = none).
    start: f32,
    stop: f32,
    blend: Vec<(u8, f32)>,
}

/// The sun's glare (`particles.md` §5.9): the drop's own particle
/// component on the camera locator (0x8295B328), 500 m out.
struct SunSlot {
    node: ParticleNode,
    instance: EffectInstance,
    /// `normalize(dirLight_Direction)` of the drop's preset (0x824F1E08 → 0x82995EE8).
    dir: Vec3,
}

/// The camera locator's distance (`[0x8210D1D4]` = 500, 0x82995F40).
const SUN_DISTANCE: f32 = 500.0;

/// The level's particle effects ([`ParticleState`]) and the Lynx step of an update in flight: [`update::update`]
/// hands the state to a task of the compute pool and [`update::finish`] takes it back before the frame's extract.
#[derive(Resource)]
pub struct ParticleWorld(ssx_bevy_core::frame_task::FrameTask<ParticleState, update::Done>);

impl ParticleWorld {
    fn new(state: ParticleState) -> Self {
        ParticleWorld(ssx_bevy_core::frame_task::FrameTask::new(state))
    }
}

/// The debug switches the update reads, read once when the level's particle world is built (the process's environment
/// does not change while it runs).
#[derive(Clone, Debug, Default)]
struct Switches {
    /// `SSX_RIDER_TRICKY=awesome|super`: the Tricky state for the rider's `.pbs` inputs (`Some(true)` = super).
    tricky: Option<bool>,
    /// `SSX_PARTICLES_LOG=on|rider|heli`.
    log: Option<String>,
    /// `SSX_FX_HIDE=name[,name…]`: those effects updated but not drawn.
    hide: Vec<String>,
    /// `SSX_PRECIPITATION=x`: the WeatherManager's precipitation overridden.
    precipitation: Option<f32>,
}

impl Switches {
    fn from_env() -> Self {
        let var = |k: &str| std::env::var(k).ok();
        Switches {
            tricky: var("SSX_RIDER_TRICKY").and_then(|f| match f.as_str() {
                "awesome" => Some(false),
                "super" => Some(true),
                _ => None,
            }),
            log: var("SSX_PARTICLES_LOG").map(|v| v.to_ascii_lowercase()),
            hide: var("SSX_FX_HIDE")
                .filter(|v| !v.is_empty())
                .map(|v| v.split(',').map(|n| n.trim().to_owned()).collect())
                .unwrap_or_default(),
            precipitation: var("SSX_PRECIPITATION").as_deref().and_then(inputs::parse_precipitation),
        }
    }

    fn log_is(&self, value: &str) -> bool {
        self.log.as_deref() == Some(value)
    }
}

/// Everything the particle update keeps between its 30 Hz updates.
pub(crate) struct ParticleState {
    spray: Option<Spray>,
    /// The rider `spray` is drawn on while the player only watches ([`watched_spray`]).
    watched_spray: watched_spray::Watched,
    /// The bots' `lod_snowspray` components (`particles.md` §6.5), one per bot of the ride's `BotRace`.
    bot_sprays: Vec<Spray>,
    /// A network session's live racers' `lod_snowspray` components ([`live_spray`]).
    live_sprays: live_spray::LiveSprays,
    /// A Global Event ride's racers' pool (`ssx_physics::session::bots::spawner`): each entry's entity's
    /// `lod_snowspray` component, by entry (none without the spawner). Only a `BotSnowboarderRef` entity has one
    /// (`particles.md` §6.5); a streamed player's entry feeds its entity's from the stream's pose block.
    streamed_sprays: Vec<StreamedSpray>,
    sun: Option<SunSlot>,
    /// The rider's other effects ([`rider`]), loaded at the first update with a posed rig.
    rider: Option<rider::RiderEffects>,
    rider_tried: bool,
    /// The drop helicopter's game object's nodes on its joints, loaded once it is spawned.
    heli: Option<rider::RiderEffects>,
    heli_tried: bool,
    /// The definitions and texture names loaded so far.
    defs: DefCache,
    texture_names: Vec<String>,
    trails: Vec<TrailSlot>,
    /// The geotags' pickup bursts ([`geotag`]), one slot per collected entity.
    geotags: geotag::GeotagSlots,
    /// A survive event's tombstones ([`tombstone`]), one slot per tombstone entity.
    tombstones: tombstone::TombstoneSlots,
    /// The scripts' placed effects ([`scripted`], round modorders1).
    #[cfg(feature = "scripts")]
    scripted: scripted::ScriptSlots,
    track: TrackEffects,
    weather: WeatherManager,
    arena: SetArena,
    rng: Rng,
    /// The render state's last two snapshots (the records, clocks and query points of the last two updates).
    snapshots: snapshot::Snapshots,
    /// The manager clock (+0x367C, s) and the render object's last time (for Lynx's dt).
    clock: f32,
    last_render_time: f32,
    frame: u32,
    dt_smoothed: f32,
    /// The ride steps already seen (with a ride), the real time not yet simulated (without).
    last_step: u64,
    pending: f32,
    textures: Arc<Vec<ParticleTexture>>,
    /// The shader parameters the render actions pass by name, one registry for every draw (0x829B3D78).
    registry: Registry,
    /// The (shader, technique) pairs of draws without a port, logged once.
    unported: std::collections::HashSet<(String, String)>,
    /// `bUseGlobalLighting`'s light ([`light`]); `None` without the track's lights.
    light: Option<crate::particles::light::NearestLight>,
    /// The level's package decision (its particle textures: `content.md` §15.5).
    level: Option<Arc<ssx_assets::content::level::LevelPackages>>,
    switches: Switches,
}

/// The level's particle effects, built off the app with its data.
pub struct LoadedParticles(ParticleState);

impl LoadedParticles {
    pub fn insert(self, world: &mut World) {
        world.insert_resource(ParticleWorld::new(self.0));
    }

    /// The rider's and the helicopter's own effects and their textures, loaded on the level's loading thread in the
    /// order the first particle update loads them (the rider's, then the helicopter's); that update then finds them
    /// loaded. `rider`: the loaded character's summary, the ride's loadout and the rig's graph, given where that update
    /// would load them (a ride, a character, the drop's lighting); `heli`: the helicopter's particle nodes and rig.
    // `Docs/architecture/performance.md` §42
    // PORT(choice): the rider's and the helicopter's effects (their particle nodes, definitions and textures) load on
    // the level's loading thread, not in the particles' first update of the level's spawn frame on the game thread,
    // where they took 32-51 ms (alps0101, the heli drop, Mount Eddie; development laptop, `trace_chrome`). They read
    // the rig's graph, the character's name, the ride's loadout and the helicopter's nodes alone, which do not change
    // from the load to the spawn, and enter the effects' arena first in the same order; the console's loading is not
    // decoded.
    pub fn load_effects(
        &mut self,
        root: &std::path::Path,
        track: Option<&str>,
        rider: Option<(&str, &ssx_assets::character::Loadout, &ssx_formats::crsf::SceneGraph)>,
        heli: Option<(&[ssx_assets::particles::ParticleNode], &ssx_formats::crsf::SceneGraph)>,
    ) {
        let w = &mut self.0;
        if let Some((summary, loadout, graph)) = rider.filter(|_| !w.rider_tried) {
            load::load_rider_effects_of(w, root, track, summary, loadout, graph);
        }
        if let Some((nodes, rig)) = heli.filter(|_| !w.heli_tried) {
            load::load_heli_effects_of(w, root, nodes, rig);
        }
    }
}

/// The effects a level's particle world has: the player's Particles setting (`settings.json`'s `particles`, the
/// launcher's `SSX_PARTICLES=off`).
// PORT(choice): the Particles switch is the port's, for slower machines; off, it keeps every effect that shows the
// player something, drawn as the game draws it — a survive event's tombstones (`tomb_stone_gameobject` has no mesh: its
// `fx_tombstone_light` is the tombstone, a rival's run end), the geotags' pickup bursts, the avalanche's trails, and the
// track's course markers and death-pit clouds ([`track::GAMEPLAY_EFFECTS`]) — and drops the look alone: the snow
// sprays (the rider's, the bots', the live racers'), the rider's and the helicopter's other effects, the sun's glare
// and the track's ambience (mist, wispy and blowing snow, steam, god rays, the falling snow, …). The console has no
// such switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Every effect (the default).
    All,
    /// The effects that show the player something (Particles off).
    Gameplay,
}

impl Scope {
    /// The player's setting, as the launcher passes it.
    pub fn of_settings() -> Scope {
        if ssx_bevy_render::post::env_is("SSX_PARTICLES", "off") { Scope::Gameplay } else { Scope::All }
    }
}

/// Builds the level's particle world (any thread) with the player's [`Scope`].
pub fn load_level(
    root: &std::path::Path,
    ride: Option<&Ride>,
    lighting: Option<&ssx_bevy_render::lighting::GameLighting>,
    avalanche: Option<&crate::avalanche::AvalancheScene>,
) -> LoadedParticles {
    LoadedParticles(build(root, ride, lighting, avalanche, Scope::of_settings()))
}

/// The level's particle world built again (`--mod-dev`: a changed particle system, spray table or texture) with the
/// level's ride, lighting and avalanche as they are.
pub fn reload_world(world: &mut World) {
    if !world.contains_resource::<ParticleWorld>() {
        return;
    }
    let Some(root) = world.get_resource::<ssx_bevy_render::lighting::BigRoot>().map(|r| r.0.clone()) else { return };
    let built = build(
        &root,
        world.get_resource::<Ride>(),
        world.get_resource::<ssx_bevy_render::lighting::GameLighting>(),
        world.get_resource::<crate::avalanche::AvalancheScene>(),
        Scope::of_settings(),
    );
    world.insert_resource(ParticleWorld::new(built));
    info!("mod-dev: the particle world built again");
}

/// The particle shaders sample the scene depth: the game camera's depth texture needs `TEXTURE_BINDING`.
fn sample_depth(mut cameras: Query<&mut Camera3d, With<GamePostCamera>>) {
    for mut cam in &mut cameras {
        let usage = bevy::render::render_resource::TextureUsages::from(cam.depth_texture_usages);
        if !usage.contains(bevy::render::render_resource::TextureUsages::TEXTURE_BINDING) {
            cam.depth_texture_usages = (usage | bevy::render::render_resource::TextureUsages::TEXTURE_BINDING).into();
        }
    }
}
