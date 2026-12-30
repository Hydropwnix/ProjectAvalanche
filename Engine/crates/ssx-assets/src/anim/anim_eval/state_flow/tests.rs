use ssx_formats::ant::Guid;
use ssx_formats::ant_anim::{Animation, AnimationInfo, Dof, DofType, RawAnimation};
use ssx_formats::crsf::{NodeKind, SceneGraph, SceneNode};

use super::*;
use crate::anim_clip::ClipData;
use crate::anim_graph::{
    BranchWindow, DofCurves, DofSetCurve, GameTag, GameTagValue, SeqAnim, Signal, SignalKind, Transition,
};
use crate::anim_pose::PoseRig;
use crate::character::Srt;
use crate::rig_anim::bind_clip;
use crate::tags::TagWindow;

const DT: f32 = 2.0;
const JOINTS: [&str; 2] = ["Hips", "Spine"];

struct World {
    g: Graph,
    flow: StateFlow,
    clips: Vec<RigClip>,
    clip_index: HashMap<Guid, usize>,
    bind: RigPose,
    rig: PoseRig,
    joints: SceneGraph,
}

impl World {
    fn new(max_active: u32) -> Self {
        let node = |n: &str| SceneNode {
            parent: None,
            child_count: 0,
            name: n.into(),
            unk_a: 0,
            flags: 0,
            attributes: None,
            unk_group_flag: 0,
            kind: NodeKind::Group,
        };
        let joints = SceneGraph { nodes: JOINTS.map(node).to_vec() };
        let rest = Srt { scale: [1.0; 3], rotation: [0.0, 0.0, 0.0, 1.0], translation: [0.0; 3] };
        World {
            g: Graph::default(),
            flow: StateFlow {
                name: "flow".into(),
                start: 0,
                mirrored: None,
                nodes: Vec::new(),
                transitions: Vec::new(),
                max_active,
                transition_as_blend_slave: false,
                identifier: 0,
            },
            clips: Vec::new(),
            clip_index: HashMap::new(),
            bind: RigPose { nodes: vec![rest; JOINTS.len()], floats: Vec::new() },
            rig: PoseRig::new(&joints, &JOINTS.map(rotation_dof), &[]),
            joints,
        }
    }

    fn signal(&mut self, name: &str, trigger: bool) -> SigId {
        self.g.signals.push(Signal { name: name.into(), kind: SignalKind::Bool(false), trigger });
        self.g.signals.len() - 1
    }

    fn blend(&mut self, class: &str, blend_time: f32) -> BlendId {
        self.g.blends.push(Blend { class: class.into(), blend_time, ..Blend::default_transition() });
        self.g.blends.len() - 1
    }

    fn posed(&mut self, name: &str, degrees: f32, windows: Vec<BranchWindow>) -> usize {
        let id = self.clips.len();
        let guid = Guid([id as u8 + 1; 16]);
        self.clips.push(still_clip(degrees, &self.joints));
        self.clip_index.insert(guid, id);
        let clip = Ctrl::Clip {
            anim: name.into(),
            anim_guid: Some(guid),
            target: String::new(),
            num_ticks: 1000.0,
            fps: 60.0,
            fps_scale: 1.0,
            delta_trajectory: 0,
            distance: 0.0,
        };
        self.g.ctrls.push((name.into(), clip));
        let part = SeqAnim {
            controller: Some(self.g.ctrls.len() - 1),
            blend: None,
            flags: 0,
            start_time: 0.0,
            start_in_time: 0.0,
            end_in_time: 1000.0,
            start_hold_time: 0.0,
            end_hold_time: 0.0,
            scale: 1.0,
        };
        let sequence = Ctrl::Sequence {
            tracks: vec![vec![part]],
            length: 1000.0,
            windows,
            start_tick: 0.0,
            audio_tags: Vec::new(),
            game_tags: Vec::new(),
            drivers: Vec::new(),
            queries: Vec::new(),
            pins: Vec::new(),
        };
        self.g.ctrls.push((format!("SEQ_{name}"), sequence));
        let subject = self.g.ctrls.len() - 1;
        self.node(name, Some(subject))
    }

    fn conduit(&mut self, name: &str) -> usize {
        self.node(name, None)
    }

    fn node(&mut self, name: &str, subject: Option<CtrlId>) -> usize {
        self.flow.nodes.push(SfNode {
            name: name.into(),
            conduit: subject.is_none(),
            transparent: false,
            subject,
            transitions: Vec::new(),
            entry_true: Vec::new(),
            entry_false: Vec::new(),
            entry_enum_true: Vec::new(),
            entry_enum_false: Vec::new(),
            active_signals: Vec::new(),
            tags: Vec::new(),
            start_tick: 0.0,
        });
        self.flow.nodes.len() - 1
    }

    fn link(&mut self, from: usize, to: usize, cond_true: &[SigId], blend: Option<BlendId>, window: Option<&str>) {
        self.flow.nodes[from].transitions.push(self.flow.transitions.len());
        self.flow.transitions.push(Transition {
            name: format!("{} -> {}", self.flow.nodes[from].name, self.flow.nodes[to].name),
            from,
            to,
            override_blend: blend,
            window: window.map(str::to_string),
            branch_in_window: None,
            cond_true: cond_true.to_vec(),
            cond_false: Vec::new(),
            enum_true: Vec::new(),
            enum_false: Vec::new(),
            branch_in_phase: 0,
            destination_phase: 0.0,
            branch_in_any: false,
            game_tags: Vec::new(),
        });
    }

    fn run(mut self, test: impl FnOnce(&Env, &mut GameState, SfInst)) {
        self.g.ctrls.push(("flow".into(), Ctrl::StateFlow(self.flow)));
        let env = Env {
            g: &self.g,
            clips: &self.clips,
            clip_index: &self.clip_index,
            bind: &self.bind,
            rig: &self.rig,
            physics: None,
        };
        let mut gs = GameState::new(&self.g);
        let flow = SfInst::new(&env, &gs, self.g.ctrls.len() - 1);
        test(&env, &mut gs, flow);
    }
}

fn rotation_dof(joint: &str) -> Dof {
    Dof { layout: joint.into(), name: format!("{joint}.q"), ty: DofType::Quaternion }
}

fn still_clip(degrees: f32, joints: &SceneGraph) -> RigClip {
    let (sin, cos) = (degrees.to_radians() * 0.5).sin_cos();
    let info = AnimationInfo {
        name: String::new(),
        codec_type: 0,
        anim_id: 0,
        trim_offset: 0.0,
        end_frame: 0,
        additive: false,
        channel_to_dof: Guid([0; 16]),
    };
    let raw = RawAnimation {
        info,
        key_times: vec![0],
        quat_count: JOINTS.len() as u32,
        vec3_count: 0,
        float_count: 0,
        cycle: false,
        data: [0.0, 0.0, sin, cos].repeat(JOINTS.len()),
    };
    let clip = ClipData::Disc(Box::new(Animation::Raw(raw)));
    bind_clip("still", &clip, &[0, 1], &JOINTS.map(rotation_dof), joints, &[]).unwrap()
}

fn window(kind: &str, time: f32, blend: Option<BlendId>) -> BranchWindow {
    BranchWindow { kind: kind.into(), filter: 0, time, length: 1000.0, blend, destination_phase: 0.0 }
}

fn step(env: &Env, gs: &mut GameState, flow: &mut SfInst) {
    gs.updated_nodes.clear();
    gs.transition_tags.clear();
    flow.update(env, gs, DT);
}

fn turns(env: &Env, gs: &GameState, flow: &SfInst) -> [f32; 2] {
    let mut out = AnimPose::empty(env.bind);
    flow.pose(env, gs, &mut out);
    std::array::from_fn(|j| {
        let [_, _, z, w] = out.pose.nodes[j].rotation;
        2.0 * z.atan2(w).to_degrees()
    })
}

fn largest_turn(angle: f32, ticks: f32, weight: impl Fn(f32) -> f32) -> f32 {
    let updates = (ticks / DT) as usize;
    let at = |k: usize| if k >= updates { 1.0 } else { weight(k as f32 * DT) };
    let largest = (0..updates).map(|k| at(k + 1) - at(k)).fold(0.0, f32::max);
    (4.0 * (angle.to_radians() / 4.0).tan() * largest).to_degrees()
}

#[test]
fn a_release_through_a_conduit_blends_for_its_forty_ticks() {
    const HELD: f32 = 0.0;
    const EXIT: f32 = 30.0;
    const AIR: f32 = 90.0;
    let torso = DofSetCurve {
        layout: "Spine".into(),
        for_each: true,
        curves: vec![[0x00, 0x80, 0x6A, 0x95]],
        inherited: vec![0],
    };
    let mut w = World::new(5);
    let released = w.signal("released", false);
    let out = w.blend("BlendCurveAsset", 10.0);
    let back = w.blend("TimeScaleBlendAsset", 30.0);
    w.g.blends[back].dof_curves = Some(DofCurves { sets: vec![torso.clone()] });
    let held = w.posed("held", HELD, Vec::new());
    let exit = w.posed("exit", EXIT, vec![window("End", 10.0, None)]);
    let conduit = w.conduit("conduit");
    let air = w.posed("air", AIR, Vec::new());
    w.link(held, exit, &[released], Some(out), None);
    w.link(exit, conduit, &[], None, Some("End"));
    w.link(conduit, air, &[], Some(back), None);
    w.run(|env, gs, mut flow| {
        for _ in 0..3 {
            step(env, gs, &mut flow);
        }
        gs.set(released, 1.0);
        let mut poses = vec![turns(env, gs, &flow)];
        for _ in 0..22 {
            step(env, gs, &mut flow);
            poses.push(turns(env, gs, &flow));
        }
        let (out, back) = (&env.g.blends[out], &env.g.blends[back]);
        let linear = |t: f32| blend_new_weight(back, t);
        let first = largest_turn(EXIT - HELD, 10.0, |t| blend_new_weight(out, t));
        let hips = largest_turn(AIR - EXIT, 30.0, linear);
        let spine = largest_turn(AIR - EXIT, 30.0, |t| torso.weight(0, linear(t)));
        for (k, pair) in poses.windows(2).enumerate() {
            for (j, second) in [hips, spine].into_iter().enumerate() {
                let turn = pair[1][j] - pair[0][j];
                let bound = if k < 5 { first } else { second };
                assert!((-1e-3..=bound + 1e-3).contains(&turn), "{} update {k}: {turn} of {bound}", JOINTS[j]);
            }
        }
        let hips: Vec<f32> = poses.iter().map(|p| p[0]).collect();
        assert!(hips[..=20].windows(2).all(|p| p[1] > p[0] + 0.1), "{hips:?}");
        assert!((hips[5] - EXIT).abs() < 1e-3 && hips[20..].iter().all(|h| (h - AIR).abs() < 1e-3), "{hips:?}");
    });
}

#[test]
fn a_take_through_conduits_makes_one_node() {
    let mut w = World::new(5);
    let [in_a, in_b] = ["in a", "in b"].map(|n| w.signal(n, false));
    let conditions = ["1", "2", "3"].map(|n| w.signal(n, true));
    let entries = ["c", "d", "b"].map(|n| w.signal(n, true));
    let (a, c, d) = (w.posed("a", 0.0, Vec::new()), w.conduit("c"), w.conduit("d"));
    let b = w.posed("b", 40.0, Vec::new());
    w.flow.nodes[a].active_signals = vec![in_a];
    w.flow.nodes[b].active_signals = vec![in_b];
    for ((from, to), (condition, entry)) in
        [(a, c), (c, d), (d, b)].into_iter().zip(conditions.into_iter().zip(entries))
    {
        w.link(from, to, &[condition], None, None);
        w.flow.nodes[to].entry_true = vec![entry];
        let tag = GameTag {
            name: w.flow.nodes[to].name.clone(),
            signal: in_b,
            window: TagWindow::new(0.0, 0.0, true),
            value: GameTagValue::Bool(true),
            mode: 0,
            reset_on_leave: false,
            default: 0.0,
        };
        w.flow.transitions.last_mut().unwrap().game_tags.push(tag);
    }
    w.run(|env, gs, mut flow| {
        step(env, gs, &mut flow);
        let left = flow.current.serial;
        assert_eq!((gs.updated_nodes.as_slice(), gs.bool(in_a), gs.bool(in_b)), (&[left][..], true, false));
        conditions.iter().chain(&entries).for_each(|&s| gs.set(s, 1.0));
        step(env, gs, &mut flow);
        let old = &flow.current.blend.as_ref().expect("the take's blend").prev;
        assert_eq!((flow.current.node, old.node, old.serial, old.blend.is_none()), (b, a, left, true));
        assert_eq!(gs.updated_nodes, [flow.current.serial, left]);
        assert_eq!(flow.running_nodes(env, DT), ["b", "a"]);
        assert_eq!(flow.taken, ["a -> c", "c -> d", "d -> b"]);
        let tags: Vec<&str> = gs.transition_tags.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(tags, ["c", "d", "b"]);
        assert!(conditions.iter().chain(&entries).all(|&s| !gs.bool(s)), "every link's triggers");
        assert_eq!((gs.bool(in_a), gs.bool(in_b)), (false, true));
    });
}

#[test]
fn the_last_link_names_the_blend() {
    let cases = [
        (Some(4.0), None, Some(16.0), None, 16.0),
        (Some(4.0), None, None, None, 8.0),
        (None, Some("End"), None, None, 8.0),
        (None, Some("End"), None, Some("Early"), 12.0),
        (Some(4.0), Some("End"), Some(30.0), Some("Early"), 30.0),
    ];
    for case in cases {
        let (first, first_window, last, last_window, ticks) = case;
        let mut w = World::new(5);
        let go = w.signal("go", false);
        let [first, last] = [first, last].map(|t| t.map(|t| w.blend("TimeScaleBlendAsset", t)));
        let [end, early] = [20.0, 12.0].map(|t| Some(w.blend("BlendCurveAsset", t)));
        let a = w.posed("a", 0.0, vec![window("End", 0.0, end), window("Early", 0.0, early)]);
        let (c, b) = (w.conduit("c"), w.posed("b", 40.0, Vec::new()));
        w.link(a, c, &[go], first, first_window);
        w.link(c, b, &[], last, last_window);
        w.run(|env, gs, mut flow| {
            step(env, gs, &mut flow);
            gs.set(go, 1.0);
            step(env, gs, &mut flow);
            let blend = flow.current.blend.as_ref().map(|b| b.blend.blend_time);
            assert_eq!((flow.current.node, blend), (b, Some(ticks)), "{case:?}");
        });
    }
}

#[test]
fn a_conduit_takes_no_place_among_the_active_nodes() {
    let mut w = World::new(3);
    let go = w.signal("go", true);
    let long = w.blend("TimeScaleBlendAsset", 60.0);
    let (a, c) = (w.posed("a", 0.0, Vec::new()), w.conduit("c"));
    let (b, d) = (w.posed("b", 40.0, Vec::new()), w.conduit("d"));
    w.link(a, c, &[go], None, None);
    w.link(c, b, &[], Some(long), None);
    w.link(b, d, &[go], None, None);
    w.link(d, a, &[], Some(long), None);
    w.run(|env, gs, mut flow| {
        step(env, gs, &mut flow);
        for running in [&["b", "a"][..], &["a", "b", "a"], &["b", "a", "b"]] {
            gs.set(go, 1.0);
            step(env, gs, &mut flow);
            assert_eq!(flow.running_nodes(env, DT), running);
            assert_eq!(gs.updated_nodes.len(), running.len());
        }
        let below = |n: &NodeInst| n.blend.as_ref().map(|b| b.prev.clone());
        let last = below(&flow.current).and_then(|n| below(&n)).and_then(|n| below(&n)).expect("the fourth node");
        assert_eq!((last.node, last.frozen, last.blend.is_none()), (a, true, true));
    });
}

#[test]
fn a_flow_that_starts_on_a_conduit_holds_it_as_a_node() {
    let mut w = World::new(5);
    let (start, c, a) = (w.conduit("start"), w.conduit("c"), w.posed("a", 40.0, Vec::new()));
    let ticks = w.blend("TimeScaleBlendAsset", 6.0);
    w.link(start, c, &[], None, None);
    w.link(c, a, &[], Some(ticks), None);
    w.run(|env, gs, mut flow| {
        assert_eq!(flow.current.node, start);
        step(env, gs, &mut flow);
        let old = &flow.current.blend.as_ref().expect("the take's blend").prev;
        assert_eq!((flow.current.node, old.node, gs.updated_nodes.len()), (a, start, 2));
        assert!(turns(env, gs, &flow).iter().all(|t| (t - 40.0).abs() < 1e-3));
    });
}
