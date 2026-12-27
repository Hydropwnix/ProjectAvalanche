use std::collections::BTreeMap;

use bevy::prelude::*;
use ssx_ui::game::fe::globe_look::LightState;

use super::GameLighting;

#[derive(Clone, Debug, Default)]
pub struct Driver {
    pub read_step: Option<u64>,
    pub read_time: f64,
    pub read_effects: usize,
    pub tracks: BTreeMap<(u32, usize), (u32, u32, bool)>,
    pub fog: (u32, u32),
    pub serial: u64,
    pub fade_step: u64,
    pub fading: bool,
    pub textures_noted: bool,
    pub off: bool,
}

impl Driver {
    pub fn new() -> Self {
        Driver { off: crate::post::env_is("SSX_LIGHTING_FADE", "off"), ..Default::default() }
    }
}

#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LightingFadeSet;

pub fn faded(lighting: Option<Res<GameLighting>>) -> bool {
    lighting.is_some_and(|l| l.is_changed() && !l.is_added())
}

impl GameLighting {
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
