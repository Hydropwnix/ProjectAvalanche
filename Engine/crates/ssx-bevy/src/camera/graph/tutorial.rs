use bevy::math::{Quat, Vec3};
use ssx_physics::session::camera::TutorialValues;

use super::{Channels, Inputs, Lowpass, OrientLowpass, Shared, decompose, look_at};

pub const TUTORIAL_FOV: f32 = 105.0;

const LOCAL_ROTATIONS: Vec3 = Vec3::new(0.0, ASSET_MINUS_1_5708, ASSET_MINUS_1_5708);
const ASSET_MINUS_1_5708: f32 = f32::from_bits(0xBFC9_0FF9);

#[derive(Clone, Copy, Debug)]
pub struct TutorialInputs {
    pub values: TutorialValues,
    pub random_offset: Vec3,
    pub jump_launch_velocity: Vec3,
    pub auto_upright: bool,
    pub goofy: bool,
    pub target_rotation: Quat,
}

impl TutorialInputs {
    pub fn defaults(target_rotation: Quat) -> Self {
        Self {
            values: TutorialValues::default(),
            random_offset: Vec3::new(0.0, 0.0, 99_999.0),
            jump_launch_velocity: Vec3::ZERO,
            auto_upright: false,
            goofy: false,
            target_rotation,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TutorialShared {
    pub world_pan: f32,
    pub sway_delay_remaining: f32,
    pub jitter_delay_remaining: f32,
    pub sway_offset: Vec3,
    pub jitter_offset: Vec3,
    pub jump_launch_velocity: Vec3,
}

impl Default for TutorialShared {
    fn default() -> Self {
        Self {
            world_pan: 0.0,
            sway_delay_remaining: 1.0,
            jitter_delay_remaining: 1.0,
            sway_offset: Vec3::NEG_X,
            jitter_offset: Vec3::NEG_X,
            jump_launch_velocity: Vec3::new(0.0, 0.0, 99_999.0),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TutorialFilters {
    distance: Lowpass<f32>,
    pitch: Lowpass<f32>,
    sway: Lowpass<Vec3>,
    jitter: Lowpass<Vec3>,
    orientation: OrientLowpass,
    sway_out: Lowpass<Vec3>,
    jitter_out: Lowpass<Vec3>,
    local_pan: Lowpass<f32>,
}

fn compose(pan: f32, tilt: f32, roll: f32) -> Quat {
    Quat::from_rotation_y(pan) * Quat::from_rotation_z(tilt) * Quat::from_rotation_x(roll)
}

fn in_air(i: &Inputs) -> bool {
    i.airborne && !i.wipeout
}

fn target_up(s: &mut Shared, i: &Inputs) {
    s.up = (s.up + (i.ground_normal - s.up) * 0.05).try_normalize().unwrap_or(Vec3::Y);
}

pub fn step_world(f: &mut TutorialFilters, s: &mut Shared, i: &Inputs, rig: &Channels, dt: f32) -> Channels {
    let (v, x) = (&i.tutorial.values, &i.tutorial);
    let occurred = s.transition_occurred;
    target_up(s, i);
    let (pan0, tilt0, roll0) = decompose(rig.rotation);
    (s.carving_trigger, s.carving_weight) = (1.0, v.shake_intensity);
    let pan_step = dt * v.world_pan_rate;
    let take_pan = v.fixed_pan || occurred;
    let t = &mut s.tutorial;
    if !x.auto_upright {
        t.jump_launch_velocity = x.jump_launch_velocity;
    }
    let distance = f.distance.step(v.distance, 0.04, 0.04, false, dt);
    let pitch = f.pitch.step(v.world_pitch, 0.04, 0.04, false, dt);
    let sway_left = t.sway_delay_remaining - dt;
    let sway_new = x.random_offset * v.sway_offset_scale;
    let jitter_left = t.jitter_delay_remaining - dt;
    let jitter_new = x.random_offset * v.jitter_offset_scale;
    let back = Vec3::NEG_X * distance;
    let drifted = t.world_pan + pan_step;
    let jump_pan = decompose(look_at(Vec3::ZERO, t.jump_launch_velocity, 0.0)).0;
    if sway_left < 0.0 {
        (t.sway_delay_remaining, t.sway_offset) = (v.sway_offset_delay, sway_new);
    } else {
        t.sway_delay_remaining = sway_left;
    }
    if jitter_left < 0.0 {
        (t.jitter_delay_remaining, t.jitter_offset) = (v.jitter_offset_delay, jitter_new);
    } else {
        t.jitter_delay_remaining = jitter_left;
    }
    let toward_jump = compose(jump_pan, tilt0, roll0);
    let sway = f.sway.step(t.sway_offset, v.sway_filter_rate, v.sway_filter_rate, occurred, dt);
    let jitter = f.jitter.step(t.jitter_offset, v.jitter_filter_rate, v.jitter_filter_rate, occurred, dt);
    let held = if v.fixed_pan { toward_jump } else { rig.rotation };
    let (sway, jitter) = if occurred { (Vec3::ZERO, Vec3::ZERO) } else { (sway, jitter) };
    let filtered = f.orientation.step(held, 0.1, 0.1, occurred, dt);
    let sway = f.sway_out.step(sway, 0.5, 0.5, occurred, dt);
    let jitter = f.jitter_out.step(jitter, 0.5, 0.5, occurred, dt);
    let offset = sway + jitter;
    let at = i.target_pos + offset;
    let pan = if v.fixed_pan { decompose(filtered).0 } else { pan0 };
    t.world_pan = if take_pan { pan } else { drifted };
    let orientation = compose(t.world_pan, pitch, 0.0);
    let position = orientation * back + at;
    s.fov = TUTORIAL_FOV;
    s.in_air = in_air(i);
    s.camera_orientation = orientation;
    s.camera_pos = position;
    Channels { position, rotation: orientation, interest: rig.interest, fov_deg: TUTORIAL_FOV }
}

pub fn step_local(f: &mut TutorialFilters, s: &mut Shared, i: &Inputs, rig: &Channels, dt: f32) -> Channels {
    target_up(s, i);
    let sign = if s.goofy { -1.0 } else { 1.0 };
    let (pan, tilt, roll) = (LOCAL_ROTATIONS.x, LOCAL_ROTATIONS.y, LOCAL_ROTATIONS.z);
    (s.carving_trigger, s.carving_weight) = (0.0, 0.05);
    let back = Vec3::NEG_X * i.tutorial.values.distance;
    let pan = f.local_pan.step(sign * pan, 0.3, 0.3, false, dt);
    s.in_air = in_air(i);
    let turned = (i.tutorial.target_rotation * compose(pan, tilt, roll)).normalize();
    let (pan, tilt, roll) = decompose(turned);
    let orientation = compose(pan, tilt, roll);
    s.camera_orientation = orientation;
    let position = orientation * back + i.target_pos;
    s.camera_pos = position;
    Channels { position, rotation: orientation, interest: rig.interest, fov_deg: TUTORIAL_FOV }
}
