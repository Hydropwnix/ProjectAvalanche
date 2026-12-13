use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use ssx_physics::nis_events::NisEvents;
use ssx_physics::rider::RiderState;
use ssx_physics::{KMH_PER_M_PER_TICK, SIM_HZ};

use super::controls::LiveInput;
use super::sim_clock::GameTime;
use super::{CasterContact, Clock, FootView, Pose, Ride, drawn_fraction, same_header};
use crate::camera::FlyCam;
use crate::camera::chase::ChaseCamera;
use crate::rider::skin::RiderRig;
use crate::rider::visual::{self as rider_visual, RiderBody, RiderRoot};
use crate::shell::screenshot::{FIXED_FRAME, FixedShotClock, PipelinesReady};

pub(super) fn pose_of(s: &RiderState, contact: CasterContact, warps: u32, hide_goggles: bool) -> Pose {
    Pose {
        traj: s.traj,
        traj_rot: super::trajectory_rotation(s),
        board: s.position,
        board_rot: s.alignment,
        contact,
        warps,
        hide_goggles,
        snapshot: true,
        foot: FootView::of(s),
    }
}

pub(super) fn hide_goggles(s: &RiderState, nis: &NisEvents) -> bool {
    nis.player_bool(s.start.as_ref().and_then(|l| l.intro.as_ref()), "BLN_HideGoggles")
}

pub(super) fn playback_pose(
    a: &RiderState,
    b: &RiderState,
    t: f32,
    contact: CasterContact,
    (warps, hide_goggles): (u32, bool),
) -> Pose {
    let (a, b) = (pose_of(a, contact, warps, hide_goggles), pose_of(b, contact, warps, hide_goggles));
    Pose {
        traj: a.traj.lerp(b.traj, t),
        traj_rot: a.traj_rot.slerp(b.traj_rot, t),
        board: a.board.lerp(b.board, t),
        board_rot: a.board_rot.slerp(b.board_rot, t),
        contact,
        warps,
        hide_goggles,
        snapshot: true,
        foot: a.foot.lerp(&b.foot, t),
    }
}

fn render_lag(lag: f32, fresh: u64, frame_dt: f32) -> f32 {
    let step = 1.0 / SIM_HZ;
    (lag + fresh as f32 * step - frame_dt).clamp(0.0, step)
}

fn render_blend(a: &Pose, b: &Pose, t: f32, hideable: bool) -> Pose {
    if !a.snapshot {
        return *b;
    }
    let f = drawn_fraction(a, b, t, hideable);
    let contact = CasterContact::blend(&a.contact, &b.contact, f, t);
    if !same_header(a, b, hideable) {
        let nearer = if f < 0.5 { a } else { b };
        return Pose { contact, ..*nearer };
    }
    let nlerp = |p: Quat, q: Quat| {
        let q = if p.dot(q) < 0.0 { -q } else { q };
        Quat::from_vec4(Vec4::from(p).lerp(Vec4::from(q), f)).normalize()
    };
    Pose {
        traj: a.traj.lerp(b.traj, f),
        traj_rot: nlerp(a.traj_rot, b.traj_rot),
        board: a.board.lerp(b.board, f),
        board_rot: nlerp(a.board_rot, b.board_rot),
        contact,
        warps: b.warps,
        hide_goggles: b.hide_goggles,
        snapshot: true,
        foot: a.foot.lerp(&b.foot, f),
    }
}

#[derive(Resource, Default)]
pub struct PausedFrames(pub u64);

pub(super) fn fixed_step(
    mut ride: ResMut<Ride>,
    mut rig: Option<ResMut<RiderRig>>,
    shadow: Option<Res<crate::particles::shadow_query::PlayerShadowQuery>>,
    (mut paused_frames, mut game_time): (ResMut<PausedFrames>, ResMut<GameTime>),
    chase: Option<Res<ChaseCamera>>,
    input: LiveInput,
) {
    let read = std::mem::take(&mut ride.step_read);
    if matches!(ride.clock, Clock::Fixed) && ride.hold && ride.paused {
        paused_frames.0 += 1;
        game_time.step(0.0);
        let r = &mut *ride;
        let ev = r.session.paused_frame(&mut r.state, &r.world);
        if ev.results || ev.finished || ev.looped {
            info!("Ride step {}: a paused frame's score manager: {ev:?}", r.steps);
        }
    }
    if matches!(ride.clock, Clock::Fixed) && !ride.hold {
        if ride.scripted() {
            ride.scripted_controls();
            ride.through_keys(input.pads.iter().map(|(_, p)| p), input.chase());
        } else if !read {
            ride.read_step_controls(&input);
        }
        ride.state.survival.shade_query = ride.shade_query(shadow.as_deref());
        let before = shade_trace_before(&ride, shadow.as_deref());
        ride.state.foot.view = chase.as_ref().and_then(|c| c.forward()).unwrap_or(Vec3::ZERO);
        let sim_dt =
            ride.advance(rig.as_deref_mut().map(|r| &mut r.anim), chase.as_ref().and_then(|c| c.reverse_camera()));
        game_time.step(sim_dt);
        shade_trace_after(&ride, before);
    }
}

fn shade_trace() -> Option<&'static std::sync::Mutex<std::io::BufWriter<std::fs::File>>> {
    static TRACE: std::sync::OnceLock<Option<std::sync::Mutex<std::io::BufWriter<std::fs::File>>>> =
        std::sync::OnceLock::new();
    TRACE
        .get_or_init(|| {
            let path = std::env::var("SSX_SHADE_TRACE").ok()?;
            let mut f = std::io::BufWriter::new(std::fs::File::create(&path).ok()?);
            use std::io::Write;
            let _ = writeln!(
                f,
                "step\tride_s\treadbacks\tgpu\tray\tshade\ttemperature\tmax\tquery_x\tquery_y\tquery_z\ttraj_x\ttraj_y\ttraj_z\tcascade\tmargin_m"
            );
            Some(std::sync::Mutex::new(f))
        })
        .as_ref()
}

fn shade_trace_before(
    ride: &Ride,
    q: Option<&crate::particles::shadow_query::PlayerShadowQuery>,
) -> Option<(u64, f32, f32, Vec3, Vec3, f32, f32)> {
    shade_trace()?;
    let ray = ride
        .world
        .survival
        .sun
        .map_or(1.0, |sun| ssx_physics::survival::shade_value(&ride.world.collision, ride.state.traj, sun));
    let (readbacks, gpu, cascade, margin) =
        q.map_or((0, f32::NAN, -1.0, 0.0), |q| (q.readbacks, q.value, q.cascade, q.margin));
    Some((readbacks, gpu, ray, ride.render.traj, ride.state.traj, cascade, margin * 1000.0))
}

fn shade_trace_after(ride: &Ride, before: Option<(u64, f32, f32, Vec3, Vec3, f32, f32)>) {
    let (Some(t), Some((readbacks, gpu, ray, q, p, cascade, margin))) = (shade_trace(), before) else { return };
    let v = &ride.state.survival;
    let Ok(mut f) = t.lock() else { return };
    use std::io::Write;
    let _ = writeln!(
        f,
        "{}\t{:.3}\t{readbacks}\t{gpu:.3}\t{ray:.0}\t{:.3}\t{:.4}\t{:.4}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{cascade:.0}\t{margin:.3}",
        ride.steps,
        ride.steps as f32 / SIM_HZ,
        v.shade,
        v.temperature,
        v.temperature_max,
        q.x,
        q.y,
        q.z,
        p.x,
        p.y,
        p.z
    );
    if ride.steps.is_multiple_of(30) {
        let _ = f.flush();
    }
}

pub(super) fn frame_step(
    ready: Option<Res<PipelinesReady>>,
    mut ride: ResMut<Ride>,
    mut rig: Option<ResMut<RiderRig>>,
    shadow: Option<Res<crate::particles::shadow_query::PlayerShadowQuery>>,
    (chase, mut game_time): (Option<Res<ChaseCamera>>, ResMut<GameTime>),
    (mut clock, mut time, mut strategy): (
        Option<ResMut<FixedShotClock>>,
        ResMut<Time<Virtual>>,
        ResMut<TimeUpdateStrategy>,
    ),
    input: LiveInput,
) {
    let ready = ready.is_some_and(|r| r.0) && !ride.hold;
    let (step_now, last, frame) = match &mut ride.clock {
        Clock::PerFrame { started, remaining, sub, drawn, phase } => {
            *started |= ready;
            let go = *started && *remaining > 0;
            if go {
                *remaining -= 1;
                *phase = *drawn % *sub;
                *drawn += 1;
            }
            (go && *phase == 0, go && *remaining == 0, (go && *remaining > 0).then(|| FIXED_FRAME / *sub))
        }
        Clock::Fixed => (false, false, None),
    };
    if let Some(clock) = clock.as_deref_mut() {
        clock.ride = true;
        clock.ride_done |= last;
        match frame {
            Some(d) => {
                *strategy = TimeUpdateStrategy::ManualDuration(d);
                time.unpause();
            }
            None => time.pause(),
        }
    }
    if step_now {
        if ride.scripted() {
            ride.scripted_controls();
            ride.through_keys(input.pads.iter().map(|(_, p)| p), input.chase());
        } else {
            ride.read_step_controls(&input);
        }
        ride.state.survival.shade_query = ride.shade_query(shadow.as_deref());
        let before = shade_trace_before(&ride, shadow.as_deref());
        ride.state.foot.view = chase.as_ref().and_then(|c| c.forward()).unwrap_or(Vec3::ZERO);
        let sim_dt =
            ride.advance(rig.as_deref_mut().map(|r| &mut r.anim), chase.as_ref().and_then(|c| c.reverse_camera()));
        game_time.step(sim_dt);
        shade_trace_after(&ride, before);
    }
    ride.report |= last;
}

pub(super) fn report(
    mut ride: ResMut<Ride>,
    cameras: Query<&Transform, With<FlyCam>>,
    rig: Option<Res<RiderRig>>,
    diagnostics: Res<DiagnosticsStore>,
) {
    if !ride.report {
        return;
    }
    ride.report = false;
    let s = &ride.state;
    let frame_ms = diagnostics.get(&FrameTimeDiagnosticsPlugin::FRAME_TIME).and_then(|d| d.smoothed()).unwrap_or(0.0);
    let drawn = rig.as_ref().map_or(ride.render.traj, |r| r.drawn_trajectory.0);
    let board = rig.as_ref().map_or(ride.render.board, |r| r.drawn_board);
    info!(
        "Ride after {} steps ({:.1} s): {:.1} km/h, {:?}{}, board point {:.2}, trajectory point {:.2}, drawn \
         AITrajectory {:.2}, drawn Board joint {:.2} ({:+.3} m along the normal from the board point), lean {:.1} deg, distance {:.0} m, physics step {:.3} ms, frame {frame_ms:.1} ms \
         (smoothed){}",
        ride.steps,
        ride.seconds(),
        s.speed() * KMH_PER_M_PER_TICK,
        s.state,
        if s.stopped { " (stopped)" } else { "" },
        s.position,
        s.traj,
        drawn,
        board,
        (board - s.position).dot(s.ground_normal),
        s.lean.to_degrees(),
        ride.distance,
        ride.step_ms,
        rig.map_or(String::new(), |r| {
            let (seconds, _, updates) = r.anim.graph().script_cost();
            format!(
                "; rider animation {:.3} ms/frame, its scripts {:.1} µs/step; {}",
                r.anim_ms,
                seconds * 1e6 / updates.max(1) as f64,
                r.anim.label()
            )
        }),
    );
    if s.contact.is_some() {
        let c =
            ssx_physics::ground::snow_compression(&ride.world.tuning.carving, &s.surface, s.carving.distance_carved);
        let drawn = s.weights[ssx_physics::surface::SNOW_COVERAGE] * s.surface.snow_depth;
        info!(
            "Ride snow: drawn surface {drawn:.3} m above the collision, ridden floor {c:.3} m (SnowDepth {:.2}, \
             RidingDepth {:.2}, carved {:.0} m)",
            s.surface.snow_depth, s.surface.riding_depth, s.carving.distance_carved
        );
    }
    let (l, sc) = (&s.landing, &s.score);
    info!(
        "Ride airborne play: landing {:?} (touchdown pitch {:+.0}, yaw {:+.0} deg; balance pitch {:+.0}), bailing {}, \
         trick {:?} {:?} {:?}, spin {:.0} / flip {:.0} deg, score {:.0}, bank {:.0}, last capture {:.0}{}, boost {:.1}",
        l.quality,
        l.touchdown_pitch.to_degrees(),
        l.touchdown_spin.to_degrees(),
        l.pitch.to_degrees(),
        l.is_bailing(),
        s.tricks.trick_type,
        s.tricks.phase,
        s.tricks.level,
        (sc.spin_fs + sc.spin_bs).to_degrees(),
        (sc.flip_fwd + sc.flip_bwd).to_degrees(),
        sc.score,
        sc.air_bank,
        sc.last_capture,
        if sc.last_lost { " (lost)" } else { "" },
        sc.boost,
    );
    for camera in &cameras {
        let look = camera.translation + camera.forward() * 10.0;
        info!(
            "Ride camera: --camera {:.2},{:.2},{:.2} --look-at {:.2},{:.2},{:.2}",
            camera.translation.x, camera.translation.y, camera.translation.z, look.x, look.y, look.z
        );
    }
}

pub(super) fn place_rider(
    time: Res<Time>,
    mut ride: ResMut<Ride>,
    rig: Option<Res<RiderRig>>,
    mut roots: Query<&mut Transform, (With<RiderRoot>, Without<RiderBody>)>,
    mut bodies: Query<&mut Transform, (With<RiderBody>, Without<RiderRoot>)>,
) {
    let step = 1.0 / SIM_HZ;
    let lag = match ride.clock {
        Clock::Fixed => render_lag(ride.render_lag, ride.steps.saturating_sub(ride.render_steps), time.delta_secs()),
        Clock::PerFrame { started: true, sub, phase, .. } => step * (sub - 1 - phase) as f32 / sub as f32,
        Clock::PerFrame { .. } => 0.0,
    };
    let frac = if ride.steps == 0 { 1.0 } else { 1.0 - lag / step };
    (ride.render_lag, ride.render_steps) = (lag, ride.steps);
    let hideable = rig.as_ref().is_some_and(|r| r.hides_goggles());
    ride.render = render_blend(&ride.prev, &ride.curr, frac, hideable);
    ride.render_time = (ride.steps as f32 / SIM_HZ - lag).max(0.0);
    let root = match rig {
        Some(_) => Transform::IDENTITY,
        None => Transform::from_translation(ride.render.board).with_rotation(ride.render.board_rot),
    };
    for mut transform in &mut roots {
        *transform = root;
    }
    for mut transform in &mut bodies {
        *transform = rider_visual::body_transform(ride.render.board_rot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_clock_alternates_newest_and_half_step() {
        let (frame, step) = (1.0 / 60.0, 1.0 / SIM_HZ);
        let (mut lag, mut overstep) = (0.0_f32, 0.0_f32);
        let mut lags = Vec::new();
        for _ in 0..8 {
            overstep += frame;
            let fresh = (overstep / step + 1e-4).floor() as u64;
            overstep -= fresh as f32 * step;
            lag = render_lag(lag, fresh, frame);
            lags.push((lag / step * 2.0).round() as u32);
        }
        assert_eq!(lags, [0, 1, 0, 1, 0, 1, 0, 1]);
        assert_eq!(render_lag(0.5 * step, 0, 0.1), 0.0);
    }

    fn pose(x: f32, warps: u32, active: bool) -> Pose {
        let contact = CasterContact { position: Vec3::new(x, 0.0, 0.0), active, ..CasterContact::default() };
        let (traj, board) = (Vec3::new(x, 1.0, 0.0), Vec3::new(x, 0.5, 0.0));
        let hide_goggles = false;
        Pose {
            traj,
            traj_rot: Quat::IDENTITY,
            board,
            board_rot: Quat::IDENTITY,
            contact,
            warps,
            hide_goggles,
            foot: FootView::default(),
            snapshot: true,
        }
    }

    #[test]
    fn a_goggles_mask_change_draws_the_nearer_snapshot() {
        let a = pose(0.0, 3, true);
        let b = Pose { hide_goggles: true, ..pose(80.0, 3, true) };
        assert!(!same_header(&a, &b, true) && same_header(&a, &b, false));
        for (t, x, hide) in [(0.25, 0.0, false), (0.49, 0.0, false), (0.5, 80.0, true), (0.75, 80.0, true)] {
            let p = render_blend(&a, &b, t, true);
            assert_eq!((p.traj.x, p.hide_goggles), (x, hide), "t {t}");
            assert_eq!(drawn_fraction(&a, &b, t, true), if t < 0.5 { 0.0 } else { 1.0 });
        }
        assert_eq!(render_blend(&a, &b, 0.25, false).traj.x, 20.0, "no goggle meshes: one header");
        assert_eq!(drawn_fraction(&a, &b, 0.25, false), 0.25);
        let both = Pose { hide_goggles: true, ..a };
        assert!(same_header(&both, &b, true), "the same mask on both");
    }

    #[test]
    fn a_warp_draws_the_nearer_snapshot() {
        let (a, b) = (pose(0.0, 3, true), pose(80.0, 4, true));
        for (t, x, warps) in
            [(0.0, 0.0, 3), (0.25, 0.0, 3), (0.49, 0.0, 3), (0.5, 80.0, 4), (0.75, 80.0, 4), (1.0, 80.0, 4)]
        {
            let p = render_blend(&a, &b, t, true);
            assert_eq!((p.traj.x, p.board.x, p.contact.position.x, p.warps), (x, x, x, warps), "t {t}");
            assert!(p.contact.active);
        }
        assert!(!render_blend(&a, &pose(80.0, 4, false), 0.75, true).contact.active, "the flag of both");
        let blended = render_blend(&a, &pose(80.0, 3, true), 0.25, true);
        assert_eq!((blended.traj.x, blended.contact.position.x), (20.0, 20.0));
        assert_eq!((drawn_fraction(&a, &b, 0.3, true), drawn_fraction(&a, &b, 0.6, true)), (0.0, 1.0));
        assert_eq!(drawn_fraction(&a, &pose(1.0, 3, true), 0.3, true), 0.3);
    }

    #[test]
    fn a_warp_at_144_hz_holds_the_old_step_until_half_way() {
        let (frame, step) = (1.0 / 144.0, 1.0 / SIM_HZ);
        let steps = [pose(0.0, 0, true), pose(1.0, 0, true), pose(81.0, 1, true), pose(82.0, 1, true)];
        let (mut lag, mut overstep, mut newest) = (0.0_f32, 0.0_f32, 0_usize);
        let mut drawn = Vec::new();
        for _ in 0..24 {
            overstep += frame;
            let fresh = ((overstep / step + 1e-4).floor() as usize).min(steps.len() - 1 - newest);
            overstep -= fresh as f32 * step;
            newest += fresh;
            lag = render_lag(lag, fresh as u64, frame);
            if newest >= 2 {
                let t = 1.0 - lag / step;
                drawn.push((newest, t, render_blend(&steps[newest - 1], &steps[newest], t, true).traj.x));
            }
        }
        for &(newest, t, x) in &drawn {
            let want = match (newest, t < 0.5) {
                (2, true) => 1.0,
                (2, false) => 81.0,
                _ => 81.0 + t,
            };
            assert!((x - want).abs() < 1e-4, "newest {newest} t {t}: {x} (want {want})");
        }
        assert!(drawn.iter().any(|&(n, t, _)| n == 2 && t < 0.5) && drawn.iter().any(|&(n, _, _)| n == 3));
    }

    #[test]
    fn a_new_render_state_draws_its_first_step_alone() {
        let built = Pose { snapshot: false, ..pose(0.0, 0, false) };
        let (first, second) = (pose(50.0, 1, true), pose(60.0, 1, true));
        for t in [0.0, 0.3, 0.5, 0.9, 1.0] {
            let p = render_blend(&built, &first, t, true);
            assert_eq!((p.traj.x, p.board.x, p.warps, p.contact.active), (50.0, 50.0, 1, true), "t {t}");
            assert_eq!(drawn_fraction(&built, &first, t, true), 1.0);
        }
        assert_eq!(render_blend(&first, &second, 0.3, true).traj.x, 53.0);
    }
}
