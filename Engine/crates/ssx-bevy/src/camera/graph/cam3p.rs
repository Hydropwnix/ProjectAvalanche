use bevy::math::{Quat, Vec3};

use super::{
    CameraPresets, Channels, GraphState, HINGE_ANGLE, HINGE_DISTANCE_MAX, Inputs, LOOKAHEAD_TICKS, Shared, Variant,
    clamp_float, decompose, frame_camera_x, hinge_or_reset, lerp, look_at, range_change, range_change_clamp,
    right_axis, scale_distance,
};

pub(super) const AVALANCHE_STRENGTH: f32 = 3.0;
const AVALANCHE_STRENGTH_FAR: f32 = 2.0;
const AVALANCHE_ADDED_PITCH: f32 = -0.5;

pub(super) fn avalanche_terms(
    g: &mut GraphState,
    s: &mut Shared,
    p: &CameraPresets,
    mass: f32,
    strength: f32,
    dt: f32,
) -> (f32, f32) {
    let ramp = range_change_clamp(mass, p.avalanche_mass_min, p.avalanche_mass_max, 0.0, 1.0);
    let filtered = g.av_mass.step(ramp, 0.5, 0.5, false, dt);
    let returning = lerp(s.avalanche_intensity, 0.0, p.avalanche_return_rate);
    s.avalanche_intensity = filtered.max(returning);
    let i = s.avalanche_intensity;
    let pitch = g.av_pitch.step(i * AVALANCHE_ADDED_PITCH, 0.3, 0.3, false, dt);
    let strength = p.avalanche_intensity_preset * strength;
    let added = g.av_distance.step(strength * lerp(0.0, p.avalanche_max_distance_offset, i), 0.1, 0.8, false, dt);
    s.added_distance = added;
    (pitch, added)
}

pub(super) fn avalanche_shake_trigger(s: &mut Shared, i: &Inputs) {
    s.avalanche_shake = f32::from(u8::from(i.alive && i.wipeout && i.bailed_by_avalanche));
}

const LAYER_DISTANCE: (f32, f32) = (3.0, 30.0);
const LAYER_VELOCITY: f32 = 0.5;

pub fn determine_carving_weight(
    speed: f32,
    mass: f32,
    distance_mod: f32,
    boosting: bool,
    uber: bool,
    alive: bool,
) -> f32 {
    if !(mass <= 0.0 && !uber && alive) {
        return 0.0;
    }
    if boosting {
        return 1.0;
    }
    let x = speed * distance_mod;
    let x = if -x >= 0.0 { 0.0 } else { x };
    if 1.0 - x >= 0.0 { x } else { 1.0 }
}

pub fn noise_layer_signals(s: &mut Shared, i: &Inputs, dist: f32) {
    let p = &i.presets;
    let speed = range_change(i.speed, p.layer_carving_min_speed, p.layer_carving_max_speed, 0.0, 1.0);
    let near = range_change_clamp(dist, LAYER_DISTANCE.0, LAYER_DISTANCE.1, 1.0, 0.0);
    s.carving_trigger = f32::from(u8::from(i.alive));
    s.carving_weight = determine_carving_weight(speed, i.aggregate_mass, near, i.boosting, false, i.alive);
    s.wipeout_trigger = f32::from(u8::from(i.wipeout && i.alive));
    let moving = range_change_clamp(i.velocity.length(), 0.0, LAYER_VELOCITY, 0.0, 1.0);
    s.wipeout_weight = (s.wipeout_trigger * near).min(moving);
}

pub fn step(v: Variant, g: &mut GraphState, s: &mut Shared, i: &Inputs, dt: f32) -> Channels {
    let p = &i.presets;
    let ground = !matches!(v, Variant::Air | Variant::FarAir);
    let far = matches!(v, Variant::FarGround | Variant::FarAir);
    let y_offset = match v {
        Variant::Ground => s.player_offset_y,
        Variant::Air => 0.7,
        Variant::Grind => p.player_offset_grind_y,
        Variant::FarGround => p.player_offset_y_far,
        Variant::FarAir => 0.9,
    };
    s.y_offset = y_offset;
    let ratio = p.distance_preset / p.distance_master;
    let inverse = p.distance_master / p.distance_preset;
    let k_up = if ground { 0.05 } else { 0.1 };
    s.up = (s.up + (i.ground_normal - s.up) * k_up).try_normalize().unwrap_or(Vec3::Y);
    if !s.in_air {
        s.target_speed = i.speed;
    }
    s.camera_is_boosting = i.boosting;
    let boost_edge = !s.camera_is_boosting && i.boosting;
    let boost_fov = g.boost.step(s.fov_from_boost, 0.1, 0.05, false, dt);
    let dfov = 1.2 * (p.distance - p.distance_preset);
    let (fmin, fmax) = (dfov + p.fov_min, dfov + p.fov_max);
    let ft = range_change_clamp(s.target_speed, 20.0, 57.0, fmin, fmax);
    let widened = lerp(s.fov_base, ft, (0.015 * dt).clamp(0.0, 1.0)).max(ft);
    s.fov_base = if p.sense_of_speed { widened } else { fmin };
    let fov = if p.sense_of_speed { boost_fov + widened } else { fmin };
    let decayed = s.fov_from_boost - 0.3 * dt;
    let held = if i.boosting { decayed.max(16.0) } else { decayed.max(0.0) };
    s.fov_from_boost = if boost_edge { 60.0 } else { held };
    let strength = if far { AVALANCHE_STRENGTH_FAR } else { AVALANCHE_STRENGTH };
    let (av_pitch, av_distance) = avalanche_terms(g, s, p, i.aggregate_mass, strength, dt);
    avalanche_shake_trigger(s, i);
    let distance = match v {
        Variant::Ground => p.distance,
        Variant::Air => p.distance_air,
        Variant::Grind => p.distance_grind,
        Variant::FarGround => p.distance_far,
        Variant::FarAir => p.distance_air_far,
    };
    let d0 = ratio * (av_distance + distance);
    let size = (fmin.to_radians() * 0.5).tan() / (fov.to_radians() * 0.5).tan();
    let dist = if p.sense_of_speed { d0 * size * range_change(s.fov_base / fmin, 0.9, 1.2, 0.98, 1.05) } else { d0 };
    noise_layer_signals(s, i, dist);
    let a0 = if ground { i.target_pos + i.target_up * 0.3 } else { i.target_pos };
    let a = a0 + s.up * (ratio * y_offset);
    let hinge = hinge_or_reset(s);
    let (sin_h, cos_h) = HINGE_ANGLE.sin_cos();
    let d = (a0 - hinge).try_normalize().unwrap_or(Vec3::X);
    let flat = Vec3::new(d.x, 0.0, d.z);
    let clamped = d.y < -cos_h || d.y > cos_h;
    let horizontal = if clamped { scale_distance(Vec3::ZERO, flat, sin_h) } else { flat };
    let length = clamp_float(s.hinge_distance, 0.5 + d0, HINGE_DISTANCE_MAX);
    s.hinge = a0 - scale_distance(Vec3::ZERO, Vec3::new(0.0, d.y.clamp(-cos_h, cos_h), 0.0) + horizontal, length);
    let mut b = a + look_at(s.hinge, a0, 0.0) * Vec3::new(p.lookahead, 0.0, 0.0);
    if ground {
        b += i.velocity * LOOKAHEAD_TICKS;
    }
    let (rider_span, ahead_span) = if v == Variant::FarGround { (0.25, 0.35) } else { (0.3, 0.7) };
    let rider_span = inverse * rider_span;
    let pa = if i.track_finished { p.finished_offset } else { lerp(0.5 - rider_span, 0.5 + rider_span, s.player_skew) };
    let pb = if ground {
        lerp(0.5 - ahead_span, 0.5 + ahead_span, s.lookahead_skew)
    } else {
        lerp(0.25, 0.75, s.player_skew)
    };
    let lean_roll = if far { 0.01 } else { 0.25 };
    let roll = if ground { g.roll.step(i.lean * lean_roll, 0.01, 0.7, dt) } else { 0.0 };
    let (cam, target, orient) = frame_camera_x(a, b, pa, pb, dist, roll, s.fov_base);
    let offset = match v {
        Variant::Ground => p.pitch_offset,
        Variant::Air => p.pitch_offset_air,
        Variant::Grind => p.pitch_offset_grind,
        Variant::FarGround => p.pitch_offset_ground_far,
        Variant::FarAir => p.pitch_offset_air_far,
    };
    let po = (ratio * (av_pitch + offset) + p.pitch_preset).clamp(-p.pitch_clamp, p.pitch_clamp);
    let tilt = decompose(orient).1;
    let span = if po < 0.0 { tilt + p.pitch_clamp } else { p.pitch_clamp - tilt };
    let cam = a + Quat::from_axis_angle(right_axis(orient), span * po) * (cam - a);
    s.in_air = i.airborne && !i.wipeout;
    let h = range_change_clamp(
        s.target_speed,
        0.0,
        70.0,
        1.0 - p.humanizing_min_speed_strength,
        1.0 - p.humanizing_max_speed_strength,
    );
    let v_xz = lerp(0.8, 0.9, h).clamp(0.8, 0.9);
    let v_y = if s.in_air { 0.3 } else { lerp(0.5, 0.75, h).clamp(0.5, 0.75) };
    let v_y = g.humanize.step(v_y, 0.05, 0.05, false, dt);
    let xz = g.target_xz.step(target, 0.7, v_xz, false, dt);
    let filtered_y = g.target_y.step(target, 0.3, v_y, false, dt).y;
    let y = if s.in_air { target.y } else { filtered_y };
    let picked = if s.handycam { Vec3::new(xz.x, y, xz.z) } else { target };
    let target = g.target.step(picked, 0.5, 0.5, false, dt);
    let cam_f = g.camera.step(cam, 0.5, 0.3, false, dt);
    let gap = g.distance.step(cam_f.distance(target), 0.2, 0.2, false, dt);
    let eye = scale_distance(target, cam_f, gap);
    let at = if ground { eye } else { scale_distance(a, eye, cam.distance(a)) };
    let q = look_at(eye, target, roll);
    let tilt = decompose(q).1;
    let fix = Quat::from_axis_angle(right_axis(q), tilt.clamp(-p.pitch_clamp, p.pitch_clamp) - tilt);
    s.fov = fov;
    Channels { position: a + fix * (at - a), rotation: (fix * q).normalize(), interest: a, fov_deg: fov }
}

pub fn step_death(s: &mut Shared, i: &Inputs, rig: &Channels) -> Channels {
    s.up = i.target_pos.try_normalize().unwrap_or(Vec3::Y);
    Channels { fov_deg: s.fov_base, ..*rig }
}

pub(super) const REVERSE_Y_OFFSET: f32 = -7.0;
const REVERSE_TILT: (f32, f32) = (-1.0, 0.3);

pub fn step_reverse(s: &mut Shared, i: &Inputs) -> Channels {
    let p = &i.presets;
    s.y_offset = REVERSE_Y_OFFSET;
    let ratio = p.distance_preset / p.distance_master;
    let distance = ratio * p.reverse_distance;
    let a0 = i.target_pos + i.target_up * 0.3;
    s.up = (s.up + (i.ground_normal - s.up) * 0.05).try_normalize().unwrap_or(Vec3::Y);
    let a = a0 + s.up * (ratio * REVERSE_Y_OFFSET);
    let hinge = hinge_or_reset(s);
    let (sin_h, cos_h) = HINGE_ANGLE.sin_cos();
    let d = (a0 - hinge).try_normalize().unwrap_or(Vec3::X);
    let flat = Vec3::new(d.x, 0.0, d.z);
    let clamped = d.y < -cos_h || d.y > cos_h;
    let horizontal = if clamped { scale_distance(Vec3::ZERO, flat, sin_h) } else { flat };
    let length = clamp_float(s.hinge_distance, 0.5 + distance, HINGE_DISTANCE_MAX);
    s.hinge = a0 - scale_distance(Vec3::ZERO, Vec3::new(0.0, d.y.clamp(-cos_h, cos_h), 0.0) + horizontal, length);
    let look = a + look_at(s.hinge, a0, 0.0) * Vec3::new(p.reverse_lookahead, 0.0, 0.0);
    let cam = scale_distance(a, look, distance);
    let (pan, tilt, roll) = decompose(look_at(cam, a, 0.0));
    let tilt = tilt.clamp(REVERSE_TILT.0, REVERSE_TILT.1);
    let q = Quat::from_rotation_y(pan) * Quat::from_rotation_z(tilt) * Quat::from_rotation_x(roll);
    let po = (ratio * p.reverse_pitch_offset + p.pitch_preset).clamp(-p.pitch_clamp, p.pitch_clamp);
    let rc = p.reverse_pitch_clamp;
    let span = if po < 0.0 { decompose(q).1 + rc } else { rc - decompose(q).1 };
    let r = Quat::from_axis_angle(right_axis(q), span * po);
    let position = a + r * (cam - a);
    s.in_air = i.airborne && !i.wipeout;
    avalanche_shake_trigger(s, i);
    Channels { position, rotation: look_at(position, a, 0.0), interest: a, fov_deg: p.fov_reverse }
}
