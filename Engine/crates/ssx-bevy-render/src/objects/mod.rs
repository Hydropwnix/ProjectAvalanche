//! Track objects (trees, buildings, bridges, rails, markers…): the vault's instances drawn with their `.geom` meshes
//! and [`ObjectMaterial`]s built from the vault materials, every
//! LOD loaded and each frame's LOD and low-LOD fade chosen
//! as the game does ([`ObjectLods`]; `Docs/research/object-shaders.md`, `file-formats/geom.md`, `attribsys-vault.md`).

mod cascades;
pub mod foreground;
mod gather;
// round pipe2
pub mod keys;
mod load;
mod lods;
// maps (M8b)
mod map;
pub mod material;
mod part;
// API level 2 (modorders1)
mod placed;
mod specs;
mod warm_up;

use std::collections::BTreeMap;

use bevy::camera::CameraUpdateSystems;
use bevy::camera::visibility::VisibilitySystems;
use bevy::light::SimulationLightSystems;
use bevy::prelude::*;
use bevy::transform::TransformSystems;
use ssx_assets::track_objects::Placement;

pub use gather::gltf_default;
use load::ObjectLod;
pub use load::{ObjectsSource, load, load_from};
pub use lods::follow_bodies;
pub use lods::{ObjectLods, placement_transform};
pub use lods::{game_object_bounds, metric_view, model_box, select_lod, size_metric};
use lods::{respawn_objects, spawn_objects, update_object_lods};
pub use part::{BOARD_UVS, LoadedPart, load_part, part_from_mesh};
pub use placed::{PropModelReserve, ScriptModelReserve, ScriptObjects};
// the props' models (the shell's `world_props`) come with a network session as with the scripts (pull request #185:
// `ssx-bevy-net` builds the shell without the scripts)
#[cfg(any(feature = "net", feature = "scripts"))]
pub use placed::ScriptModel;
#[cfg(feature = "scripts")]
pub use placed::{ScriptLook, ScriptObjectState};
pub use specs::MaterialHandle;
use specs::MaterialSpec;

// Invisible shadow casters (`keylight.md` §3: africa0301's `shadow_caster_tube*`), drawn into the cascades only.
use ssx_assets::texture_slots::SHADOW_EFFECT;
// Background mountains: a mask-splat shader ([`crate::objects::foreground`]).
use ssx_assets::texture_slots;
use ssx_assets::texture_slots::FOREGROUND_EFFECT;

/// Alpha-test threshold of `object_alpha*` / `object_foliage*` (`kill_gt 0, a − 0.25`).
const ALPHA_CUTOFF: f32 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EffectKind {
    /// Opaque; the diffuse alpha is ignored (on `*_diff_spec` textures it is a specular mask).
    Opaque,
    /// Alpha-tested at 0.25 (`object_foliage*`, `object_alpha*`).
    Cutout,
    Foreground,
}

impl EffectKind {
    fn of(effect: &str) -> EffectKind {
        // the rider's player_hair / _apparel / _board and the bots' player_secondary kill the same way (PS5)
        if effect.starts_with("object_foliage")
            || effect.starts_with("object_alpha")
            || effect == texture_slots::PLAYER_HAIR_EFFECT
            || effect == texture_slots::PLAYER_APPAREL_EFFECT
            || effect == texture_slots::PLAYER_BOARD_EFFECT
            || effect == texture_slots::PLAYER_SECONDARY_EFFECT
        {
            EffectKind::Cutout
        } else if effect == FOREGROUND_EFFECT {
            EffectKind::Foreground
        } else {
            EffectKind::Opaque
        }
    }
}

#[derive(Resource, Clone, Debug, Default)]
pub struct ObjectStats {
    /// Game objects with at least one drawable mesh (any LOD), of all referenced.
    pub objects_drawn: usize,
    pub objects: usize,
    pub placements: usize,
    /// One entity per (placement, mesh of any LOD); one LOD of a placement is shown at a time.
    pub entities: usize,
    pub meshes: usize,
    pub materials: usize,
    pub textures: usize,
    pub load_secs: f32,
    pub effects: BTreeMap<String, usize>,
    /// Meshes (any LOD) with [`SHADOW_EFFECT`] (drawn into the shadow map only).
    pub shadow_proxies: usize,
    pub problems: Vec<String>,
    /// Game objects a package gives in the disc's place (`id from package`).
    pub package_objects: Vec<String>,
    /// The track's package decision (its summary and digest) when a package object was a candidate.
    pub decision: Option<String>,
    // maps (M8b)
    /// What a map's level draws of its own (its terrain, markers and props).
    pub map_drawn: Option<ssx_assets::content::track_packages::Usage>,
    // API level 2 (modorders1)
    /// What the level's package content draws in all (its drop's package objects, meshes and textures, its map's).
    pub level_drawn: ssx_assets::content::track_packages::Usage,
}

impl ObjectStats {
    /// HUD lines (ASCII only).
    pub fn summary(&self) -> String {
        let effects: Vec<String> = self
            .effects
            .iter()
            .map(|(effect, n)| {
                let short = effect.trim_end_matches(".fx");
                match effect_note(effect) {
                    Some(note) => format!("{short} x{n} ({note})"),
                    None => format!("{short} x{n}"),
                }
            })
            .collect();
        let mut out = format!(
            "objects: {}/{} drawn | {} placements | {} entities | {} meshes | {} materials | {} textures ({:.2}s)\n\
             effects: {}",
            self.objects_drawn,
            self.objects,
            self.placements,
            self.entities,
            self.meshes,
            self.materials,
            self.textures,
            self.load_secs,
            effects.join(", "),
        );
        if self.shadow_proxies > 0 {
            out += &format!("\n  {SHADOW_EFFECT}: {} invisible shadow casters", self.shadow_proxies);
        }
        if !self.problems.is_empty() {
            out += &format!("\n  {} problems (missing files / unset parameters, see log)", self.problems.len());
        }
        if !self.package_objects.is_empty() {
            out += &format!("\n  {} objects from packages", self.package_objects.len());
        }
        out + "\n" + crate::objects::material::OBJECT_STATUS
    }
}

/// What the viewer leaves out or approximates for an effect.
fn effect_note(effect: &str) -> Option<&'static str> {
    let anim = effect.contains("_anim");
    match EffectKind::of(effect) {
        EffectKind::Cutout if anim => Some("alpha-tested, no wind"),
        EffectKind::Cutout => Some("alpha-tested"),
        EffectKind::Foreground => Some("forward ramp + fog, listing port"),
        EffectKind::Opaque if effect == "object_texture_anim.fx" => Some("no UV animation"),
        EffectKind::Opaque if anim => Some("no wind"),
        EffectKind::Opaque => None,
    }
}

/// Track objects loaded from disk, not yet handed to the GPU.
pub struct LoadedObjects {
    pub stats: ObjectStats,
    meshes: Vec<(String, Mesh)>,
    images: crate::uploads::PartImages,
    materials: Vec<MaterialSpec>,
    /// Per game object, per LOD: its drawn parts as (mesh, material) indices.
    parts: Vec<Vec<Vec<(usize, usize)>>>,
    /// Per game object: thresholds and model-space bounds for the LOD choice.
    lods: Vec<ObjectLod>,
    placements: Vec<(usize, Placement)>,
    /// Per game object: what names it (a look of a script's finds the level's placements of an object by it).
    names: Vec<load::ObjectName>,
    /// The data folder and what the objects were loaded from.
    source: (std::path::PathBuf, ObjectsSource),
    // round pipe2
    /// A level the scripts may place objects in: every object they may place, by pipeline key ([`keys::placeable`]).
    placeable: Option<std::sync::Arc<Vec<keys::KeyedPart>>>,
}

impl LoadedObjects {
    /// The textures into the level's queue ahead of its spawn (`render::uploads`).
    pub fn queue_textures(&mut self, uploads: &mut crate::uploads::LevelUploads, images: &mut Assets<Image>) {
        self.images.queue(uploads, images);
    }
}

#[derive(Resource)]
pub(super) struct PendingObjects(pub(super) Option<LoadedObjects>);

/// `--mod-dev`: the level's objects loaded again, to replace the spawned ones.
#[derive(Resource)]
pub struct ReloadedObjects(Option<LoadedObjects>);

impl ReloadedObjects {
    pub fn new(objects: LoadedObjects) -> Self {
        ReloadedObjects(Some(objects))
    }
}

/// The placements following their rigid bodies each frame ([`follow_bodies`]: the shell's system, with the ride's
/// controllers), before the scripts' models converge and the transforms propagate.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ObjectBodiesSet;

/// Registers the objects' spawn (at `LevelStartup`) and the LOD choice every frame.
pub fn register(app: &mut App) {
    app.add_systems(ssx_bevy_core::level_scope::LevelStartup, spawn_objects.run_if(resource_exists::<PendingObjects>))
        // round pipe2: the pipelines of what the scripts may place, made with the level
        .add_systems(
            ssx_bevy_core::level_scope::LevelStartup,
            keys::warm_placeable.before(spawn_objects).run_if(resource_exists::<PendingObjects>),
        )
        .add_systems(Update, keys::follow_reserves)
        .add_systems(Update, respawn_objects.run_if(resource_exists::<ReloadedObjects>))
        .add_systems(
            PostUpdate,
            update_object_lods
                .after(TransformSystems::Propagate)
                .after(CameraUpdateSystems)
                .before(VisibilitySystems::VisibilityPropagate),
        )
        .add_systems(
            PostUpdate,
            cascades::cascade_objects
                .after(SimulationLightSystems::CheckLightVisibility)
                .before(VisibilitySystems::MarkNewlyHiddenEntitiesInvisible),
        );
    // API level 2 (modorders1): the scripts' models and looks, before the LOD choice shows them; while a level's
    // objects and its lights' assets are up (both level-scoped: `SpawnAssets` needs the lights')
    app.init_resource::<ScriptObjects>()
        .init_resource::<ScriptModelReserve>()
        .init_resource::<PropModelReserve>()
        .add_systems(
            PostUpdate,
            placed::converge
                .before(update_object_lods)
                .before(TransformSystems::Propagate)
                .after(ObjectBodiesSet)
                .run_if(resource_exists::<ObjectLods>)
                .run_if(resource_exists::<crate::lighting::game::GameLightAssets>),
        );
    app.add_systems(PostUpdate, crate::warm_up::end.before(VisibilitySystems::VisibilityPropagate));
    ssx_bevy_core::level_scope::scoped::<PendingObjects>(app);
    ssx_bevy_core::level_scope::scoped::<ObjectStats>(app);
    ssx_bevy_core::level_scope::scoped::<ObjectLods>(app);
    ssx_bevy_core::level_scope::scoped::<ReloadedObjects>(app);
}

pub fn insert(world: &mut World, objects: LoadedObjects) {
    world.insert_resource(objects.stats.clone());
    world.insert_resource(PendingObjects(Some(objects)));
}
