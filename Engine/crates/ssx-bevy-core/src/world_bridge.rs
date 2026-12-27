//! The game shell's values the world reads (pull request #185: out of the shell's modules, which the world's crate
//! cannot name): the camera types and the camera type link to the front end, the session's data folder, the viewer's
//! overlay text, the scripts' test pad, the game's level up, the screenshot's fixed clock, the Alt key's state, and the
//! asset viewer's controls and switches.

use std::time::Duration;

use bevy::prelude::*;

/// `INT_CameraType_15P` 4, `INT_CameraType_Reverse` 2, `INT_CameraType_Tutorial_ID` 6.
pub const CAMERA_TYPE_15P: i32 = 4;
pub const CAMERA_TYPE_REVERSE: i32 = 2;
pub const CAMERA_TYPE_TUTORIAL: i32 = 6;

/// `INT_CameraType_Normal` 0, `INT_CameraType_Far` 5.
pub const CAMERA_TYPE_NORMAL: i32 = 0;
pub const CAMERA_TYPE_FAR: i32 = 5;

/// The profile's camera type between the front end and the ride's camera (`Docs/research/camera.md` §5, §8):
/// `restore` the race start's fallback type, `current` the camera's `INT_CameraType` as its last update left it,
/// `picked` the type of the newest Back press not handed to the front end yet.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct CameraTypeLink {
    pub restore: Option<i32>,
    pub current: Option<i32>,
    pub picked: Option<i32>,
}

/// The game's data folder the session's content is mounted over (the shell's `--big-root`), kept for the game's whole
/// life: a session begins and ends at the menus, where no level holds `render::lighting::BigRoot`.
#[derive(Resource, Clone, Debug)]
pub struct SessionRoot(pub std::path::PathBuf);

/// The overlay's text node (hidden at a ride's start, H toggles it).
#[derive(Component)]
pub struct HudText;

/// A test run's scripted gamepad (`SSX_AUTOPLAY_PAD_L2`, `ride/key_player.rs`): it is the scripts' pad, device 0, so a
/// sign-in by the scripts reads it as the player's pad.
#[derive(Component)]
pub struct ScriptPad;

/// A level of the game shell is up (`shell::game_level::start` inserts it beside the level's game, scoped to the
/// level): the world's systems that the shell's level replaces (the viewer's outro fade) stand aside while it is.
#[derive(Resource)]
pub struct ShellLevelActive;

/// A frame of `SSX_SHOT_CLOCK=fixed`: the ride's step.
pub const FIXED_FRAME: Duration = Duration::from_nanos(1_000_000_000 / 30);

/// `SSX_SHOT_CLOCK=fixed`: the virtual clock runs on the fully drawn frames after the scene came up, or with the ride.
#[derive(Resource, Default)]
pub struct FixedShotClock {
    /// A screenshot ride steps: it drives the clock.
    pub ride: bool,
    /// The screenshot ride has taken its last step: its frames are the ones asked for.
    pub ride_done: bool,
}

/// The render world had no pipelines left to compile (also starts the screenshot ride).
#[derive(Resource, Default)]
pub struct PipelinesReady(pub bool);

/// Alt held: Enter held is not the NIS's A (the toggle's Enter press is taken out of the keys: the shell's
/// `game_mode::display::AltEnter`).
pub fn alt_held(keys: &ButtonInput<KeyCode>) -> bool {
    keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight])
}

/// The viewer's controls are registered: the debug texts name their keys only then.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct ViewerControls;

/// The viewer's camera switches, read from the environment when the shell's `viewer_controls::ViewerControlsPlugin`
/// is added.
// Docs/architecture/game-shell.md §12 "The viewer's camera and ride switches left the game"
// PORT(choice): five test switches of the port (`SSX_CHASE_VIEW`, `SSX_CAMERA_TYPE`, `SSX_CAMERA_NOISE`,
// `SSX_HELI_CAM`, `SSX_BOT_CAM`) belong to the asset viewer and its test ride, as its keys do: each changes where the
// camera looks in play (a view beside, ahead of or above the rider; the far type forced past the drop's own; the
// carving and wipeout sways off; the fly camera on the helicopter or a bot), so the game, which until round modcam1
// read the first three in every ride, reads none of them. The console had none.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewerCamera {
    /// `SSX_CHASE_VIEW=side|front|top[,DISTANCE]`: the drawn view beside, ahead of or above the drawn rider, DISTANCE
    /// metres away (3.5 without one).
    pub chase_view: Option<(ChaseView, f32)>,
    /// `SSX_CAMERA_TYPE=15p|far`: the drop's `INT_CameraType` at the start (4, 5) where no objective wrote one and the
    /// drop has no reverse camera.
    pub camera_type: Option<i32>,
    /// `SSX_CAMERA_NOISE=off`: the normal camera's noise layers (the carving array, the wipeout layer) off.
    pub noise_off: bool,
    /// `SSX_HELI_CAM=DX,DY,DZ`: the fly camera at the helicopter's drawn trajectory plus this offset.
    pub heli: Option<Vec3>,
    /// `SSX_BOT_CAM=K,DX,DY,DZ`: the fly camera at bot K's drawn trajectory point plus this offset.
    pub bot: Option<(usize, Vec3)>,
}

/// Where `SSX_CHASE_VIEW` puts the drawn view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChaseView {
    Side,
    Front,
    Top,
}

impl ViewerCamera {
    /// The switches as the environment sets them.
    pub fn from_env() -> Self {
        Self::parse(
            ["SSX_CHASE_VIEW", "SSX_CAMERA_TYPE", "SSX_CAMERA_NOISE", "SSX_HELI_CAM", "SSX_BOT_CAM"]
                .map(|k| std::env::var(k).ok()),
        )
    }

    /// The switches from the values of `SSX_CHASE_VIEW`, `SSX_CAMERA_TYPE`, `SSX_CAMERA_NOISE`, `SSX_HELI_CAM` and
    /// `SSX_BOT_CAM`; a value that does not parse (or a number that is not finite) leaves its switch off.
    pub fn parse([view, ty, noise, heli, bot]: [Option<String>; 5]) -> Self {
        let numbers = |v: &str| -> Option<Vec<f32>> {
            v.split(',').map(|x| x.trim().parse::<f32>().ok().filter(|f| f.is_finite())).collect()
        };
        let chase_view = view.as_deref().and_then(|v| {
            let (kind, d) = v.split_once(',').unwrap_or((v, "3.5"));
            let kind = match kind.trim().to_ascii_lowercase().as_str() {
                "side" => ChaseView::Side,
                "front" => ChaseView::Front,
                "top" => ChaseView::Top,
                _ => return None,
            };
            Some((kind, d.trim().parse::<f32>().ok().filter(|d| d.is_finite())?))
        });
        let camera_type = ty.as_deref().and_then(|t| match t.to_ascii_lowercase().as_str() {
            "15p" => Some(CAMERA_TYPE_15P),
            "far" => Some(CAMERA_TYPE_FAR),
            _ => None,
        });
        let heli = heli.as_deref().and_then(numbers).and_then(|p| <[f32; 3]>::try_from(p).ok()).map(Vec3::from_array);
        let bot = bot.as_deref().and_then(numbers).and_then(|p| match p[..] {
            [k, x, y, z] if k >= 0.0 && k.fract() == 0.0 => Some((k as usize, Vec3::new(x, y, z))),
            _ => None,
        });
        let noise_off = noise.is_some_and(|v| v.eq_ignore_ascii_case("off"));
        Self { chase_view, camera_type, noise_off, heli, bot }
    }
}

/// The viewer's test ride switches, read by its command line into `shell::level::RideOptions::viewer` (the game's are
/// the default: none).
// Docs/architecture/game-shell.md §12 "The viewer's camera and ride switches left the game"
// PORT(choice): the test gear (`SSX_RIDE_LOADOUT=none`: the default gear; `SSX_RIDE_GEAR=item,…`: the event's
// loadout with these items at their templates' stats, in place of the launched setup) and the grind solver's debug
// lines from the start (`SSX_RIDE_RAIL_DEBUG=1`) belong to the asset viewer's test ride: the gear changes what the
// player sees in play (the goggles' grid shows the course through a whiteout, the head lamp lights a night drop the
// profile has no lamp for) and the ride, and the lines draw the rails ahead, so the game, which read all three in every
// ride until round modcam1, reads none of them. The console rode the front end's committed setup
// (`FE_CommitLoadoutToGameSetup` 0x82498BA0) and drew no debug lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewerRide {
    pub gear: TestGear,
    pub rail_debug: bool,
}

/// What the viewer's test ride wears.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TestGear {
    /// The launched setup's gear, else the event's loadout.
    #[default]
    Off,
    /// `SSX_RIDE_LOADOUT=none`: the default gear only.
    DefaultOnly,
    /// `SSX_RIDE_LOADOUT=<other>` or `SSX_RIDE_GEAR=item,…`: the event's loadout with these items (`wingsuit`,
    /// `iceaxe`, `oxygen`, `thermal`, `armour`, `headlamp`, `goggles`) at their templates' stats.
    Items(Vec<String>),
}

impl ViewerRide {
    /// The switches as the environment sets them.
    pub fn from_env() -> Self {
        let [loadout, gear, rail] =
            ["SSX_RIDE_LOADOUT", "SSX_RIDE_GEAR", "SSX_RIDE_RAIL_DEBUG"].map(|k| std::env::var(k).ok());
        Self::parse(loadout, gear, rail)
    }

    /// The switches from the values of `SSX_RIDE_LOADOUT`, `SSX_RIDE_GEAR` and `SSX_RIDE_RAIL_DEBUG` (`1` or `true`).
    pub fn parse(loadout: Option<String>, gear: Option<String>, rail: Option<String>) -> Self {
        let gear = match (loadout.as_deref(), gear) {
            (None, None) => TestGear::Off,
            (Some("none"), _) => TestGear::DefaultOnly,
            (_, list) => TestGear::Items(
                list.iter()
                    .flat_map(|l| l.split(','))
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .map(String::from)
                    .collect(),
            ),
        };
        let rail_debug = rail.is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        Self { gear, rail_debug }
    }
}

// out of the shell's `viewer_controls` tests with pull request #185: the switches are parsed here
#[cfg(test)]
mod tests {
    /// The camera switches parse as the viewer's documentation names them; a value that does not parse (or a number
    /// that is not finite) leaves its switch off.
    #[test]
    fn the_viewers_camera_switches_parse() {
        use super::{CAMERA_TYPE_15P, CAMERA_TYPE_FAR, ChaseView, ViewerCamera};
        use bevy::math::Vec3;
        let parse = |v: [Option<&str>; 5]| ViewerCamera::parse(v.map(|s| s.map(str::to_owned)));
        assert_eq!(parse([None; 5]), ViewerCamera::default());
        let all = parse([Some("Top,12"), Some("far"), Some("OFF"), Some("0, 4,-6"), Some("2,1,2,3")]);
        assert_eq!(all.chase_view, Some((ChaseView::Top, 12.0)));
        assert_eq!(all.camera_type, Some(CAMERA_TYPE_FAR));
        assert!(all.noise_off);
        assert_eq!(all.heli, Some(Vec3::new(0.0, 4.0, -6.0)));
        assert_eq!(all.bot, Some((2, Vec3::new(1.0, 2.0, 3.0))));
        assert_eq!(parse([Some("side"), Some("15P"), Some("on"), None, None]).chase_view, Some((ChaseView::Side, 3.5)));
        assert_eq!(parse([None, Some("15p"), None, None, None]).camera_type, Some(CAMERA_TYPE_15P));
        let refused = parse([Some("behind,3"), Some("reverse"), Some("0"), Some("1,NaN,2"), Some("1.5,1,2,3")]);
        assert_eq!(refused, ViewerCamera::default());
        assert_eq!(parse([Some("front,inf"), None, None, Some("1,2"), Some("-1,1,2,3")]), ViewerCamera::default());
    }

    /// The test ride's switches parse as before they left the game: `SSX_RIDE_LOADOUT=none` wins, any other value or
    /// `SSX_RIDE_GEAR` alone takes the event's loadout with the named items.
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
