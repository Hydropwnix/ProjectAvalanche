use std::path::PathBuf;
use std::time::Duration;

use bevy::input::ButtonInput;
use bevy::prelude::*;

pub const CAMERA_TYPE_NORMAL: i32 = 0;
pub const CAMERA_TYPE_REVERSE: i32 = 2;
pub const CAMERA_TYPE_15P: i32 = 4;
pub const CAMERA_TYPE_FAR: i32 = 5;
pub const CAMERA_TYPE_TUTORIAL: i32 = 6;

#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct CameraTypeLink {
    pub restore: Option<i32>,
    pub current: Option<i32>,
    pub picked: Option<i32>,
}

#[derive(Resource)]
pub struct SessionRoot(pub PathBuf);

#[derive(Component)]
pub struct HudText;

#[derive(Component)]
pub struct ScriptPad;

#[derive(Component)]
pub struct LevelEntity;

#[derive(Resource)]
pub struct ShellLevelActive;

pub const FIXED_FRAME: Duration = Duration::from_nanos(1_000_000_000 / 30);

#[derive(Resource, Default)]
pub struct FixedShotClock {
    pub ride: bool,
    pub ride_done: bool,
}

#[derive(Resource, Default)]
pub struct PipelinesReady(pub bool);

pub fn alt_held(keys: &ButtonInput<KeyCode>) -> bool {
    keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight])
}

#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct ViewerControls;

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewerCamera {
    pub chase_view: Option<(ChaseView, f32)>,
    pub camera_type: Option<i32>,
    pub noise_off: bool,
    pub heli: Option<Vec3>,
    pub bot: Option<(usize, Vec3)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChaseView {
    Side,
    Front,
    Top,
}

impl ViewerCamera {
    pub fn from_env() -> Self {
        Self::parse(
            ["SSX_CHASE_VIEW", "SSX_CAMERA_TYPE", "SSX_CAMERA_NOISE", "SSX_HELI_CAM", "SSX_BOT_CAM"]
                .map(|k| std::env::var(k).ok()),
        )
    }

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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewerRide {
    pub gear: TestGear,
    pub rail_debug: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TestGear {
    #[default]
    Off,
    DefaultOnly,
    Items(Vec<String>),
}

impl ViewerRide {
    pub fn from_env() -> Self {
        let [loadout, gear, rail] =
            ["SSX_RIDE_LOADOUT", "SSX_RIDE_GEAR", "SSX_RIDE_RAIL_DEBUG"].map(|k| std::env::var(k).ok());
        Self::parse(loadout, gear, rail)
    }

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
