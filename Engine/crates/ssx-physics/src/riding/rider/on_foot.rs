//! The ride's side of the rider on foot ([`crate::foot`], the On-foot mod): off the board at a full stop, back on it at
//! any time, and what the rest of the game reads of the rider meanwhile.
use super::*;
use crate::foot::{Ground, MOUNTED_AT, STOPPED_SPEED, Sound, TRAJ_HEIGHT, Walk};

/// The sounds on foot by their audio tags: the game's own, and the `OnFoot_` ones the audio makes itself (the game's
/// snow footsteps play in its cutscenes only: no bank of a run has them).
fn tag(sound: Sound) -> &'static str {
    match sound {
        Sound::Step => "OnFoot_Step",
        Sound::Run => "OnFoot_Run",
        Sound::Jump => "OnFoot_Jump",
        Sound::Land => "OnFoot_Land",
        Sound::Slam => "OnFoot_Slam",
        Sound::Roll => "OnFoot_Roll",
        Sound::Burst => "OnFoot_Burst",
        Sound::Skid => "OnFoot_Skid",
        Sound::Kick => "OnFoot_Kick",
        Sound::Reach => "OnFoot_Reach",
        Sound::Throw => "trigger_Spin_Swish",
        Sound::Unstrap => "trigger_F_BootBinding_Out",
        Sound::Grab => "trigger_F_Board_Grab",
        Sound::Board => "trigger_F_BootBinding_In",
    }
}

fn can_step_off(s: &RiderState, finished: bool) -> bool {
    s.state == RideState::Riding
        && s.gameplay.is_some()
        && s.contact.is_some()
        && s.death.is_alive()
        && s.velocity.length() * TICKS_PER_SECOND < STOPPED_SPEED
        && !finished
        && !s.janked.janked
        && !s.grind.is_grinding()
        && !(s.landing.uber_crash || s.landing.tumbling || s.board_particle.enabled || s.uber_trigger)
        && s.heli_trick.is_none()
}

fn step_off(s: &mut RiderState, w: &World) {
    let heading = s.traj_orientation * Vec3::X * if s.kin.fwd < 0.0 { -1.0 } else { 1.0 };
    let view = if s.foot.view == Vec3::ZERO { heading } else { s.foot.view };
    let Some(mut walk) = Walk::new(&w.collision, s.board_point(), heading, view) else { return };
    walk.velocity = s.velocity * TICKS_PER_SECOND;
    (s.foot.walk, s.foot.left) = (Some(walk), None);
    s.get_going = None;
    s.audio_tags.push(audio(Sound::Unstrap));
}

fn step_on(s: &mut RiderState) {
    let Some(mut walk) = s.foot.walk.take() else { return };
    let flat = Vec3::new(walk.velocity.x, 0.0, walk.velocity.z);
    let ahead = if flat.length() > 1.0 { flat.normalize() } else { crate::foot::facing(walk.yaw) };
    // (off a wall, not onto it)
    let off = walk.wall.take().unwrap_or(Vec3::ZERO);
    walk.feet += Vec3::new(off.x, 0.0, off.z) * 0.7;
    walk.grounded &= off == Vec3::ZERO;
    let up = if walk.grounded { walk.normal } else { Vec3::Y };
    let x = (ahead - up * ahead.dot(up)).try_normalize().unwrap_or_else(|| up.any_orthonormal_vector());
    let q = Quat::from_mat3(&glam::Mat3::from_cols(x, up, x.cross(up))).normalize();
    (s.traj_orientation, s.alignment, s.heading) = (q, q, x);
    let v = if walk.grounded { walk.velocity - up * walk.velocity.dot(up) } else { walk.velocity };
    (s.velocity, s.traj_velocity, s.filtered_velocity) =
        (v / TICKS_PER_SECOND, v / TICKS_PER_SECOND, v / TICKS_PER_SECOND);
    s.traj = walk.soles() + up * TRAJECTORY_HEIGHT_DOF;
    (s.traj_cached, s.traj_cached_prev) = (s.traj, s.traj);
    (s.angular_velocity, s.angular_velocity_q) = (Vec3::ZERO, Quat::IDENTITY);
    s.filtered_angular_velocity = Quat::IDENTITY;
    s.janked = JankedState::new(s.traj);
    s.foot.step_on(walk);
    s.audio_tags.push(audio(Sound::Grab));
}

/// A sound of the walk's, the boots' ones by what they are on (`OnFoot_Run_Rock`).
fn heard(sound: Sound, ground: Ground) -> ssx_assets::anim_eval::AudioTagEvent {
    let mut a = audio(sound);
    if a.name.starts_with("OnFoot_") && sound != Sound::Burst {
        a.name = format!("{}_{ground:?}", a.name);
    }
    a
}

fn audio(sound: Sound) -> ssx_assets::anim_eval::AudioTagEvent {
    ssx_assets::anim_eval::AudioTagEvent { name: tag(sound).into(), system: 0, event: 0 }
}

/// The run's push carried on into the ride, along the way the board goes; a stick pulled back or a fall ends it.
fn push(s: &mut RiderState, stick: Vec2, dt: f32) {
    if s.foot.walk.is_some() || s.janked.janked || stick.y < -0.4 {
        s.foot.launch = None;
        return;
    }
    if let Some((t, 0.0)) = s.foot.launch.as_mut() {
        // (a stick held since before counts as pushed just now)
        *t += dt;
        if *t >= MOUNTED_AT {
            (s.foot.launch, s.stick_prev) = (None, Vec2::ZERO);
        }
        return;
    }
    let v = s.velocity;
    let more = s.foot.push(v.length() * TICKS_PER_SECOND, dt) / TICKS_PER_SECOND;
    if more > 0.0 && s.contact.is_some() {
        let ahead = s.traj_orientation * Vec3::X * if s.kin.fwd < 0.0 { -1.0 } else { 1.0 };
        let by = v.try_normalize().filter(|_| v.length() * TICKS_PER_SECOND > 0.5).unwrap_or(ahead) * more;
        (s.velocity, s.traj_velocity) = (s.velocity + by, s.traj_velocity + by);
    }
}

/// What a step with the rule on comes to.
pub(super) enum Foot {
    /// On the board: the step goes on as the game's.
    Board,
    /// Just back on the board: the step goes on as a start of the riding.
    Mounted,
    /// On foot: the step is done but for its end ([`on_foot_step`]).
    Walking,
}

pub(super) fn foot_flow(s: &mut RiderState, w: &World, finished: bool, stick: Vec2, dt: f32) -> Foot {
    if !w.switches.on_foot {
        return Foot::Board;
    }
    let pressed = s.foot.pressed_board();
    let mut change = Foot::Board;
    if s.foot.walk.is_some() {
        if pressed || finished || !s.death.is_alive() {
            step_on(s);
            change = Foot::Mounted;
        }
    } else if pressed && can_step_off(s, finished) {
        step_off(s, w);
    }
    if s.foot.launch.is_some() {
        push(s, stick, dt / TICKS_PER_SECOND);
    }
    let snow = s.weights[SNOW_COVERAGE] * s.surface.snow_depth;
    s.foot.step(&w.collision, snow, dt / TICKS_PER_SECOND);
    s.foot.prev = s.foot.pad;
    let ground = s.foot.walk.as_ref().or(s.foot.left.as_ref()).map_or(Ground::Snow, |w| w.ground);
    for k in 0..s.foot.sounds.len() {
        s.audio_tags.push(heard(s.foot.sounds[k], ground));
    }
    if s.foot.walk.is_some() { Foot::Walking } else { change }
}

/// The rider's place, speed and ground as the walk has them.
fn publish(s: &mut RiderState, walk: &Walk) {
    let q = walk.orientation();
    (s.traj, s.traj_orientation, s.alignment, s.alignment_frame) = (walk.traj(), q, q, Quat::IDENTITY);
    let v = walk.velocity / TICKS_PER_SECOND;
    (s.velocity, s.traj_velocity, s.filtered_velocity) = (v, v, v);
    (s.state, s.on_ground, s.stopped) = (RideState::Riding, true, walk.speed() < 0.3);
    s.gameplay.get_or_insert_with(GameplayNode::new);
    s.graph = GraphFeedback {
        driven: true,
        traj_height_dof: TRAJ_HEIGHT,
        ground_offset: walk.feet - walk.traj(),
        board_x: Vec3::Y,
        board_z: q * Vec3::X,
        board_offset: walk.feet - walk.traj(),
        traj_rotation: q * Quat::from_rotation_y(-FRAC_PI_2),
        ..GraphFeedback::default()
    };
}

pub(super) fn on_foot_step(s: &mut RiderState, start: &StepStart, dt: f32, x: &mut StepContext) {
    let Some(walk) = s.foot.walk else { return };
    publish(s, &walk);
    let feedback = s.graph;
    if let Some(g) = x.graph.as_deref_mut() {
        // The graph stands on the board underneath (a rewind's poses and the way back to riding need it running); the
        // walk is drawn over it.
        (s.velocity, s.traj_velocity) = (Vec3::ZERO, Vec3::ZERO);
        g.update_controllers(s, &Input::default(), &TrickInput::default(), start, dt, None);
        s.transition_correction = g.transition_correction();
        g.take_audio_tags();
        g.finish(s);
        g.take_transition_tags();
        g.take_driver_events();
        g.take_pin_events();
        g.take_queued_queries();
        publish(s, &walk);
        s.graph = feedback;
    }
}
