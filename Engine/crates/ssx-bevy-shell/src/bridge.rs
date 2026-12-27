//! The renderer's frame systems that read the ride (pull request #185): the renderer's crate is below the world's,
//! which owns the ride, so these systems hand the renderer the ride's parts each frame — the placed objects' rigid
//! bodies, the local lights' controllers, the geotags' run — in the schedule and the order the renderer registered
//! them in before.

use bevy::asset::AssetEventSystems;
use bevy::prelude::*;
use bevy::transform::TransformSystems;
use ssx_bevy_render::geotags::GeotagUpdate;
use ssx_bevy_render::lighting::local::{ControllerLights, DynamicLightsUpload};
use ssx_bevy_render::objects::{ObjectBodiesSet, ObjectLods};
use ssx_bevy_world::ride::Ride;

/// Each frame: placements whose rigid body moved take its position and orientation (`collision.md` §7.6).
fn follow_bodies(ride: Option<Res<Ride>>, lods: Option<ResMut<ObjectLods>>, mut transforms: Query<&mut Transform>) {
    let (Some(ride), Some(mut lods)) = (ride, lods) else { return };
    let Some(c) = ride.session.controllers.as_ref() else { return };
    ssx_bevy_render::objects::follow_bodies(c, &mut lods, &mut transforms);
}

/// Each frame before the upload: the entities' light switches into the controlled records and the light-track clock
/// (the ride's controllers while it runs, else the level's offline ones).
fn follow_light_controllers(ride: Option<Res<Ride>>, lights: ControllerLights) {
    let controllers = ride.as_deref().map(|r| r.session.controllers.as_ref());
    ssx_bevy_render::lighting::local::follow_controllers(controllers, lights);
}

/// Places the geotags from the ride's run (else the fly run's), scales them, handles each pickup once.
fn update_geotags(ride: Option<Res<Ride>>, update: GeotagUpdate) {
    let run = ride.as_ref().and_then(|r| r.session.geotags.as_ref());
    ssx_bevy_render::geotags::update(run, ride.as_ref().map(|r| r.steps), update);
}

/// Registers the systems (once, with the level's plugins).
pub fn register(app: &mut App) {
    app.add_systems(PostUpdate, follow_bodies.in_set(ObjectBodiesSet).before(TransformSystems::Propagate))
        .add_systems(PostUpdate, follow_light_controllers.before(DynamicLightsUpload).before(AssetEventSystems))
        .add_systems(PostUpdate, update_geotags.before(TransformSystems::Propagate));
}
