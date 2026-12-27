//! A lighting change over time (`Docs/research/keylight.md` §8.5, `lua.md` §7.3), its values in [`GameLighting`]: the
//! driver's state between frames, the set of the systems that write the frame's lighting and the consumers' condition,
//! and how the lighting manager's values of a frame become the level's. The systems that read the ride's lighting
//! calls and run the fade are the shell's (`lighting_fade`; pull request #185: the ride is the world's).

use std::collections::BTreeMap;

use bevy::prelude::*;
use ssx_ui::game::fe::globe_look::LightState;

use super::GameLighting;

/// What the driver keeps between frames.
#[derive(Clone, Debug, Default)]
pub struct Driver {
    /// The ride step whose effects and tracks were read.
    pub read_step: Option<u64>,
    /// The objectives' clock at that read, and the effects read of a list not cleared since.
    pub read_time: f64,
    pub read_effects: usize,
    /// The running `GlobalLightingTrack`s by entity (instance, placement): the condition, its handle, append mode.
    pub tracks: BTreeMap<(u32, usize), (u32, u32, bool)>,
    /// `DO_SurviveUntilYouDieFog`'s handles (+0x28 the source's, +0x2C the target's).
    pub fog: (u32, u32),
    /// The service's serial the fade stands at, and the ride step its clock stands at.
    pub serial: u64,
    pub fade_step: u64,
    pub fading: bool,
    pub textures_noted: bool,
    /// `SSX_LIGHTING_FADE=off`: the ride's lighting calls are not read (the drop's lighting stays).
    pub off: bool,
}

impl Driver {
    pub fn new() -> Self {
        Driver { off: crate::post::env_is("SSX_LIGHTING_FADE", "off"), ..Default::default() }
    }
}

/// The systems that write the frame's lighting; its consumers run after it, on [`faded`].
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LightingFadeSet;

/// Whether the lighting's values changed this frame: the consumers' run condition.
pub fn faded(lighting: Option<Res<GameLighting>>) -> bool {
    lighting.is_some_and(|l| l.is_changed() && !l.is_added())
}

impl GameLighting {
    /// The manager's values of the frame become the level's: the static
    /// entries and the derived directions (0x82FE60E0–0x82FE6310).
    pub fn take(&mut self, s: &LightState, fading: bool) {
        let unit = |v: [f32; 3]| if fading { Vec3::from(v).normalize_or_zero() } else { Vec3::from(v) };
        self.preset.name.clone_from(&s.name);
        self.preset.floats.clone_from(&s.floats);
        self.preset.vectors.clone_from(&s.vectors);
        self.sun = unit(s.sun);
        self.sun_offset = unit(s.sun_offset);
        self.bounce = Vec3::from(s.bounce);
        self.fill = unit(s.fill);
        self.rim_offset_dir = Vec3::from(s.rim);
    }
}
