use std::collections::HashMap;

use ssx_formats::ant::Guid;
use ssx_formats::ant_anim::{Animation, AnimationInfo, Dof, DofType, RawAnimation};
use ssx_formats::crsf::{NodeKind, SceneGraph, SceneNode};

use super::*;
use crate::anim_clip::ClipData;
use crate::anim_graph::Graph;
use crate::anim_pose::{PoseRig, VALID_Q};
use crate::character::Srt;
use crate::rig_anim::{RigClip, RigPose, bind_clip};

const IDENTITY: Srt = Srt { scale: [1.0; 3], rotation: [0.0, 0.0, 0.0, 1.0], translation: [0.0; 3] };

fn clip_ctrl(name: &str, guid: Option<Guid>, ticks: f32) -> (String, Ctrl) {
    let clip = Ctrl::Clip {
        anim: name.into(),
        anim_guid: guid,
        target: String::new(),
        num_ticks: ticks,
        fps: 60.0,
        fps_scale: 1.0,
        delta_trajectory: 0,
        distance: 0.0,
    };
    (name.into(), clip)
}

fn anim(controller: CtrlId, [start_time, start_in_time, end_in_time]: [f32; 3]) -> SeqAnim {
    SeqAnim {
        controller: Some(controller),
        blend: None,
        flags: 0,
        start_time,
        start_in_time,
        end_in_time,
        start_hold_time: 0.0,
        end_hold_time: 0.0,
        scale: 1.0,
    }
}

fn sequence(tracks: Vec<Vec<SeqAnim>>, length: f32, start_tick: f32) -> (String, Ctrl) {
    let seq = Ctrl::Sequence {
        tracks,
        length,
        windows: Vec::new(),
        start_tick,
        audio_tags: Vec::new(),
        game_tags: Vec::new(),
        drivers: Vec::new(),
        queries: Vec::new(),
        pins: Vec::new(),
    };
    ("seq".into(), seq)
}

fn playing(seq: &SeqInst, env: &Env) -> Vec<String> {
    let mut out = Vec::new();
    seq.label(env, 1.0, &mut out);
    out.into_iter().map(|l| l.0).collect()
}

fn two_tracks(start_tick: f32, test: impl Fn(&Env, &mut GameState, SeqInst)) {
    let mut g = Graph::default();
    g.ctrls.push(clip_ctrl("body", None, 600.0));
    g.ctrls.push(clip_ctrl("face", None, 900.0));
    let tracks = vec![vec![anim(0, [0.0, 0.0, 600.0])], vec![anim(1, [-80.0, 80.0, 380.0])]];
    g.ctrls.push(sequence(tracks, 600.0, start_tick));
    let rig = PoseRig::new(&SceneGraph { nodes: Vec::new() }, &[], &[]);
    let bind = RigPose { nodes: Vec::new(), floats: Vec::new() };
    let clip_index = HashMap::new();
    let env = Env { g: &g, clips: &[], clip_index: &clip_index, bind: &bind, rig: &rig, physics: None };
    let mut gs = GameState::new(&g);
    let seq = SeqInst::new(&env, &gs, 2);
    test(&env, &mut gs, seq);
}

#[test]
fn every_track_runs_and_a_shorter_one_holds_its_end() {
    two_tracks(0.0, |env, gs, mut seq| {
        assert_eq!(playing(&seq, env), ["body@0", "face@80"]);
        seq.update(env, gs, 100.0);
        assert_eq!(playing(&seq, env), ["body@100", "face@180"]);
        seq.update(env, gs, 300.0);
        assert_eq!((playing(&seq, env), seq.time()), (vec!["body@400".into(), "face@380".into()], 400.0));
        seq.update(env, gs, 900.0);
        assert_eq!((playing(&seq, env), seq.time()), (vec!["body@600".into(), "face@380".into()], 600.0));
        seq.update(env, gs, -5.0);
        assert_eq!(seq.time(), 600.0, "no step back");
    });
}

#[test]
fn a_start_tick_and_a_jump_move_every_track() {
    two_tracks(50.0, |env, gs, mut seq| {
        assert_eq!(playing(&seq, env), ["body@50", "face@130"]);
        seq.set_time(env, gs, 450.0);
        assert_eq!(playing(&seq, env), ["body@450", "face@380"]);
        seq.set_time(env, gs, 10.0);
        assert_eq!(playing(&seq, env), ["body@10", "face@90"]);
    });
}

fn clip(quat: Option<[f32; 4]>, floats: &[f32], table: &[u16], dofs: &[Dof], rig: &SceneGraph) -> RigClip {
    let info = AnimationInfo {
        name: String::new(),
        codec_type: 0,
        anim_id: 0,
        trim_offset: 0.0,
        end_frame: 0,
        additive: false,
        channel_to_dof: Guid([0; 16]),
    };
    let pad = floats.len().next_multiple_of(4) - floats.len();
    let data = quat.into_iter().flatten().chain(floats.iter().copied()).chain(std::iter::repeat_n(0.0, pad)).collect();
    let raw = RawAnimation {
        info,
        key_times: vec![0],
        quat_count: u32::from(quat.is_some()),
        vec3_count: 0,
        float_count: floats.len() as u32,
        cycle: false,
        data,
    };
    let slots = ["FingerPoser.Thumb", "FacePoser.Smile", "FacePoser.Blink"].map(str::to_string);
    bind_clip("clip", &ClipData::Disc(Box::new(Animation::Raw(raw))), table, dofs, rig, &slots).unwrap()
}

#[test]
fn the_tracks_write_one_pose_in_their_order() {
    let node = SceneNode {
        parent: None,
        child_count: 0,
        name: "Hips".into(),
        unk_a: 0,
        flags: 0,
        attributes: None,
        unk_group_flag: 0,
        kind: NodeKind::Group,
    };
    let sg = SceneGraph { nodes: vec![node.clone(), SceneNode { name: "Head".into(), ..node }] };
    let dof = |layout: &str, name: &str, ty| Dof { layout: layout.into(), name: name.into(), ty };
    let (smile, blink) = (dof("FacePoser", "Smile", DofType::Float), dof("FacePoser", "Blink", DofType::Float));
    let face = [smile, blink];
    let body = [dof("Hips", "Hips.q", DofType::Quaternion), dof("FingerPoser", "Thumb", DofType::Float)];
    let turn = [0.0, 0.0, 1.0, 0.0];
    let clips = [
        clip(Some(turn), &[0.25], &[0, 1], &body, &sg),
        clip(None, &[40.0], &[1], &face, &sg),
        clip(None, &[70.0], &[1], &face, &sg),
    ];
    assert_eq!([clips[0].float_slots(), clips[1].float_slots()], [vec![0], vec![2]]);
    let guids: Vec<Guid> = (1..4).map(|i| Guid([i; 16])).collect();
    let clip_index: HashMap<Guid, usize> = guids.iter().enumerate().map(|(i, g)| (*g, i)).collect();
    let rig = PoseRig::new(&sg, &[], &[]);
    let bind = RigPose { nodes: vec![IDENTITY; 2], floats: vec![0.0; 3] };
    let pose = |count: usize| {
        let mut g = Graph::default();
        let tracks = (0..count).map(|i| vec![anim(i, [0.0, 0.0, 10.0])]).collect();
        g.ctrls.extend(guids.iter().map(|guid| clip_ctrl("clip", Some(*guid), 10.0)));
        g.ctrls.push(sequence(tracks, 10.0, 0.0));
        let env = Env { g: &g, clips: &clips, clip_index: &clip_index, bind: &bind, rig: &rig, physics: None };
        let mut gs = GameState::new(&g);
        let mut seq = SeqInst::new(&env, &gs, 3);
        seq.update(&env, &mut gs, 2.0);
        let mut out = AnimPose::empty(&bind);
        seq.pose(&env, &gs, &mut out);
        out
    };
    let one = pose(1);
    assert_eq!((one.pose.floats, one.valid_floats), (vec![0.25, 0.0, 0.0], vec![true, false, false]));
    let two = pose(2);
    assert_eq!((two.pose.floats, two.valid_floats), (vec![0.25, 0.0, 40.0], vec![true, false, true]));
    assert_eq!((two.pose.nodes[0].rotation, two.valid_nodes), (turn, vec![VALID_Q, 0]));
    assert_eq!(pose(3).pose.floats, [0.25, 0.0, 70.0]);
}
