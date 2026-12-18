use ssx_assets::anim_eval::curve_weight;

use super::cam3p::{AVALANCHE_STRENGTH, REVERSE_Y_OFFSET, avalanche_terms, determine_carving_weight};
use super::flow::{Blend, Node, Signals, choose};
use super::*;

const TARGET: Vec3 = Vec3::new(100.0, 50.0, -20.0);
const DISC: CameraPresets = CameraPresets::DISC;

fn inputs() -> Inputs {
    Inputs {
        target_pos: TARGET,
        target_up: Vec3::Y,
        velocity: Vec3::new(0.4, -0.1, 0.0),
        speed: 25.0,
        ground_normal: Vec3::Y,
        lean: 0.0,
        airborne: false,
        wipeout: false,
        boosting: false,
        grinding: false,
        dead: false,
        track_finished: false,
        aggregate_mass: 0.0,
        bailed_by_avalanche: false,
        alive: true,
        heli_position: Vec3::ZERO,
        heli_interact: false,
        heli_time: 0.0,
        back_press: false,
        tutorial: TutorialInputs::defaults(Quat::IDENTITY, &DISC),
        presets: DISC,
        qol: Default::default(),
    }
}

#[test]
fn avalanche_terms_follow_the_aggregate_mass() {
    let (mut g, mut s) = (GraphState::default(), shared());
    let (mut pitch, mut added) = (0.0, 0.0);
    for _ in 0..600 {
        (pitch, added) = avalanche_terms(&mut g, &mut s, &DISC, 8.0, AVALANCHE_STRENGTH, 2.0);
    }
    assert!((s.avalanche_intensity - 1.0).abs() < 1e-4);
    assert!((added - 9.0).abs() < 1e-2 && (pitch + 0.5).abs() < 1e-3, "{added} {pitch}");
    avalanche_terms(&mut g, &mut s, &DISC, 0.0, AVALANCHE_STRENGTH, 2.0);
    assert!(s.avalanche_intensity >= 0.99 - 1e-4, "the decay keeps 99 %");
}

#[test]
fn reverse_camera_is_ahead_and_looks_back() {
    let mut s = shared();
    s.hinge = TARGET + Vec3::new(-60.0, 10.0, 0.0);
    let c = step_reverse(&mut s, &inputs());
    assert!((c.position - c.interest).length() - DISC.reverse_distance < 1e-3);
    assert!(c.position.x > TARGET.x + 30.0, "ahead: {:?}", c.position);
    let fwd = c.rotation * Vec3::X;
    assert!(fwd.dot((c.interest - c.position).normalize()) > 0.999);
    assert_eq!(s.y_offset, REVERSE_Y_OFFSET);
}

#[test]
fn reverse_flow_takes_ground_then_death() {
    let alive = signals(false, false, false, false);
    let dead = Signals { dead: true, ..alive };
    assert_eq!(edge(Node::ReverseConduit, &alive), Some((Node::ReverseGround, Blend::Cut)));
    assert_eq!(edge(Node::ReverseGround, &alive), None);
    assert_eq!(edge(Node::ReverseGround, &dead), Some((Node::ReverseDeath, Blend::Default)));
    assert_eq!(edge(Node::ReverseDeath, &alive), None);
}

fn edge(node: Node, g: &Signals) -> Option<(Node, Blend)> {
    choose(node, g).map(|t| (t.to, t.blend))
}

fn shared() -> Shared {
    Shared::new(TARGET + Vec3::new(-12.0, 4.0, 0.0), &DISC)
}

#[test]
fn the_smooth_close_camera_switch_steadies_the_15p_graph_and_starts_on_its_input() {
    let off = inputs();
    let on = Inputs { qol: ssx_assets::port_options::Qol { smooth_close_camera: true, ..Default::default() }, ..off };
    let run =
        |i: &Inputs, g: &mut GraphState, s: &Shared| step_15p(Variant15::Ground, g, &mut s.clone(), i, Vec3::ZERO, 2.0);
    let s = shared();
    let mut stale = GraphState::default();
    stale.close_offset.step(Vec3::splat(300.0), 0.4, 0.25, false, 2.0);
    stale.close_aim.step(Vec3::splat(-300.0), 0.4, 0.4, false, 2.0);
    let plain = run(&off, &mut GraphState::default(), &s);
    assert_eq!(run(&off, &mut stale, &s), plain, "off: the filters are not read");
    let first = run(&on, &mut GraphState::default(), &s);
    assert!(first.position.distance(plain.position) < 1e-4, "on: the first update is the graph's pose");
    assert!((first.rotation.dot(plain.rotation).abs() - 1.0).abs() < 1e-5);
    let (mut g_on, mut g_off, mut s_on, mut s_off) = (GraphState::default(), GraphState::default(), s, s);
    let (mut a, mut b) = (plain, plain);
    for _ in 0..60 {
        a = step_15p(Variant15::Ground, &mut g_on, &mut s_on, &on, Vec3::ZERO, 2.0);
        b = step_15p(Variant15::Ground, &mut g_off, &mut s_off, &off, Vec3::ZERO, 2.0);
    }
    assert!(a.position.distance(b.position) < 1e-3, "at rest the graph's pose: {a:?} {b:?}");
    let moved = |i: &Inputs| Inputs { target_pos: i.target_pos + Vec3::X * 4.0, ..*i };
    let rest = b.position;
    let a = step_15p(Variant15::Ground, &mut g_on, &mut s_on, &moved(&on), Vec3::ZERO, 2.0);
    let b = step_15p(Variant15::Ground, &mut g_off, &mut s_off, &moved(&off), Vec3::ZERO, 2.0);
    let d = b.position - rest - Vec3::X * 4.0;
    let want = b.position - d * (1.0 - 0.64 * 0.4375);
    assert!(d.length() > 0.1 && a.position.distance(want) < 1e-3, "{d} {:?} {want}", a.position);
}

#[test]
fn the_smooth_close_camera_hinge_stands_8_m_behind_on_the_ground() {
    let mut i = inputs();
    i.velocity = Vec3::ZERO;
    i.presets.p15_hinge = 8.0;
    let mut s = shared();
    step_15p(Variant15::Ground, &mut GraphState::default(), &mut s, &i, Vec3::ZERO, 2.0);
    assert!((s.hinge.distance(TARGET) - 8.0).abs() < 1e-3, "{}", s.hinge.distance(TARGET));
}

#[test]
fn carving_weight_follows_the_kernel() {
    assert_eq!(determine_carving_weight(0.5, 0.0, 0.8, false, false, true), 0.4);
    assert_eq!(determine_carving_weight(0.5, 0.0, 0.8, true, false, true), 1.0);
    assert_eq!(determine_carving_weight(-0.3, 0.0, 0.8, false, false, true), 0.0);
    assert_eq!(determine_carving_weight(3.0, 0.0, 0.8, false, false, true), 1.0);
    assert_eq!(determine_carving_weight(0.5, 0.1, 0.8, true, false, true), 0.0);
    assert_eq!(determine_carving_weight(0.5, 0.0, 0.8, true, true, true), 0.0);
    assert_eq!(determine_carving_weight(0.5, 0.0, 0.8, true, false, false), 0.0);
}

fn signals(in_air: bool, grinding: bool, wipeout: bool, dead: bool) -> Signals {
    Signals { in_air, grinding, wipeout, dead, heli_active: false, local_enabled: false }
}

#[test]
fn cam15p_flow_follows_the_lists() {
    use Blend::{Cut, Default};
    let none = signals(false, false, false, false);
    let heli = Signals { heli_active: true, ..signals(true, false, false, false) };
    assert_eq!(edge(Node::P15Conduit, &none), Some((Node::P15Ground, Cut)));
    assert_eq!(edge(Node::P15Conduit, &signals(true, false, false, false)), Some((Node::P15Airborne, Cut)));
    assert_eq!(edge(Node::P15Conduit, &signals(false, true, false, false)), Some((Node::P15Rails, Cut)));
    assert_eq!(edge(Node::P15Conduit, &signals(false, false, true, false)), Some((Node::P15Wipeout, Cut)));
    assert_eq!(edge(Node::P15Conduit, &heli), Some((Node::P15Heli, Default)));
    assert_eq!(edge(Node::P15Conduit, &signals(true, true, false, true)), Some((Node::P15Death, Cut)));
    assert_eq!(edge(Node::P15Airborne, &heli), Some((Node::P15Conduit, Default)));
    assert_eq!(edge(Node::P15Airborne, &none), Some((Node::P15Conduit, Cut)));
    assert_eq!(edge(Node::P15Heli, &heli), None);
    assert_eq!(edge(Node::P15Heli, &signals(true, false, false, false)), Some((Node::P15Conduit, Default)));
    assert_eq!(edge(Node::P15Ground, &none), None);
    assert_eq!(edge(Node::P15Ground, &signals(true, false, false, false)), Some((Node::P15Conduit, Cut)));
    assert_eq!(edge(Node::P15Rails, &none), Some((Node::P15Conduit, Cut)));
    assert_eq!(edge(Node::P15Wipeout, &none), Some((Node::P15Conduit, Cut)));
    assert_eq!(edge(Node::P15Death, &none), Some((Node::P15Conduit, Cut)));
    let mut i = inputs();
    (i.heli_interact, i.heli_time) = (true, 15.0);
    assert!(!Signals::of(&shared(), &i).heli_active, "the window is open: 15 ticks before the meeting");
    i.heli_time = -59.0;
    assert!(Signals::of(&shared(), &i).heli_active);
}

#[test]
fn cam15p_graph_frames_the_lookahead() {
    let mut i = inputs();
    i.velocity = Vec3::ZERO;
    let mut s = shared();
    let c = step_15p(Variant15::Air, &mut GraphState::default(), &mut s, &i, Vec3::ZERO, 2.0);
    let a = TARGET + Vec3::Y * 0.6;
    assert_eq!(s.y_offset, 0.6);
    assert!((s.hinge.distance(TARGET) - 8.0).abs() < 1e-3, "the air hinge 8 m behind the pivot");
    assert!((c.interest.distance(a) - 50.0).abs() < 1e-2, "the lookahead 50 m ahead");
    let d = c.position.distance(a);
    assert!(d > 5.0 && d < 7.0, "≈ 5.75 m from the interest at the resting FOV: {d}");
    assert!(c.position.y > a.y, "the pitch offset lifts the camera");
    let (mut s1, mut s2) = (shared(), shared());
    i.heli_position = TARGET + Vec3::new(5.0, 3.0, 0.0);
    let l = step_15p(Variant15::Heli, &mut GraphState::default(), &mut s1, &i, TARGET + Vec3::Z * 10.0, 2.0);
    let r = step_15p(Variant15::Heli, &mut GraphState::default(), &mut s2, &i, TARGET - Vec3::Z * 10.0, 2.0);
    let ang = |c: &Channels| (c.position - a).with_y(0.0).normalize();
    let apart = ang(&l).angle_between(ang(&r));
    assert!(apart > 1.98 && apart < 2.4, "the two sides about 2 × 0.99 rad apart: {apart}");
}

#[test]
fn far_flow_and_its_handycam_tag() {
    use Blend::Cut;
    let none = signals(false, false, false, false);
    assert_eq!(edge(Node::FarConduit, &none), Some((Node::FarGround, Cut)));
    assert_eq!(edge(Node::FarConduit, &signals(true, false, false, false)), Some((Node::FarAirborne, Cut)));
    assert_eq!(edge(Node::FarConduit, &signals(true, false, true, false)), Some((Node::FarGround, Cut)));
    assert_eq!(edge(Node::FarConduit, &signals(false, false, false, true)), Some((Node::FarDeath, Cut)));
    assert_eq!(edge(Node::FarAirborne, &none), Some((Node::FarConduit, Cut)));
    assert_eq!(edge(Node::FarGround, &signals(true, false, false, false)), Some((Node::FarAirborne, Cut)));
    let (mut s, i, rig) = (shared(), inputs(), rig());
    s.in_air = false;
    let mut flow = Flow::far();
    flow.update(&mut s, &i, &rig, 2.0);
    assert_eq!(flow.current.node, Node::FarGround);
    flow.monitor(&mut s, &DISC);
    assert!(!s.handycam && s.transition_speed_set == 0.3);
    let mut air = i;
    air.airborne = true;
    flow.update(&mut s, &air, &rig, 2.0);
    flow.monitor(&mut s, &DISC);
    flow.update(&mut s, &air, &rig, 2.0);
    flow.monitor(&mut s, &DISC);
    assert_eq!(flow.current.node, Node::FarAirborne);
    assert!(s.handycam, "ResetOnLeave");
}

#[test]
fn far_graph_is_the_normal_graph_farther_out() {
    let i = inputs();
    let (mut sn, mut sf) = (shared(), shared());
    let n = step(Variant::Ground, &mut GraphState::default(), &mut sn, &i, 2.0);
    let f = step(Variant::FarGround, &mut GraphState::default(), &mut sf, &i, 2.0);
    assert_eq!((sn.y_offset, sf.y_offset), (0.8, 1.4));
    assert!(f.position.distance(f.interest) > n.position.distance(n.interest) + 2.5);
}

#[test]
fn hinge_reset_takes_the_reset_point() {
    let i = inputs();
    let mut s = shared();
    s.hinge_reset = TARGET + Vec3::new(0.0, 2000.0, -100.0);
    s.force_hinge_reset = true;
    step(Variant::Air, &mut GraphState::default(), &mut s, &i, 2.0);
    assert!(!s.force_hinge_reset);
    let d = (TARGET - s.hinge).normalize();
    assert!((d.y + HINGE_ANGLE.cos()).abs() < 1e-3 && d.z > 0.0, "from above and behind: {d}");
}

#[test]
fn transitions_follow_the_lists() {
    use Blend::{Cut, Default};
    let none = signals(false, false, false, false);
    assert_eq!(edge(Node::Conduit, &none), Some((Node::Ground, Cut)));
    assert_eq!(edge(Node::Conduit, &signals(true, false, false, false)), Some((Node::Airborne, Cut)));
    assert_eq!(edge(Node::Conduit, &signals(false, true, false, false)), Some((Node::Grind, Default)));
    assert_eq!(edge(Node::Conduit, &signals(true, true, false, false)), Some((Node::Ground, Cut)));
    assert_eq!(edge(Node::Conduit, &signals(false, true, false, true)), Some((Node::Grind, Default)));
    assert_eq!(edge(Node::Conduit, &signals(true, false, false, true)), Some((Node::Airborne, Cut)));
    assert_eq!(edge(Node::Ground, &none), None);
    assert_eq!(edge(Node::Ground, &signals(false, true, false, false)), Some((Node::Conduit, Default)));
    assert_eq!(edge(Node::Ground, &signals(true, false, false, false)), Some((Node::Conduit, Default)));
    assert_eq!(edge(Node::Ground, &signals(true, true, false, false)), None);
    assert_eq!(edge(Node::Ground, &signals(false, false, true, true)), Some((Node::Death, Cut)));
    assert_eq!(edge(Node::Airborne, &signals(true, false, false, true)), Some((Node::Death, Cut)));
    assert_eq!(edge(Node::Airborne, &signals(true, false, false, false)), None);
    assert_eq!(edge(Node::Airborne, &none), Some((Node::Conduit, Cut)));
    assert_eq!(edge(Node::Grind, &signals(false, true, false, false)), None);
    assert_eq!(edge(Node::Grind, &signals(false, true, false, true)), Some((Node::Death, Default)));
    assert_eq!(edge(Node::Grind, &none), Some((Node::Conduit, Default)));
    assert_eq!(edge(Node::Death, &signals(false, false, false, true)), None);
    assert_eq!(edge(Node::Death, &none), Some((Node::Conduit, Cut)));
}

fn rig() -> Channels {
    Channels {
        position: Vec3::new(90.0, 54.0, -20.0),
        rotation: Quat::from_rotation_z(-0.2),
        interest: TARGET,
        fov_deg: 97.0,
    }
}

#[test]
fn death_enters_and_leaves_through_the_conduit() {
    let (mut s, mut i, rig) = (shared(), inputs(), rig());
    let mut flow = Flow::default();
    flow.update(&mut s, &i, &rig, 0.0);
    assert_eq!(flow.current.node, Node::Airborne, "BLN_InAir starts at its default, true");
    assert!(!s.in_air, "the air graph's [75] wrote it");
    flow.update(&mut s, &i, &rig, 2.0);
    assert_eq!((flow.current.node, flow.current.depth()), (Node::Ground, 0));
    i.dead = true;
    let (fov, y) = (s.fov, s.y_offset);
    for target in [TARGET, TARGET - Vec3::Y * 30.0] {
        i.target_pos = target;
        let out = flow.update(&mut s, &i, &rig, 2.0);
        assert_eq!((flow.current.node, flow.current.depth()), (Node::Death, 0));
        assert_eq!(out, Channels { fov_deg: s.fov_base, ..rig }, "the camera stops following");
        assert!(s.up.distance(target.normalize()) < 1e-6, "[2], [4]: the up is the target's direction");
        assert_eq!((s.fov, s.y_offset, s.in_air), (fov, y, false));
    }
    i.dead = false;
    flow.update(&mut s, &i, &rig, 2.0);
    assert_eq!((flow.current.node, flow.current.depth()), (Node::Ground, 0));
    i.airborne = true;
    flow.update(&mut s, &i, &rig, 2.0);
    assert!(s.in_air);
    flow.update(&mut s, &i, &rig, 2.0);
    assert_eq!((flow.current.node, flow.current.depth()), (Node::Airborne, 0));
    i.dead = true;
    flow.update(&mut s, &i, &rig, 2.0);
    assert_eq!(flow.current.node, Node::Death);
    i.dead = false;
    flow.update(&mut s, &i, &rig, 2.0);
    assert_eq!(flow.current.node, Node::Airborne, "the death graph held BLN_InAir true");
}

#[test]
fn grind_fades_in_through_the_conduit() {
    let (mut s, mut i, rig) = (shared(), inputs(), rig());
    let mut flow = Flow::default();
    s.in_air = false;
    flow.update(&mut s, &i, &rig, 2.0);
    assert_eq!(flow.current.node, Node::Ground);
    i.grinding = true;
    let mut depths = Vec::new();
    for _ in 0..4 {
        flow.update(&mut s, &i, &rig, 2.0);
        assert_eq!(flow.current.node, Node::Grind);
        depths.push(flow.current.depth());
    }
    assert_eq!(depths, [2, 2, 2, 0]);
    let w: Vec<f32> = [0.25_f32, 0.5, 0.75].iter().map(|&t| curve_weight(t, 0)).collect();
    for (w, t) in w.iter().zip([0.25_f32, 0.5, 0.75]) {
        assert!((w - (t * std::f32::consts::FRAC_PI_2).cos()).abs() < 1e-6);
    }
    i.grinding = false;
    flow.update(&mut s, &i, &rig, 2.0);
    assert_eq!((flow.current.node, flow.current.depth()), (Node::Ground, 0));
}

#[test]
fn grind_graph_is_the_ground_graph_closer_and_lower() {
    let i = inputs();
    let (mut sg, mut sr) = (shared(), shared());
    let g = step(Variant::Ground, &mut GraphState::default(), &mut sg, &i, 2.0);
    let r = step(Variant::Grind, &mut GraphState::default(), &mut sr, &i, 2.0);
    assert_eq!((sg.y_offset, sr.y_offset), (0.8, 0.25));
    assert!((g.interest - r.interest - sg.up * 0.55).length() < 1e-4);
    assert!(r.position.distance(r.interest) < g.position.distance(g.interest) - 1.0);
    assert!((r.rotation * Vec3::X).y < (g.rotation * Vec3::X).y);
    assert_eq!((sg.fov, sr.fov), (g.fov_deg, r.fov_deg));
}

#[test]
fn tags_set_the_offset_the_trigger_and_meta_blending() {
    let (mut s, mut i, rig) = (shared(), inputs(), rig());
    let mut flow = Flow::default();
    s.in_air = false;
    flow.update(&mut s, &i, &rig, 2.0);
    assert_eq!(s.y_offset, 0.8, "the ground graph read the offset before the monitor");
    flow.monitor(&mut s, &DISC);
    assert!(s.transition_triggered && s.transition_speed_set == 0.1 && s.player_offset_y == 0.3);
    (s.transition_triggered, s.transition_speed_set) = (false, 0.28);
    flow.update(&mut s, &i, &rig, 2.0);
    assert_eq!(s.y_offset, 0.3, "the node's second update reads the tag's value");
    flow.monitor(&mut s, &DISC);
    assert_eq!(s.player_offset_y, 0.8, "the window left: ResetOnLeave");
    assert_eq!(s.transition_speed_set, 0.300_7, "the released conduit's set exited: ResetOnLeave");
    i.dead = true;
    flow.update(&mut s, &i, &rig, 2.0);
    flow.monitor(&mut s, &DISC);
    assert!(!s.enable_meta_blending && s.transition_speed_set == 0.8 && s.transition_triggered);
    i.dead = false;
    for _ in 0..3 {
        flow.update(&mut s, &i, &rig, 2.0);
        flow.monitor(&mut s, &DISC);
    }
    assert_eq!(flow.current.node, Node::Ground);
    assert!(!s.enable_meta_blending, "no ResetOnLeave: off until a rewind restores the camera's state");
}

#[test]
fn stateless_filters_follow_at_their_speed() {
    assert_eq!(stateless_lowpass(0.1, 0.01, 0.7, 0.9, true, 2.0), (0.1, 0.1));
    let (f, d) = stateless_lowpass(1.0, 1.0, 0.2, 0.4, false, 2.0);
    assert!((f - 0.4).abs() < 1e-6 && (d - 1.0).abs() < 1e-6, "the second stage reads the old desired");
    let (p, r) = (Vec3::new(3.0, 2.0, 1.0), Vec3::new(1.0, 0.0, 0.0));
    let (out, o, d) = position_offset_filter(p, r, 1.0, Vec3::ZERO, Vec3::ZERO, false, 2.0);
    assert!(out.distance(p) < 1e-6 && o.distance(p - r) < 1e-6 && d.distance(p - r) < 1e-6);
    let held = position_offset_filter(p, r, 0.0, Vec3::X, Vec3::Y, false, 2.0);
    assert_eq!(held, (r + Vec3::X, Vec3::X, Vec3::Y));
}

#[test]
fn blend_moves_new_towards_old() {
    let new = rig();
    let old =
        Channels { position: Vec3::ZERO, rotation: -Quat::from_rotation_y(1.0), interest: Vec3::X, fov_deg: 90.0 };
    let b = blend(&new, &old, 0.0);
    assert!(b.position == new.position && b.rotation.angle_between(new.rotation) < 1e-5);
    let b = blend(&new, &old, 1.0);
    assert!(b.position == old.position && b.rotation.angle_between(old.rotation) < 1e-5);
    let b = blend(&new, &old, 0.5);
    assert!(b.position.distance(new.position * 0.5) < 1e-5 && (b.fov_deg - 93.5).abs() < 1e-5);
    let half = new.rotation.angle_between(old.rotation) * 0.5;
    assert!((b.rotation.angle_between(new.rotation) - half).abs() < 1e-3);
}

#[test]
fn tutorial_flow_takes_world_or_local() {
    let world = signals(true, false, false, false);
    let local = Signals { local_enabled: true, ..world };
    assert_eq!(edge(Node::TutConduit, &world), Some((Node::TutWorld, Blend::Cut)));
    assert_eq!(edge(Node::TutConduit, &local), Some((Node::TutLocal, Blend::Cut)));
    assert_eq!(edge(Node::TutWorld, &world), None);
    assert_eq!(edge(Node::TutWorld, &local), Some((Node::TutConduit, Blend::Cut)));
    assert_eq!(edge(Node::TutLocal, &world), Some((Node::TutConduit, Blend::Cut)));
    assert_eq!(edge(Node::TutConduit, &signals(true, false, false, true)), None);
}

#[test]
fn tutorial_takes_set_the_transition_signal_and_speeds() {
    let mut i = inputs();
    let mut s = shared();
    let mut flow = Flow::tutorial();
    flow.update(&mut s, &i, &rig(), 2.0);
    assert_eq!(flow.current.node, Node::TutWorld);
    assert!(s.transition_occurred, "set by the take into the world node");
    flow.monitor(&mut s, &DISC);
    assert!(s.transition_triggered && s.transition_speed_set == 0.1);
    s.transition_occurred = false;
    i.tutorial.values.local_enabled = true;
    flow.update(&mut s, &i, &rig(), 2.0);
    assert_eq!(flow.current.node, Node::TutLocal);
    assert!(s.transition_occurred, "the world node's exit cleared it, the local node's take set it again");
    flow.monitor(&mut s, &DISC);
    assert!(s.transition_speed_set == 0.01);
    s.transition_occurred = true;
    i.tutorial.values.local_enabled = false;
    flow.update(&mut s, &i, &rig(), 2.0);
    assert_eq!(flow.current.node, Node::TutWorld);
    s.transition_occurred = true;
    i.dead = true;
    i.tutorial.values.local_enabled = true;
    flow.update(&mut s, &i, &rig(), 2.0);
    assert_eq!(flow.current.node, Node::TutConduit);
    assert!(!s.transition_occurred, "the exit to the conduit clears it");
}

#[test]
fn a_flows_exit_clears_its_nodes_signal_once_and_stops_its_takes() {
    let mut i = inputs();
    let mut s = shared();
    let mut flow = Flow::tutorial();
    flow.update(&mut s, &i, &rig(), 2.0);
    assert!(flow.current.node == Node::TutWorld && s.transition_occurred);
    flow.exit(&mut s);
    assert!(!s.transition_occurred, "the world node's active signal cleared");
    s.transition_occurred = true;
    flow.exit(&mut s);
    assert!(s.transition_occurred, "a second exit does nothing");
    i.tutorial.values.local_enabled = true;
    flow.update(&mut s, &i, &rig(), 0.0);
    assert_eq!(flow.current.node, Node::TutWorld, "no take after the exit");
}

#[test]
fn the_skydive_world_camera_holds_the_launch_pan() {
    let mut i = inputs();
    (i.tutorial.values.fixed_pan, i.tutorial.auto_upright, i.tutorial.values.world_pitch) = (true, true, -0.2);
    i.tutorial.jump_launch_velocity = Vec3::new(5.0, 0.0, 0.0);
    let mut f = super::tutorial::TutorialFilters::default();
    let mut s = shared();
    s.transition_occurred = true;
    let out = super::tutorial::step_world(&mut f, &mut s, &i, &rig(), 2.0);
    let q = Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2) * Quat::from_rotation_z(-0.2);
    assert!(out.rotation.angle_between(q) < 1e-4, "{:?}", out.rotation);
    assert!(out.position.distance(TARGET + q * Vec3::new(-7.0, 0.0, 0.0)) < 1e-4, "{:?}", out.position);
    assert_eq!((out.fov_deg, s.fov, s.camera_pos), (DISC.fov_tutorial, DISC.fov_tutorial, out.position));
    assert_eq!(s.tutorial.jump_launch_velocity, Vec3::new(0.0, 0.0, 99_999.0), "held while auto-uprighting");
    assert!((s.tutorial.world_pan + std::f32::consts::FRAC_PI_2).abs() < 1e-5);
    assert_eq!((s.carving_trigger, s.carving_weight), (1.0, 0.0));
    let r = i.tutorial.random_offset;
    assert_eq!(s.tutorial.sway_offset, r * Vec3::new(0.4, 0.7, 0.4));
    assert_eq!(s.tutorial.jitter_offset, r * Vec3::new(0.05, 0.12, 0.05));
    assert_eq!((s.tutorial.sway_delay_remaining, s.tutorial.jitter_delay_remaining), (80.0, 2.0));
    s.transition_occurred = false;
    i.tutorial.values.fixed_pan = false;
    let before = s.tutorial.world_pan;
    super::tutorial::step_world(&mut f, &mut s, &i, &rig(), 2.0);
    assert!((s.tutorial.world_pan - (before + 2.0 * 0.002)).abs() < 1e-6);
    assert_eq!(s.tutorial.sway_delay_remaining, 78.0);
    i.tutorial.auto_upright = false;
    super::tutorial::step_world(&mut f, &mut s, &i, &rig(), 2.0);
    assert_eq!(s.tutorial.jump_launch_velocity, Vec3::new(5.0, 0.0, 0.0));
}

#[test]
fn the_skydive_local_camera_looks_down_the_target_frame() {
    let mut i = inputs();
    for turn in [Quat::IDENTITY, Quat::from_rotation_y(0.7) * Quat::from_rotation_x(0.3)] {
        i.tutorial.target_rotation = turn;
        let mut s = shared();
        let out = super::tutorial::step_local(&mut Default::default(), &mut s, &i, &rig(), 2.0);
        let above = TARGET + turn * Vec3::new(0.0, 7.0, 0.0);
        assert!(out.position.distance(above) < 1e-3, "{turn:?}: {:?} vs {above:?}", out.position);
        assert!((out.rotation * Vec3::X).distance(turn * Vec3::NEG_Y) < 1e-3);
        assert_eq!((s.carving_trigger, s.carving_weight, out.fov_deg), (0.0, 0.05, DISC.fov_tutorial));
    }
}

#[test]
fn the_tutorial_node_turns_meta_blending_off_while_it_is_active() {
    let mut s = shared();
    let mut flow = Flow::default();
    let mut tags = CameraNodeTags::entered(&[]);
    tags.take(TUTORIAL_NODE_TAGS, &mut std::mem::replace(&mut flow, Flow::tutorial()));
    tags.update(2.0);
    assert!(s.enable_meta_blending, "the take's execution before the monitor");
    tags.monitor(&mut flow, &mut s, &DISC);
    assert!(!s.enable_meta_blending);
    for _ in 0..200 {
        tags.update(2.0);
        tags.monitor(&mut flow, &mut s, &DISC);
    }
    assert!(!s.enable_meta_blending, "AlwaysActive");
    tags.take(TUTORIAL_NODE_TAGS, &mut std::mem::replace(&mut flow, Flow::tutorial()));
    tags.update(2.0);
    tags.monitor(&mut flow, &mut s, &DISC);
    assert!(!s.enable_meta_blending, "the left set's exit before the new set's enter");
    tags.take(NORMAL_NODE_TAGS, &mut std::mem::take(&mut flow));
    tags.update(2.0);
    tags.monitor(&mut flow, &mut s, &DISC);
    assert!(s.enable_meta_blending && s.handycam, "ResetOnLeave: the asset defaults");
}

#[test]
fn a_camera_take_exits_the_left_flows_tags() {
    let (mut s, i, rig) = (shared(), inputs(), rig());
    s.in_air = false;
    let mut flow = Flow::far();
    let mut tags = CameraNodeTags::entered(&[]);
    flow.update(&mut s, &i, &rig, 2.0);
    tags.update(2.0);
    tags.monitor(&mut flow, &mut s, &DISC);
    assert_eq!(flow.current.node, Node::FarGround);
    assert!(!s.handycam);
    tags.take(TUTORIAL_NODE_TAGS, &mut std::mem::replace(&mut flow, Flow::tutorial()));
    flow.update(&mut s, &i, &rig, 2.0);
    tags.update(2.0);
    tags.monitor(&mut flow, &mut s, &DISC);
    assert!(s.handycam && !s.enable_meta_blending);
}

#[test]
fn clamp_float_takes_its_bounds_in_either_order() {
    assert_eq!(clamp_float(13.0, 10.4, 99_999.0), 13.0);
    assert_eq!(clamp_float(24.0, 99_999.0, 10.4), 24.0);
    assert_eq!(clamp_float(5.0, 99_999.0, 10.4), 10.4);
    assert_eq!(clamp_float(2.0e5, 10.4, 99_999.0), 99_999.0);
}

#[test]
fn the_hinge_rope_is_the_preset_long() {
    let i = inputs();
    let ground_a0 = TARGET + Vec3::Y * 0.3;
    for (v, a0) in [(Variant::FarGround, ground_a0), (Variant::FarAir, TARGET), (Variant::Ground, ground_a0)] {
        for preset in [13.0, 24.0] {
            let mut s = shared();
            s.hinge_distance = preset;
            step(v, &mut GraphState::default(), &mut s, &i, 2.0);
            let length = s.hinge.distance(a0);
            assert!((length - preset).abs() < 1e-3, "{v:?} {preset}: {length}");
        }
    }
    let mut s = shared();
    s.hinge_distance = 5.0;
    step(Variant::FarGround, &mut GraphState::default(), &mut s, &i, 2.0);
    let length = s.hinge.distance(ground_a0);
    assert!((length - (0.5 + DISC.distance_far)).abs() < 1e-3, "{length}");
}

#[test]
fn the_far_node_writes_its_hinge_preset_after_its_first_execution() {
    let mut s = shared();
    let mut flow = Flow::default();
    let mut tags = CameraNodeTags::entered(NORMAL_NODE_TAGS);
    tags.update(2.0);
    tags.monitor(&mut flow, &mut s, &DISC);
    assert_eq!(s.hinge_distance, 13.0);
    tags.take(FAR_NODE_TAGS, &mut std::mem::replace(&mut flow, Flow::far()));
    tags.update(2.0);
    assert_eq!(s.hinge_distance, 13.0, "the far node's first execution");
    tags.monitor(&mut flow, &mut s, &DISC);
    assert_eq!(s.hinge_distance, 24.0);
    for _ in 0..100 {
        tags.update(2.0);
        tags.monitor(&mut flow, &mut s, &DISC);
    }
    assert_eq!(s.hinge_distance, 24.0, "Duration 1 without ResetOnLeave: kept");
    tags.take(P15_NODE_TAGS, &mut std::mem::replace(&mut flow, Flow::cam15p()));
    tags.update(2.0);
    assert_eq!(s.hinge_distance, 24.0, "the next node's first execution");
    tags.monitor(&mut flow, &mut s, &DISC);
    assert_eq!(s.hinge_distance, 13.0);
}

#[test]
fn transition_tags_are_the_taken_transitions() {
    for g in [signals(false, true, false, false), signals(true, false, false, false)] {
        let t = choose(Node::Ground, &g).expect("a take");
        assert_eq!((t.to, t.tags.len()), (Node::Conduit, 0));
    }
    let t = choose(Node::Ground, &signals(false, false, false, true)).expect("a take");
    assert_eq!((t.to, t.tags.len()), (Node::Death, 2));
    let t = choose(Node::Airborne, &signals(false, false, false, false)).expect("a take");
    assert_eq!((t.to, t.tags.len()), (Node::Conduit, 2));
}
