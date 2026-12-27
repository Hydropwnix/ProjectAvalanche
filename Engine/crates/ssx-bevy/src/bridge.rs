use bevy::asset::AssetEventSystems;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use bevy::transform::TransformSystems;
use ssx_bevy_core::GameCamera3d;

use crate::render::geotags::{GeotagBursts, Geotags};
use crate::render::lighting::local::{DynamicLightsUpload, LiveLights, LocalLightBytes, LocalLightPatches};
use crate::render::objects::{ObjectBodiesSet, ObjectLods};
use crate::ride::Ride;

fn follow_bodies(ride: Option<Res<Ride>>, lods: Option<ResMut<ObjectLods>>, mut transforms: Query<&mut Transform>) {
    let (Some(ride), Some(mut lods)) = (ride, lods) else { return };
    let Some(controllers) = ride.session.controllers.as_ref() else { return };
    crate::render::objects::follow_bodies(&mut lods, controllers, |entity, transform| {
        if let Ok(mut current) = transforms.get_mut(entity) {
            *current = transform;
        }
    });
}

fn follow_local_light_controllers(
    ride: Option<Res<Ride>>,
    time: Res<Time>,
    mut live: ResMut<LiveLights>,
    bytes: Option<ResMut<LocalLightBytes>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut patches: ResMut<LocalLightPatches>,
) {
    let Some(mut bytes) = bytes else { return };
    let controllers = ride.as_deref().and_then(|r| r.session.controllers.as_ref());
    crate::render::lighting::local::follow_controllers(
        controllers,
        &time,
        &mut live,
        &mut bytes,
        &mut buffers,
        &mut patches,
    );
}

#[allow(clippy::too_many_arguments)]
fn update_geotags(
    mut commands: Commands,
    geotags: Option<ResMut<Geotags>>,
    ride: Option<Res<Ride>>,
    cameras: Query<(&Camera, &GlobalTransform), GameCamera3d>,
    mut placed: Query<(&mut Transform, &mut Visibility)>,
    mut bursts: ResMut<GeotagBursts>,
    time: Res<Time>,
) {
    let Some(mut geotags) = geotags else { return };
    let eye = cameras.iter().find(|(c, _)| c.is_active).map(|(_, t)| t.translation());
    let ride_run = ride.as_ref().and_then(|r| r.session.geotags.as_ref());
    let ride_steps = ride.as_ref().map(|r| r.steps);
    geotags.update_ride(
        ride_run,
        ride_steps,
        eye,
        time.elapsed_secs(),
        time.delta_secs(),
        &mut commands,
        &mut placed,
        &mut bursts,
    );
}

fn sync_ui_editor_draws(
    ui: Option<Res<crate::shell::game_mode::GameUiRes>>,
    mut editor: ResMut<ssx_bevy_ui::UiEditorDraws>,
) {
    let draws = ui.as_deref().map(|g| g.hud_editor_draws()).unwrap_or_default();
    if editor.0 != draws {
        editor.0 = draws;
    }
}

pub fn register(app: &mut App) {
    app.add_systems(PostUpdate, follow_bodies.in_set(ObjectBodiesSet).before(TransformSystems::Propagate))
        .add_systems(PostUpdate, follow_local_light_controllers.before(DynamicLightsUpload).before(AssetEventSystems))
        .add_systems(PostUpdate, update_geotags.before(TransformSystems::Propagate))
        .add_systems(PostUpdate, sync_ui_editor_draws.before(ssx_bevy_ui::build_frame));
}
