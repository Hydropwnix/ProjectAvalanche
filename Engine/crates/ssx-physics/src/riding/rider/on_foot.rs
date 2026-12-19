// PORT(choice): the hand-over is the port's own (pull request #147): SSX 2012 has no rider off the board, so no state
// of the game's is left for a walk; the rider's state reads as a stopped rider in `SF_Ride` (`publish`) while it
// walks, the board's sounds and tricks rest, and the survival, timers and scoring go on as on the board.
use super::*;
use crate::foot::{FootState, Ground, MOUNTED_AT, STOPPED_SPEED, Sound, TRAJ_HEIGHT, UNFOLD_TIME, Walk};

fn tag(sound: Sound) -> &'static str {
    match sound {
        Sound::Step => "OnFoot_Step",
        Sound::Run => "OnFoot_Run",
        Sound::Jump => "OnFoot_Jump",
        Sound::Land => "OnFoot_Land",
        Sound::Slam => "OnFoot_Slam",
        Sound::Roll => "OnFoot_Roll",
        Sound::Throw => "OnFoot_Throw",
        Sound::Burst => "OnFoot_Burst",
        Sound::Hit => "OnFoot_Hit",
        Sound::Skid => "OnFoot_Skid",
        Sound::Kick => "OnFoot_Kick",
        Sound::Reach => "OnFoot_Reach",
        Sound::Axe => "OnFoot_Axe",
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

fn step_off(s: &mut RiderState, foot: &mut FootState, w: &World) {
    let heading = s.traj_orientation * Vec3::X * if s.kin.fwd < 0.0 { -1.0 } else { 1.0 };
    let view = if foot.view == Vec3::ZERO { heading } else { foot.view };
    let Some(mut walk) = Walk::new(&w.collision, s.board_point(), heading, view) else { return };
    walk.velocity = s.velocity * TICKS_PER_SECOND;
    (foot.walk, foot.left) = (Some(walk), None);
    s.get_going = None;
    s.audio_tags.push(audio(Sound::Unstrap));
}

fn step_on(s: &mut RiderState, foot: &mut FootState) {
    let Some(mut walk) = foot.walk.take() else { return };
    let flat = Vec3::new(walk.velocity.x, 0.0, walk.velocity.z);
    let ahead = if flat.length() > 1.0 { flat.normalize() } else { crate::foot::facing(walk.yaw) };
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
    foot.step_on(walk);
    s.audio_tags.push(audio(Sound::Grab));
}

fn take_off(s: &mut RiderState, foot: &mut FootState) {
    let Some(walk) = foot.walk else { return };
    step_on(s, foot);
    s.audio_tags.pop();
    (foot.left, foot.launch) = (None, None);
    foot.flying = Some(Walk { throw: None, since: 0.0, ..walk });
    let q = (s.traj_orientation * Quat::IDENTITY.slerp(walk.tilt, foot.flight)).normalize();
    (s.traj, s.traj_orientation, s.alignment) = (walk.traj(), q, q);
    (s.traj_cached, s.traj_cached_prev, s.janked) = (s.traj, s.traj, JankedState::new(s.traj));
    (s.wingsuit.hold_prev, s.wingsuit.hold, s.wingsuit.pad_r1) = (false, true, true);
}

fn fold_up(s: &mut RiderState, foot: &mut FootState, w: &World) {
    let Some(flown) = foot.flying.take() else { return };
    let view = if foot.view == Vec3::ZERO { s.traj_velocity } else { foot.view };
    let velocity = s.traj_velocity * TICKS_PER_SECOND;
    let walk = flown.fold(&w.collision, s.traj, s.traj_orientation, velocity, view);
    (foot.walk, foot.left, s.get_going) = (Some(walk), None, None);
    (s.wingsuit.signal, s.wingsuit.ticks) = (false, 0.0);
    (s.wingsuit.controller, s.wingsuit.blend, s.wingsuit.aerial_layer) = (None, None, None);
    (s.wingsuit.handle_weight, s.state_airborne, s.jump_airborne) = (0.0, false, false);
    (s.landing.uber_crash, s.landing.tumbling, s.uber_trigger) = (false, false, false);
    s.janked = JankedState::new(s.traj);
    s.tricks.land();
}

fn flight_ends(s: &RiderState, foot: &FootState, w: &World) -> bool {
    let v = s.traj_velocity;
    let (far, way) = (v.length(), v.normalize_or(-Vec3::Y));
    let opening = foot.flying.is_some_and(|f| f.since < 0.15);
    !(s.state.is_wingsuit() || opening)
        || s.close.is_very_close
        || w.collision.sphere_cast(s.traj, way, far * 3.0 + 0.5, 0.35).is_some()
        || w.collision.ray_cast(s.traj, -Vec3::Y, TRAJ_HEIGHT + 0.5).is_some()
}

fn heard(sound: Sound, ground: Ground) -> ssx_assets::anim_eval::AudioTagEvent {
    let mut a = audio(sound);
    if a.name.starts_with("OnFoot_") {
        a.name = format!("{}_{ground:?}", a.name);
    }
    a
}

fn audio(sound: Sound) -> ssx_assets::anim_eval::AudioTagEvent {
    ssx_assets::anim_eval::AudioTagEvent { name: tag(sound).into(), system: 0, event: 0 }
}

fn push(s: &mut RiderState, foot: &mut FootState, stick: Vec2, dt: f32) {
    if foot.walk.is_some() || s.janked.janked || stick.y < -0.4 {
        foot.launch = None;
        return;
    }
    if let Some((t, 0.0)) = foot.launch.as_mut() {
        *t += dt;
        if *t >= MOUNTED_AT {
            (foot.launch, s.stick_prev) = (None, Vec2::ZERO);
        }
        return;
    }
    let v = s.velocity;
    let more = foot.push(v.length() * TICKS_PER_SECOND, dt) / TICKS_PER_SECOND;
    if more > 0.0 && s.contact.is_some() {
        let ahead = s.traj_orientation * Vec3::X * if s.kin.fwd < 0.0 { -1.0 } else { 1.0 };
        let by = v.try_normalize().filter(|_| v.length() * TICKS_PER_SECOND > 0.5).unwrap_or(ahead) * more;
        (s.velocity, s.traj_velocity) = (s.velocity + by, s.traj_velocity + by);
    }
}

pub(super) enum Foot {
    Board,
    Mounted,
    Walking,
}

pub(super) fn foot_flow(s: &mut RiderState, w: &World, finished: bool, stick: Vec2, dt: f32) -> Foot {
    if !w.switches.on_foot {
        return Foot::Board;
    }
    let mut foot = s.foot.take().unwrap_or_default();
    let change = foot_flow_on(s, &mut foot, w, finished, stick, dt);
    s.foot = Some(foot);
    change
}

fn foot_flow_on(s: &mut RiderState, foot: &mut FootState, w: &World, finished: bool, stick: Vec2, dt: f32) -> Foot {
    let pressed = foot.pressed_board();
    let mut change = Foot::Board;
    foot.has_axes = w.survival.slots[crate::character::SLOT_ICE_AXE];
    if foot.flying.is_some() {
        if finished || !s.death.is_alive() {
            foot.flying = None;
        } else if flight_ends(s, foot, w) {
            fold_up(s, foot, w);
        }
    } else if let Some(walk) = foot.walk.filter(|_| !pressed && !finished && s.death.is_alive()) {
        if foot.pad.gear && s.wingsuit.enabled && s.wingsuit.can_use() && walk.can_fly(&w.collision) {
            take_off(s, foot);
            change = Foot::Mounted;
        }
    } else if foot.walk.is_some() {
        if pressed || finished || !s.death.is_alive() {
            step_on(s, foot);
            change = Foot::Mounted;
        }
    } else if pressed && can_step_off(s, finished) {
        step_off(s, foot, w);
    }
    if foot.launch.is_some() {
        push(s, foot, stick, dt / TICKS_PER_SECOND);
    }
    let snow = s.weights[SNOW_COVERAGE] * s.surface.snow_depth;
    foot.step(&w.collision, snow, dt / TICKS_PER_SECOND);
    foot.prev = foot.pad;
    let by = dt / TICKS_PER_SECOND / UNFOLD_TIME;
    foot.flight = (foot.flight + if foot.flying.is_some() { by } else { -by }).clamp(0.0, 1.0);
    if let Some(f) = foot.flying.as_mut() {
        f.since += dt / TICKS_PER_SECOND;
    }
    let ground = foot.walk.as_ref().or(foot.left.as_ref()).map_or(Ground::Snow, |w| w.ground);
    for &sound in &foot.sounds {
        if !matches!(sound, Sound::Throw | Sound::Burst | Sound::Hit) {
            s.audio_tags.push(heard(sound, ground));
        }
    }
    if foot.walk.is_some() { Foot::Walking } else { change }
}

fn publish(s: &mut RiderState, walk: &Walk) {
    let q = walk.orientation();
    (s.traj, s.traj_orientation, s.alignment, s.alignment_frame) = (walk.traj(), q, q, Quat::IDENTITY);
    let v = walk.velocity / TICKS_PER_SECOND;
    (s.velocity, s.traj_velocity, s.filtered_velocity) = (v, v, v);
    (s.state, s.on_ground, s.stopped) = (RideState::Riding, true, walk.speed() < 0.3);
    s.gameplay.get_or_insert_with(GameplayNode::new);
    s.ice_axe.blend_weight = walk.axes * walk.axes * (3.0 - 2.0 * walk.axes);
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
    let Some(walk) = s.foot.as_ref().and_then(|f| f.walk) else { return };
    publish(s, &walk);
    let feedback = s.graph;
    if let Some(g) = x.graph.as_deref_mut() {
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

impl RiderState {
    pub fn walking(&self) -> bool {
        self.foot.as_ref().is_some_and(|f| f.walk.is_some())
    }

    pub fn flying_off_foot(&self) -> bool {
        self.foot.as_ref().is_some_and(|f| f.flying.is_some())
    }
}
