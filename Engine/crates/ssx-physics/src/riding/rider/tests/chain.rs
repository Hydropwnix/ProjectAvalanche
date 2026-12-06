use super::*;
use crate::wingsuit::{BlendCurve, LandSignal as L, NodeBlend, OldNode, OldSide, RideBlend, joint_of, traj_of};

fn lifetime(blend: RideBlend) -> usize {
    let mut b = NodeBlend::new(OldNode { side: OldSide::Carving, blend: None }, blend);
    (0..100).take_while(|_| b.advance(DT_TICKS).is_some()).count()
}

#[test]
fn time_scale_and_pivot_blends_live_their_updates() {
    let (tsb, pivot) = (|time| RideBlend::TimeScale { time }, |time| RideBlend::Pivot { time });
    assert_eq!(lifetime(tsb(15.0)), 7);
    assert_eq!(lifetime(tsb(16.0)), 7);
    assert_eq!(lifetime(tsb(8.0)), 3);
    assert_eq!(lifetime(tsb(6.0)), 2);
    assert_eq!(lifetime(pivot(6.0)), 3);
    assert_eq!(lifetime(pivot(0.0)), 2);
    assert_eq!(lifetime(RideBlend::Curve(BlendCurve { time: 8.0, curve: 0 })), 3);
}

#[test]
fn conduit_land_takes_its_first_passing_route() {
    let land = crate::testutil::ride_takes().land;
    let bits = |s: &[L]| s.iter().fold(0, |m, l| m | l.bit());
    let take =
        |set: &[L], early: bool| land.iter().find(|r| r.passes(bits(set), early)).map(|r| (r.to_riding, r.blend));
    let (tsb15, pivot6) = (RideBlend::TimeScale { time: 15.0 }, RideBlend::Pivot { time: 6.0 });
    let default = RideBlend::Curve(BlendCurve { time: 8.0, curve: 0 });
    let (sa, vc, ut) = (L::StateAirborne, L::VeryClose, L::UberTrigger);
    assert_eq!(take(&[sa, vc], false), Some((true, tsb15)));
    assert_eq!(take(&[sa], false), None, "only very close");
    assert_eq!(take(&[vc], false), None);
    assert_eq!(take(&[vc], true), Some((true, tsb15)));
    assert_eq!(take(&[vc, ut], false), None);
    assert_eq!(take(&[vc, ut], true), Some((true, pivot6)));
    assert_eq!(take(&[sa, vc, ut], false), Some((true, pivot6)));
    assert_eq!(take(&[sa, vc, ut, L::SignatureTrick], false), Some((true, default)));
    assert_eq!(take(&[sa, vc, L::BoardParticle], false), Some((true, pivot6)));
    assert_eq!(take(&[sa, vc, L::ImpactBail], false), Some((true, pivot6)));
    assert_eq!(take(&[L::AttemptBonk, sa, vc], false), Some((false, RideBlend::TimeScale { time: 8.0 })));
}

fn deploy_landing(w: &World) -> RiderState {
    let mut s = moving(w, Vec3::ZERO, Vec3::Z, 0.3);
    (s.state, s.first_air_tick, s.jump_ticks, s.jump_airborne, s.state_airborne) =
        (RideState::Jump, false, 6.0, false, false);
    assert!(s.close.is_very_close);
    s.wingsuit.enabled = true;
    s.wingsuit.race_proper_started = true;
    (s.wingsuit.hold, s.wingsuit.hold_prev) = (true, false);
    (s.jump.trigger, s.jump.allow) = (true, true);
    s.tricks.ticks_since_sig_held = 100.0;
    s
}

#[test]
fn a_deploy_landing_takes_the_pending_jump_within_the_update() {
    let w = world(plane(500.0, 0.0));
    let mut s = deploy_landing(&w);
    let (carving, taken) = transition(&mut s, &w, Vec2::ZERO, DT_TICKS, false);
    assert!(taken && carving.is_some(), "a carving controller built, its first update owed");
    assert_eq!(s.state, RideState::Riding);
    assert!(!s.jump.trigger, "the second `riding → airborne_jump` take consumed the trigger");
    assert!(!s.state_airborne, "the last node left (the wingsuit) cleared it");
    let top = s.wingsuit.blend.as_ref().expect("conduit_land's blend");
    assert_eq!(top.blend, RideBlend::TimeScale { time: 15.0 }, "[State_Airborne, VeryClose]");
    assert!(matches!(top.old.side, OldSide::Wingsuit(_)));
    let enter = top.old.blend.as_ref().expect("the jump's deploy");
    assert_eq!(enter.blend, RideBlend::Curve(BlendCurve { time: 12.0, curve: 0 }));
    let OldSide::Aerial(jump) = &enter.old.side else { panic!("the second jump: {:?}", enter.old.side) };
    assert!(jump.jump && jump.first, "left before its first update");
    let to_jump = enter.old.blend.as_ref().expect("riding → airborne_jump");
    assert_eq!(to_jump.blend, RideBlend::TimeScale { time: 8.0 });
    assert!(matches!(to_jump.old.side, OldSide::Carving) && to_jump.old.blend.is_none(), "the fourth node frozen");
}

#[test]
fn the_jump_deploys_only_in_the_air() {
    let w = world(plane(500.0, 0.0));
    for in_air in [false, true] {
        let mut s = deploy_landing(&w);
        s.close.is_very_close = false;
        let mut carving = None;
        let taken = wingsuit_flow::transition_once(&mut s, &w, false, in_air, &mut carving);
        assert_eq!(taken, in_air);
        assert_eq!(s.state, if in_air { RideState::WingsuitEnter } else { RideState::Jump });
    }
}

#[test]
fn the_aerial_jump_slave_holds_the_jumps_and_raises_state_airborne() {
    let w = world(plane(500.0, 0.0));
    for in_air in [true, false] {
        let mut s = moving(&w, Vec3::ZERO, Vec3::Z, 0.3);
        (s.state, s.first_air_tick, s.jump_ticks) = (RideState::Jump, true, 0.0);
        wingsuit_flow::chain(&mut s, &w, RideBlend::TimeScale { time: 8.0 });
        s.state = RideState::Riding;
        (s.jump.trigger, s.jump.allow, s.state_airborne) = (true, true, false);
        let (v, launch) = (s.velocity, s.last_launch);
        wingsuit_flow::update_chain(&mut s, &w, &Input::default(), in_air, DT_TICKS);
        assert!(!s.jump.allow && s.jump.trigger, "in air {in_air}");
        assert_eq!(s.state_airborne, in_air);
        assert_eq!((s.state, s.velocity, s.last_launch), (RideState::Riding, v, launch), "the entity's own");
        let Some(OldSide::Aerial(slave)) = s.wingsuit.blend.as_ref().map(|b| &b.old.side) else { panic!() };
        assert!(!slave.first && slave.jump_flow == Some(in_air) && slave.jump_ticks == DT_TICKS);
    }
    let mut s = deploy_landing(&w);
    (s.jump_ticks, s.state_airborne, s.wingsuit.hold) = (0.0, true, false);
    let mut carving = None;
    assert!(wingsuit_flow::land(&mut s, &w, false, &mut carving) && carving.is_some());
    s.state_airborne = false;
    (s.state, s.wingsuit.blend) = (RideState::Jump, None);
    assert!(!wingsuit_flow::land(&mut s, &w, false, &mut carving), "without it only from the Early window");
}

#[test]
fn the_aerial_airborne_slave_jumps_on_its_own() {
    let w = world(plane(500.0, 0.0));
    let mut s = moving(&w, Vec3::ZERO, Vec3::Z, 0.3);
    (s.state, s.first_air_tick) = (RideState::Airborne, true);
    wingsuit_flow::chain(&mut s, &w, RideBlend::TimeScale { time: 8.0 });
    s.state = RideState::Riding;
    (s.jump.trigger, s.jump.allow, s.air_jumped) = (true, true, false);
    let (v, launch) = (s.velocity, s.last_launch);
    wingsuit_flow::update_chain(&mut s, &w, &Input::default(), true, DT_TICKS);
    assert!(s.jump.allow && s.jump.trigger && !s.air_jumped);
    assert_eq!((s.velocity, s.last_launch), (v, launch));
    assert!(!s.state_airborne, "aerial_airborne has no SF_Jump");
}

fn landing_jump(w: &World) -> RiderState {
    let mut s = moving(w, Vec3::ZERO, Vec3::Z, 0.3);
    (s.state, s.first_air_tick, s.jump_ticks, s.jump_airborne, s.state_airborne) =
        (RideState::Jump, false, 20.0, true, true);
    assert!(s.close.is_very_close);
    (s.jump.trigger, s.jump.allow) = (true, true);
    s.tricks.ticks_since_sig_held = 100.0;
    s
}

#[test]
fn a_jump_taken_in_a_landings_update_reaches_the_graph() {
    let w = world(plane(500.0, 0.0));
    for pending in [true, false] {
        let mut s = landing_jump(&w);
        s.jump.trigger = pending;
        let (_, taken) = transition(&mut s, &w, Vec2::ZERO, DT_TICKS, false);
        assert!(taken, "pending {pending}");
        assert_eq!(s.state, if pending { RideState::Jump } else { RideState::Riding });
        assert_eq!((s.jump.take_off, crate::graph::signals::jump_signal(&s)), (pending, pending), "pending {pending}");
        if pending {
            let top = s.wingsuit.blend.as_ref().expect("riding → airborne_jump");
            assert_eq!(top.blend, RideBlend::TimeScale { time: 8.0 });
            assert!(matches!(top.old.side, OldSide::Carving));
            let land = top.old.blend.as_ref().expect("conduit_land");
            assert_eq!(land.blend, RideBlend::TimeScale { time: 15.0 }, "[State_Airborne, VeryClose]");
            assert!(matches!(&land.old.side, OldSide::Aerial(a) if a.jump));
        }
    }
    let mut s = landing_jump(&w);
    assert!(!crate::graph::signals::jump_signal(&s));
    s.air_jumped = true;
    assert!(crate::graph::signals::jump_signal(&s));
}

#[test]
fn state_riding_under_a_blend_curve_mixes_the_aerial_slaves_delta() {
    let w = world(plane(500.0, 0.0));
    let input = Input::default();
    let mut s = moving(&w, Vec3::ZERO, Vec3::Z, 0.3);
    (s.state, s.first_air_tick) = (RideState::Airborne, true);
    let mut aerial = s.clone();
    let air_dp = air(&mut aerial, &w, &input, DT_TICKS);
    let curve = BlendCurve { time: 8.0, curve: 0 };
    let mut riding = s.clone();
    wingsuit_flow::chain(&mut s, &w, RideBlend::Curve(curve));
    s.state = RideState::Riding;
    s.carving.traj_delta = Quat::from_rotation_y(0.05);
    let (a, b) = (Vec3::new(0.1, 0.0, 0.5), Vec3::new(-0.2, 0.05, 0.4));
    let (mut sa, mut sb) = (s.clone(), s.clone());
    let ma = wingsuit_flow::riding_chain(&mut sa, &w, &input, true, DT_TICKS, a).expect("mixed");
    let mb = wingsuit_flow::riding_chain(&mut sb, &w, &input, true, DT_TICKS, b).expect("mixed");
    let w_old = ssx_assets::anim_eval::curve_weight(DT_TICKS / curve.time, curve.curve);
    assert!(w_old > 0.01 && w_old < 1.0, "{w_old}");
    assert!(((ma.0 - mb.0) - (a - b) * (1.0 - w_old)).length() < 1e-6, "{ma:?} {mb:?}");
    assert!((ma.0 - a * (1.0 - w_old) - air_dp * w_old).length() < 1e-5, "{ma:?} {air_dp}");
    let j0 = joint_of(s.traj_orientation);
    let Some(OldSide::Aerial(slave)) = sa.wingsuit.blend.as_ref().map(|b| &b.old.side) else { panic!() };
    let (q_old, q_new) =
        (j0.conjugate() * joint_of(slave.alignment), j0.conjugate() * joint_of(carving_trajectory(&s)));
    let want = traj_of(j0 * crate::rootmotion::nlerp(q_old, q_new, 1.0 - w_old).normalize());
    assert!(ma.1.angle_between(want) < 1e-5, "{:?} {want:?}", ma.1);
    for k in 1..3 {
        assert!(wingsuit_flow::riding_chain(&mut sa, &w, &input, true, DT_TICKS, a).is_some(), "update {k}");
    }
    assert!(wingsuit_flow::riding_chain(&mut sa, &w, &input, true, DT_TICKS, a).is_none());
    assert!(sa.wingsuit.blend.is_none(), "released");
    wingsuit_flow::chain(&mut riding, &w, RideBlend::TimeScale { time: 15.0 });
    riding.state = RideState::Riding;
    assert!(wingsuit_flow::riding_chain(&mut riding, &w, &input, true, DT_TICKS, a).is_none());
    assert!(riding.wingsuit.blend.is_some(), "the slave still updates");
}

#[test]
fn the_cameras_air_signals_are_the_nodes_active_signals() {
    let w = world(plane(500.0, 0.0));
    let relay = |s: &RiderState| s.state_airborne || s.state_jump();
    let mut s = moving(&w, Vec3::ZERO, Vec3::Z, 0.3);
    assert!(!relay(&s), "state_riding");
    (s.state, s.first_air_tick, s.jump_ticks) = (RideState::Jump, true, 0.0);
    assert!(s.state_jump() && relay(&s), "state_airborne_jump before its SF_Jump's state_jump_airborne");
    wingsuit_flow::chain(&mut s, &w, RideBlend::TimeScale { time: 8.0 });
    s.state = RideState::Riding;
    wingsuit_flow::update_chain(&mut s, &w, &Input::default(), true, DT_TICKS);
    assert!(s.on_ground && relay(&s), "on the ground under the stale BLN_State_Airborne");
    let mut janked = moving(&w, Vec3::ZERO, Vec3::Z, 0.3);
    (janked.state, janked.janked.janked, janked.janked_in_air) = (RideState::Jump, true, true);
    assert!(!relay(&janked), "state_janked_in_air");
}

#[test]
fn a_jump_taken_in_a_landings_update_starts_in_state_jump_airborne() {
    let w = world(plane(500.0, 0.0));
    let mut s = landing_jump(&w);
    (s.jump.held, s.jump.on_ground_ticks) = (true, 100.0);
    step(&mut s, &w, &Input::default(), DT_TICKS);
    assert_eq!(s.state, RideState::Jump);
    assert!(s.jump.take_off && s.jump_airborne && s.state_airborne);
    assert!(s.close.is_very_close);
    let (_, taken) = transition(&mut s, &w, Vec2::ZERO, DT_TICKS, false);
    assert!(taken);
    assert_eq!(s.state, RideState::Riding);
    let mut s = moving(&w, Vec3::ZERO, Vec3::Z, 0.3);
    assert_eq!(s.state, RideState::Riding);
    (s.jump.held, s.jump.on_ground_ticks) = (true, 100.0);
    step(&mut s, &w, &Input::default(), DT_TICKS);
    assert_eq!(s.state, RideState::Jump);
    assert!(s.jump.take_off && !s.jump_airborne && !s.state_airborne);
}

fn airborne(w: &World, height: f32) -> RiderState {
    let mut s = moving(w, Vec3::ZERO, Vec3::Z, 0.3);
    s.traj.y += height;
    s.traj_cached = s.traj;
    spq(&mut s, w, DT_TICKS, None);
    (s.state, s.first_air_tick) = (RideState::Airborne, true);
    wingsuit_flow::enter_node(&mut s);
    s
}

#[test]
fn a_janked_rider_takes_the_air_nodes_list_in_order() {
    let w = world(plane(500.0, 0.0));
    let mut s = airborne(&w, 0.0);
    assert!(s.close.is_very_close && s.state_airborne);
    s.janked.janked = true;
    step(&mut s, &w, &Input::default(), DT_TICKS);
    assert_eq!(s.state, RideState::Riding, "conduit_land");
    assert!(!s.janked_in_air);
    assert_eq!((s.janked.anim_ticks, s.velocity), (DT_TICKS, Vec3::ZERO), "the janked sequence in state_riding");
    (s.jump.trigger, s.jump.allow) = (true, true);
    step(&mut s, &w, &Input::default(), DT_TICKS);
    assert_eq!(s.state, RideState::Riding);

    let mut a = airborne(&w, 10.0);
    assert!(!a.close.is_close);
    a.janked.janked = true;
    step(&mut a, &w, &Input::default(), DT_TICKS);
    assert!(a.janked_in_air && a.state == RideState::Airborne && !a.state_airborne);
    assert_eq!(a.janked.anim_ticks, DT_TICKS);
    a.close.is_very_close = true;
    a.state_airborne = true;
    step(&mut a, &w, &Input::default(), DT_TICKS);
    assert!(a.janked_in_air && a.state == RideState::Airborne);
    assert_eq!(a.janked.anim_ticks, 2.0 * DT_TICKS);

    let mut h = airborne(&w, 10.0);
    (h.janked.janked, h.heli.helicopter_interaction) = (true, true);
    transition(&mut h, &w, Vec2::ZERO, DT_TICKS, true);
    assert!(h.heli_trick.is_some() && !h.janked_in_air);
}

#[test]
fn the_heli_tricks_end_window_is_due_in_sequence_ticks() {
    let w = world(plane(500.0, 0.0));
    let heli = |ticks: f32, rate: f32, height: f32| {
        let mut s = airborne(&w, height);
        s.heli_trick = Some(heli_trick::HeliTrick { ticks });
        s.heli.anim_time_scale = rate;
        s
    };
    assert_eq!(heli_trick::window_due(heli_trick::END_WINDOW_TICKS, 43.227), 45.0 - 43.227);
    let mut slow = heli(43.227, 0.8556, 10.0);
    step(&mut slow, &w, &Input::default(), DT_TICKS);
    assert!(slow.heli_trick.is_none() && slow.state == RideState::Airborne);
    let mut fast = heli(42.9, 1.2, 10.0);
    step(&mut fast, &w, &Input::default(), DT_TICKS);
    assert_eq!(fast.heli_trick.map(|h| h.ticks), Some(42.9 + DT_TICKS * 1.2));
    step(&mut fast, &w, &Input::default(), DT_TICKS);
    assert!(fast.heli_trick.is_none());
}

#[test]
fn the_heli_tricks_end_window_goes_on_with_the_air_nodes_list() {
    let w = world(plane(500.0, 0.0));
    let mut s = airborne(&w, 0.0);
    s.heli_trick = Some(heli_trick::HeliTrick { ticks: 44.0 });
    assert!(s.close.is_very_close);
    step(&mut s, &w, &Input::default(), DT_TICKS);
    assert!(s.heli_trick.is_none() && s.state == RideState::Riding, "conduit_land in the window's update");

    let mut j = airborne(&w, 10.0);
    j.heli_trick = Some(heli_trick::HeliTrick { ticks: 40.0 });
    j.janked.janked = true;
    step(&mut j, &w, &Input::default(), DT_TICKS);
    assert!(j.heli_trick.is_some() && !j.janked_in_air, "the trick node has no janked transition");
    j.heli_trick = Some(heli_trick::HeliTrick { ticks: 44.0 });
    step(&mut j, &w, &Input::default(), DT_TICKS);
    assert!(j.heli_trick.is_none() && j.janked_in_air && j.state == RideState::Airborne);
    assert_eq!(j.janked.anim_ticks, 1.0, "the janked sequence over the update's rest");
}
