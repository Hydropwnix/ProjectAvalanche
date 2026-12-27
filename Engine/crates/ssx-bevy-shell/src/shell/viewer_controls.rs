use bevy::prelude::*;

use crate::ride::Ride;

pub use ssx_bevy_core::{ChaseView, TestGear, ViewerCamera, ViewerControls, ViewerRide};

// PORT(choice): the test gear (`SSX_RIDE_LOADOUT=none`: the default gear; `SSX_RIDE_GEAR=item,…`: the event's
// loadout with these items at their templates' stats, in place of the launched setup) and the grind solver's debug
// lines from the start (`SSX_RIDE_RAIL_DEBUG=1`) belong to the asset viewer's test ride: the gear changes what the
// player sees in play (the goggles' grid shows the course through a whiteout, the head lamp lights a night drop the
// profile has no lamp for) and the ride, and the lines draw the rails ahead, so the game, which read all three in every
// ride until round modcam1, reads none of them. The console rode the front end's committed setup
// (`FE_CommitLoadoutToGameSetup` 0x82498BA0) and drew no debug lines.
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
                (crate::camera::look, crate::camera::fly, crate::camera::adjust_speed)
                    .run_if(crate::camera::fly_active)
                    .run_if(resource_exists::<crate::camera::CameraStart>),
            )
            .add_systems(Update, crate::camera::chase::toggle.before(crate::camera::chase::follow).run_if(riding))
            .add_systems(Update, crate::ride::viewer_key_presses.before(crate::ride::RideStepSet).run_if(riding))
            .add_systems(Update, crate::render::terrain::material::toggle_fades);
        crate::ride::sim_clock::register_viewer(app);
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::{App, Update};

    use crate::shell::level::{Registration, headless_level_app, schedule_holds};

    fn viewer_systems(app: &App) -> [bool; 6] {
        [
            schedule_holds(app, Update, crate::camera::look),
            schedule_holds(app, Update, crate::camera::fly),
            schedule_holds(app, Update, crate::camera::adjust_speed),
            schedule_holds(app, Update, crate::camera::chase::toggle),
            schedule_holds(app, Update, crate::render::terrain::material::toggle_fades),
            schedule_holds(app, Update, crate::ride::viewer_key_presses),
        ]
    }

    #[test]
    fn the_games_levels_have_none_of_the_viewers_controls() {
        for debug_text in [false, true] {
            let r = Registration { viewer_hud: debug_text, ..Default::default() };
            let game = headless_level_app(r);
            assert_eq!(viewer_systems(&game), [false; 6], "the game's (debug text {debug_text})");
            assert!(!game.world().contains_resource::<super::ViewerControls>());
            assert!(!game.world().contains_resource::<super::ViewerCamera>(), "the game reads no camera switch");
            assert!(schedule_holds(&game, Update, crate::camera::chase::follow), "the chase camera is the game's");
            let mut viewer = headless_level_app(r);
            viewer.add_plugins(super::ViewerControlsPlugin);
            assert_eq!(viewer_systems(&viewer), [true; 6], "the viewer's (debug text {debug_text})");
            assert!(viewer.world().contains_resource::<super::ViewerControls>());
            assert!(viewer.world().contains_resource::<super::ViewerCamera>());
        }
    }

    #[test]
    fn the_viewers_camera_switches_parse() {
        use super::{ChaseView, ViewerCamera};
        use bevy::math::Vec3;
        let parse = |v: [Option<&str>; 5]| ViewerCamera::parse(v.map(|s| s.map(str::to_owned)));
        assert_eq!(parse([None; 5]), ViewerCamera::default());
        let all = parse([Some("Top,12"), Some("far"), Some("OFF"), Some("0, 4,-6"), Some("2,1,2,3")]);
        assert_eq!(all.chase_view, Some((ChaseView::Top, 12.0)));
        assert_eq!(all.camera_type, Some(crate::camera::chase::CAMERA_TYPE_FAR));
        assert!(all.noise_off);
        assert_eq!(all.heli, Some(Vec3::new(0.0, 4.0, -6.0)));
        assert_eq!(all.bot, Some((2, Vec3::new(1.0, 2.0, 3.0))));
        assert_eq!(parse([Some("side"), Some("15P"), Some("on"), None, None]).chase_view, Some((ChaseView::Side, 3.5)));
        assert_eq!(
            parse([None, Some("15p"), None, None, None]).camera_type,
            Some(crate::camera::chase::CAMERA_TYPE_15P)
        );
        let refused = parse([Some("behind,3"), Some("reverse"), Some("0"), Some("1,NaN,2"), Some("1.5,1,2,3")]);
        assert_eq!(refused, ViewerCamera::default());
        assert_eq!(parse([Some("front,inf"), None, None, Some("1,2"), Some("-1,1,2,3")]), ViewerCamera::default());
    }

    #[test]
    fn the_viewers_ride_switches_parse() {
        use super::{TestGear, ViewerRide};
        let s = |v: &str| Some(v.to_string());
        assert_eq!(ViewerRide::parse(None, None, None), ViewerRide::default());
        assert_eq!(ViewerRide::parse(s("none"), s("goggles"), None).gear, TestGear::DefaultOnly);
        let items = |v: &[&str]| TestGear::Items(v.iter().map(|x| x.to_string()).collect());
        assert_eq!(ViewerRide::parse(None, s("oxygen, headlamp,,"), None).gear, items(&["oxygen", "headlamp"]));
        assert_eq!(ViewerRide::parse(s("drop"), None, None).gear, items(&[]));
        assert!(
            ViewerRide::parse(None, None, s("TRUE")).rail_debug && !ViewerRide::parse(None, None, s("0")).rail_debug
        );
    }
}
