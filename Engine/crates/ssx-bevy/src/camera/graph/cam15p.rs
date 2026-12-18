use bevy::math::{Quat, Vec3};

use super::cam3p::avalanche_shake_trigger;
use super::{
    CameraPresets, Channels, GraphState, HINGE_ANGLE, Inputs, Shared, decompose, hinge_or_reset, lerp, look_at,
    noise_layer_signals, range_change, range_change_clamp, right_axis, scale_distance,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant15 {
    Ground,
    Air,
    Rails,
    Wipeout,
    Heli,
}

struct Params15 {
    y_offset: f32,
    hinge: f32,
    pitch_clamp: f32,
    pitch_offset: f32,
    distance: f32,
    lookahead: f32,
}

fn params15(v: Variant15, p: &CameraPresets) -> Params15 {
    let (y_offset, pitch_offset, distance) = match v {
        Variant15::Ground => (0.53, p.p15_pitch_offset, p.p15_distance),
        Variant15::Air => (0.6, p.p15_pitch_offset_air, p.p15_distance_air),
        Variant15::Rails => (0.4, p.p15_pitch_offset_rails, p.p15_distance_rails),
        Variant15::Wipeout => (0.5, p.p15_pitch_offset_wipeout, p.p15_distance_wipeout),
        Variant15::Heli => (0.6, p.p15_pitch_offset_air, p.p15_distance_heli),
    };
    let air = matches!(v, Variant15::Air | Variant15::Heli);
    let air_clamp = air || v == Variant15::Wipeout;
    Params15 {
        y_offset,
        hinge: if air { p.p15_hinge_air } else { p.p15_hinge },
        pitch_clamp: if air_clamp { p.p15_pitch_clamp_air } else { p.p15_pitch_clamp },
        pitch_offset,
        distance,
        lookahead: if air_clamp { p.p15_lookahead_air } else { p.p15_lookahead },
    }
}

const HELI_YAW: f32 = 0.99;

// PORT(choice): with the Camera Settings' switch `smooth_close_camera` on (PR #161) the 15P graphs' position and aim
// pass through two cascaded first-order low-pass stages each (offset 0.4 / 0.25, aim 0.4 / 0.4), as the 3P graphs
// filter theirs; they run once per camera step (the ride's fixed step, whatever the frame rate) and start on their
// input in every new graph instance (a node's entry, a rewind's rebuild, a new camera after a respawn or a NIS). The
// console's 15P graphs take the offset and the orientation as computed.
const SMOOTH_OFFSET: (f32, f32) = (0.4, 0.25);
const SMOOTH_AIM: (f32, f32) = (0.4, 0.4);

pub fn step_15p(v: Variant15, g: &mut GraphState, s: &mut Shared, i: &Inputs, camera_pos: Vec3, dt: f32) -> Channels {
    let presets = &i.presets;
    let p = params15(v, presets);
    s.y_offset = p.y_offset;
    s.up = (s.up + (i.ground_normal - s.up) * 0.1).try_normalize().unwrap_or(Vec3::Y);
    if !s.in_air {
        s.target_speed = i.speed;
    }
    s.camera_is_boosting = i.boosting;
    let boost_fov = g.boost.step(s.fov_from_boost, 0.1, 0.05, false, dt);
    let dfov = 1.2 * (presets.distance - presets.distance_preset);
    let (fmin, fmax) = (dfov + presets.fov_min, dfov + presets.fov_max);
    let ft = range_change_clamp(s.target_speed, 20.0, 57.0, fmin, fmax);
    let widened = lerp(s.fov_base, ft, (0.015 * dt).clamp(0.0, 1.0)).max(ft);
    let sense = presets.sense_of_speed;
    s.fov_base = if sense { widened } else { fmin };
    let fov = if sense { boost_fov + widened } else { fmin };
    let decayed = s.fov_from_boost - 0.3 * dt;
    s.fov_from_boost = if i.boosting { decayed.max(16.0) } else { decayed.max(0.0) };
    let size = (fmin.to_radians() * 0.5).tan() / (fov.to_radians() * 0.5).tan();
    let dist =
        if sense { p.distance * size * range_change(s.fov_base / fmin, 0.9, 1.2, 0.98, 1.05) } else { p.distance };
    noise_layer_signals(s, i, dist);
    avalanche_shake_trigger(s, i);
    let pivot = i.target_pos + g.velocity.step(i.velocity, 1.0, 0.8, false, dt);
    let a = pivot + s.up * p.y_offset;
    let hinge = hinge_or_reset(s);
    let (sin_h, cos_h) = HINGE_ANGLE.sin_cos();
    let d = (pivot - hinge).try_normalize().unwrap_or(Vec3::X);
    let flat = Vec3::new(d.x, 0.0, d.z);
    let clamped = d.y < -cos_h || d.y > cos_h;
    let horizontal = if clamped { scale_distance(Vec3::ZERO, flat, sin_h) } else { flat };
    s.hinge = pivot - scale_distance(Vec3::ZERO, Vec3::new(0.0, d.y.clamp(-cos_h, cos_h), 0.0) + horizontal, p.hinge);
    let b = a + look_at(s.hinge, pivot, 0.0) * Vec3::new(p.lookahead, 0.0, 0.0) + i.velocity * -0.1;
    let cam = scale_distance(b, a, b.distance(a) + dist);
    let q = look_at(cam, b, 0.0);
    let tilt = decompose(q).1;
    let span = if p.pitch_offset < 0.0 { tilt + p.pitch_clamp } else { p.pitch_clamp - tilt };
    let pitch = Quat::from_axis_angle(right_axis(q), span * p.pitch_offset);
    let yaw = if v == Variant15::Heli {
        let side = (i.target_pos - i.heli_position).cross(camera_pos - i.heli_position).y;
        Quat::from_axis_angle(Vec3::Y, if side > 0.0 { -HELI_YAW } else { HELI_YAW })
    } else {
        Quat::IDENTITY
    };
    let turn = pitch * yaw;
    s.in_air = i.airborne && !i.wipeout;
    s.fov = fov;
    let (position, rotation) = (a + turn * (cam - a), (turn * q).normalize());
    if !i.qol.smooth_close_camera {
        return Channels { position, rotation, interest: b, fov_deg: fov };
    }
    let aim = position + rotation * Vec3::X * b.distance(a);
    let position = g.close_offset.step(position - a, SMOOTH_OFFSET.0, SMOOTH_OFFSET.1, false, dt) + a;
    let aim = g.close_aim.step(aim - a, SMOOTH_AIM.0, SMOOTH_AIM.1, false, dt) + a;
    Channels { position, rotation: look_at(position, aim, 0.0), interest: b, fov_deg: fov }
}
