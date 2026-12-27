//! The asset viewer's own controls in a level and its test ride (`--ride`): the fly camera (W / A / S / D, Q / E,
//! Shift, the right mouse button's look, the wheel's speed), Tab (the ride's chase camera ↔ the fly camera), G (the
//! terrain's distance fades), R (a restart) and N (the grind solver's debug lines). Only the viewer adds
//! [`ViewerControlsPlugin`]; the game (`avalanche-game`) registers none of these systems, so it reads none of these keys.
//! Its camera switches ([`ViewerCamera`]: `SSX_CHASE_VIEW`, `SSX_CAMERA_TYPE`, `SSX_CAMERA_NOISE`, `SSX_HELI_CAM`,
//! `SSX_BOT_CAM`) are read only when the plugin is added, and its test ride's gear and rail debug (`ViewerRide`:
//! `SSX_RIDE_LOADOUT`, `SSX_RIDE_GEAR`, `SSX_RIDE_RAIL_DEBUG`) only by its command line, so the game reads none of
//! them either.

use bevy::prelude::*;

use ssx_bevy_core::world_bridge::{ViewerCamera, ViewerControls};
use ssx_bevy_world::ride::Ride;

/// The fly camera, Tab, G, R and N.
// Docs/architecture/game-shell.md §11.3 "The viewer's ride: port choices"
// PORT(choice): the fly camera (W / A / S / D, Q / E, Shift, the right mouse button, the wheel), Tab (the ride's
// chase camera ↔ the fly camera), G (the terrain's distance fades off: the snow detail past 75 → 125 m and the base
// surfaces past 440 → 480 m drawn where the game fades them out), R (a restart without the pause menu) and N (the
// grind solver's debug lines) belong to the asset viewer and its test ride, as its debug views do
// (`render::debug_views`); the game registers none of them. A free camera scouts a dark or whiteout slope ahead of the
// rider and the fades off draw terrain the game hides, offline and online (round darkloop1). Until then the game held R
// and N off by a flag of the ride but read Tab, G and, after Tab, the fly camera's keys. The console's ride had the
// chase camera alone, its types cycled by Back (normal, 1.5P, far: `CameraGetDebugCameraTypeMappingBehavior`'s list
// read by `IterateIntegerList` 0x8349F2A8), the keyboard's C here.
pub struct ViewerControlsPlugin;

impl Plugin for ViewerControlsPlugin {
    fn build(&self, app: &mut App) {
        let riding = resource_exists::<Ride>;
        app.insert_resource(ViewerControls)
            .insert_resource(ViewerCamera::from_env())
            .add_systems(
                Update,
                (ssx_bevy_world::camera::look, ssx_bevy_world::camera::fly, ssx_bevy_world::camera::adjust_speed)
                    .run_if(ssx_bevy_world::camera::fly_active)
                    .run_if(resource_exists::<ssx_bevy_world::camera::CameraStart>),
            )
            // the mode `follow` reads in the same frame
            .add_systems(
                Update,
                ssx_bevy_world::camera::chase::toggle.before(ssx_bevy_world::camera::chase::follow).run_if(riding),
            )
            // a restart before the frame's steps
            .add_systems(
                Update,
                ssx_bevy_world::ride::viewer_key_presses.before(ssx_bevy_core::ride_shared::RideStepSet).run_if(riding),
            )
            .add_systems(Update, ssx_bevy_render::terrain::material::toggle_fades);
        ssx_bevy_world::ride::sim_clock::register_viewer(app);
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::{App, Update};

    use crate::shell::level::{Registration, headless_level_app, schedule_holds};

    /// Whether the app holds the fly camera's systems, Tab's, G's, and R's and N's.
    fn viewer_systems(app: &App) -> [bool; 6] {
        [
            schedule_holds(app, Update, ssx_bevy_world::camera::look),
            schedule_holds(app, Update, ssx_bevy_world::camera::fly),
            schedule_holds(app, Update, ssx_bevy_world::camera::adjust_speed),
            schedule_holds(app, Update, ssx_bevy_world::camera::chase::toggle),
            schedule_holds(app, Update, ssx_bevy_render::terrain::material::toggle_fades),
            schedule_holds(app, Update, ssx_bevy_world::ride::viewer_key_presses),
        ]
    }

    /// The game's level registration (`shell::level::register`, what `avalanche-game` builds its app with; with and
    /// without `--debug-hud`'s text) holds none of the viewer's controls, and the chase camera it rides with; the
    /// viewer's plugin adds them.
    #[test]
    fn the_games_levels_have_none_of_the_viewers_controls() {
        for debug_text in [false, true] {
            let r = Registration { viewer_hud: debug_text, ..Default::default() };
            let game = headless_level_app(r);
            assert_eq!(viewer_systems(&game), [false; 6], "the game's (debug text {debug_text})");
            assert!(!game.world().contains_resource::<super::ViewerControls>());
            assert!(!game.world().contains_resource::<super::ViewerCamera>(), "the game reads no camera switch");
            assert!(
                schedule_holds(&game, Update, ssx_bevy_world::camera::chase::follow),
                "the chase camera is the game's"
            );
            let mut viewer = headless_level_app(r);
            viewer.add_plugins(super::ViewerControlsPlugin);
            assert_eq!(viewer_systems(&viewer), [true; 6], "the viewer's (debug text {debug_text})");
            assert!(viewer.world().contains_resource::<super::ViewerControls>());
            assert!(viewer.world().contains_resource::<super::ViewerCamera>());
        }
    }
}
