//! A map's start gate held through the countdown (`gate_handles` in its map.toml): the rider is drawn standing on
//! the snow with the board pointing out of the gate, the upper body leaning down the lanes and both hands on the
//! gate's handles; the stick rocks the rider back and forth in the booth, and at GO the hands let go as the rider
//! pushes out (the countdown's push, map_fx).
//!
// PORT(choice): the hold is drawn over the game's own level-start pose (its ready loop), for a map that names its
// gate's handles: SSX 2012 starts every drop from the helicopter or standing and has no gate start. The ride's own
// part is in map_fx: the ready loop turned to point the board out of the gate, and the GO handed straight to riding.
use bevy::math::{Quat, Vec3};
use bevy::prelude::{Res, ResMut, Resource, Time};
use ssx_formats::crsf::SceneGraph;

use super::Ride;
use super::map_fx::CountdownState;
use crate::rider::anim::JointRecord;

/// How far the stick rocks the rider back and forth in the booth (metres).
const ROCK_M: f32 = 0.22;
/// How quickly the rocking follows the stick (per second).
const ROCK_FOLLOW: f32 = 7.0;
/// The upper body's most turn towards the lanes (radians), shared down the spine.
const MAX_TWIST: f32 = 1.35;
/// The upper body's lean towards the handles (radians, about the hips' side to side).
const LEAN: f32 = 0.3;
/// How far the drawn board may be put down onto (or up out of) the snow under it (metres).
const MAX_SNAP_M: f32 = 0.8;
/// After GO: the hands let go over this window (s, from GO), the body's turn over the later one.
const HANDS_GO: (f32, f32) = (0.08, 0.3);
const BODY_GO: (f32, f32) = (0.2, 0.75);
/// A light breathing sway while the rider waits (metres, Hz).
const SWAY: (f32, f32) = (0.025, 0.45);

const SPINE: [&str; 4] = ["Spine", "Spine1", "Spine2", "Spine3"];
const ARMS: [[&str; 3]; 2] = [["LeftArm", "LeftForeArm", "LeftHand"], ["RightArm", "RightForeArm", "RightHand"]];

/// The hold drawn this frame.
#[derive(Clone, Copy, Debug)]
pub struct HoldPose {
    /// Out of the gate (flat).
    pub heading: Vec3,
    /// The board's heading now (flat): the pose turns it to `heading`.
    pub board: Vec3,
    pub handles: [Vec3; 2],
    /// How much of the turn and the rocking is drawn (1 holding, 0 riding).
    pub body: f32,
    /// How much the hands reach the handles.
    pub hands: f32,
    /// Along `heading`, metres.
    pub rock: f32,
    /// The snow under the spawn: the board is drawn on it.
    pub ground: Option<f32>,
}

#[derive(Resource, Default)]
pub struct GateRock {
    rock: f32,
    clock: f32,
}

/// This frame's hold, if the player's ride is at a gate start (or just leaving it).
pub fn hold_pose(ride: &Ride, count: &CountdownState, rock: &mut GateRock, stick: f32, dt: f32) -> Option<HoldPose> {
    let handles = ride.map.as_ref()?.gate?;
    let heading = flat(ride.spawn_heading())?;
    let (body, hands) = match (ride.state.start.is_some(), count.released_for()) {
        (true, _) => (1.0, 1.0),
        (false, Some(s)) => (1.0 - smooth(BODY_GO, s), 1.0 - smooth(HANDS_GO, s)),
        (false, None) => (0.0, 0.0),
    };
    if body <= 0.0 && hands <= 0.0 {
        rock.rock = 0.0;
        return None;
    }
    let dt = if ride.paused { 0.0 } else { dt };
    rock.clock += dt;
    let target = if ride.state.start.is_some() { stick.clamp(-1.0, 1.0) * ROCK_M } else { 0.0 };
    rock.rock += (target - rock.rock) * (dt * ROCK_FOLLOW).min(1.0);
    let sway = SWAY.0 * (rock.clock * SWAY.1 * std::f32::consts::TAU).sin();
    let left = Vec3::Y.cross(heading);
    let at = ride.spawn.0;
    let ground = ride.world().collision.ray_cast(at + Vec3::Y * 1.5, Vec3::NEG_Y, 6.0).map(|h| h.point.y);
    let floor = ground.unwrap_or(at.y);
    let place = |h: [f32; 3]| Vec3::new(at.x, floor, at.z) + left * h[0] + Vec3::Y * h[1] + heading * h[2];
    Some(HoldPose {
        heading,
        board: flat(ride.state.heading).unwrap_or(heading),
        handles: [place(handles[0]), place(handles[1])],
        body,
        hands,
        rock: rock.rock + sway * body,
        ground,
    })
}

/// Draws the hold over the frame's posed joints (world records, parents before their children).
pub fn apply(rig: &SceneGraph, records: &mut [JointRecord], pose: &HoldPose) {
    let Some(hips) = rig.find("Hips").filter(|&h| h < records.len()) else { return };
    // the whole rider about the hips: the board out of the gate, then rocked along the lane
    let yaw = signed_yaw(pose.board, pose.heading) * pose.body;
    let pivot = records[hips].p;
    let turn = Quat::from_rotation_y(yaw);
    let shift = pose.heading * pose.rock * pose.body;
    // stood on the snow: the ready loop's root is the helicopter's, a little off the ground
    let snap = match (pose.ground, rig.find("Board").and_then(|b| records.get(b))) {
        (Some(g), Some(b)) if (g - b.p.y).abs() < MAX_SNAP_M => (g - b.p.y) * pose.body,
        _ => 0.0,
    };
    let shift = shift + Vec3::Y * snap;
    for r in records.iter_mut() {
        r.p = pivot + turn * (r.p - pivot) + shift;
        r.q = (turn * r.q).normalize();
    }
    // the upper body turned down the lanes, shared down the spine
    let arm = |k: usize| rig.find(ARMS[k][0]).and_then(|i| records.get(i)).map(|r| r.p);
    if let (Some(l), Some(r)) = (arm(0), arm(1))
        && let Some(chest) = flat(Vec3::Y.cross(r - l))
    {
        let twist = signed_yaw(chest, pose.heading).clamp(-MAX_TWIST, MAX_TWIST) * pose.body;
        let spine: Vec<usize> = SPINE.iter().filter_map(|n| rig.find(n)).filter(|&i| i < records.len()).collect();
        for &j in &spine {
            let q = Quat::from_rotation_y(twist / spine.len() as f32);
            rotate_subtree(rig, records, j, records[j].p, q);
        }
        // and leaning down the lanes, towards the handles
        if let Some(&j) = spine.first() {
            let q = Quat::from_axis_angle(Vec3::Y.cross(pose.heading), LEAN * pose.body);
            rotate_subtree(rig, records, j, records[j].p, q);
        }
    }
    if pose.hands <= 0.0 {
        return;
    }
    // each hand to the handle nearer its shoulder
    let mut taken = [false; 2];
    for names in ARMS {
        let [Some(a), Some(b), Some(c)] = names.map(|n| rig.find(n).filter(|&i| i < records.len())) else { continue };
        let k = usize::from(
            !taken[1] && (taken[0] || records[a].p.distance(pose.handles[1]) < records[a].p.distance(pose.handles[0])),
        );
        taken[k] = true;
        let target = records[c].p.lerp(pose.handles[k], pose.hands);
        two_bone(rig, records, (a, b, c), target);
    }
}

/// Reaches joint c (a hand) to `target` by turning a (the upper arm) and b (the forearm), the elbow kept on its side.
fn two_bone(rig: &SceneGraph, records: &mut [JointRecord], (a, b, c): (usize, usize, usize), target: Vec3) {
    let (pa, pb, pc) = (records[a].p, records[b].p, records[c].p);
    let (l1, l2) = (pa.distance(pb), pb.distance(pc));
    if l1 < 1e-4 || l2 < 1e-4 {
        return;
    }
    let to = target - pa;
    let Some(dir) = to.try_normalize() else { return };
    let dist = to.length().clamp((l1 - l2).abs() + 1e-3, (l1 + l2) * 0.999);
    let bend = pb - pa - dir * (pb - pa).dot(dir);
    let pole = bend.try_normalize().unwrap_or(Vec3::NEG_Y);
    let cos = ((l1 * l1 + dist * dist - l2 * l2) / (2.0 * l1 * dist)).clamp(-1.0, 1.0);
    let elbow = pa + dir * (l1 * cos) + pole * (l1 * (1.0 - cos * cos).sqrt());
    if let (Some(from), Some(to)) = ((pb - pa).try_normalize(), (elbow - pa).try_normalize()) {
        rotate_subtree(rig, records, a, pa, Quat::from_rotation_arc(from, to));
    }
    let (pb, pc) = (records[b].p, records[c].p);
    let reach = pa + dir * dist;
    if let (Some(from), Some(to)) = ((pc - pb).try_normalize(), (reach - pb).try_normalize()) {
        rotate_subtree(rig, records, b, pb, Quat::from_rotation_arc(from, to));
    }
}

/// Turns joint j and everything under it by q about `pivot` (world records).
fn rotate_subtree(rig: &SceneGraph, records: &mut [JointRecord], j: usize, pivot: Vec3, q: Quat) {
    let mut inside = vec![false; records.len()];
    inside[j] = true;
    for i in j..records.len() {
        if i > j && !rig.nodes.get(i).and_then(|n| n.parent).is_some_and(|p| inside.get(p).copied().unwrap_or(false)) {
            continue;
        }
        inside[i] = true;
        let r = &mut records[i];
        r.p = pivot + q * (r.p - pivot);
        r.q = (q * r.q).normalize();
    }
}

fn flat(v: Vec3) -> Option<Vec3> {
    Vec3::new(v.x, 0.0, v.z).try_normalize()
}

/// The turn about +Y from a to b (flat), -π..π.
pub(crate) fn signed_yaw(a: Vec3, b: Vec3) -> f32 {
    let (a, b) = (Vec3::new(a.x, 0.0, a.z), Vec3::new(b.x, 0.0, b.z));
    a.cross(b).y.atan2(a.dot(b))
}

fn smooth((from, to): (f32, f32), t: f32) -> f32 {
    let x = ((t - from) / (to - from)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// The system's part: the hold for `animate_rider`.
pub(super) fn frame_hold(
    ride: &Ride,
    count: Option<&Res<CountdownState>>,
    rock: Option<&mut ResMut<GateRock>>,
    time: &Time,
    stick: f32,
) -> Option<HoldPose> {
    let (count, rock) = (count?, rock?);
    hold_pose(ride, count, rock, stick, time.delta_secs())
}

/// The rocking's stick: the pads' left stick forward and back, or W / S and the arrow keys (the ride's own input is
/// held at the start).
pub(super) fn rock_stick(
    pads: &bevy::prelude::Query<&bevy::input::gamepad::Gamepad>,
    keys: &bevy::input::ButtonInput<bevy::prelude::KeyCode>,
) -> f32 {
    use bevy::prelude::KeyCode;
    let pad = pads.iter().map(|p| p.left_stick().y).fold(0.0f32, |a, y| if y.abs() > a.abs() { y } else { a });
    let key = f32::from(u8::from(keys.pressed(KeyCode::KeyW) || keys.pressed(KeyCode::ArrowUp)))
        - f32::from(u8::from(keys.pressed(KeyCode::KeyS) || keys.pressed(KeyCode::ArrowDown)));
    let s = if pad.abs() > 0.2 { pad } else { key };
    s.clamp(-1.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_yaw_turns_one_heading_onto_the_other() {
        let (a, b) = (Vec3::X, Vec3::Z);
        let q = Quat::from_rotation_y(signed_yaw(a, b));
        assert!((q * a).distance(b) < 1e-5, "{:?}", q * a);
        let q = Quat::from_rotation_y(signed_yaw(b, a));
        assert!((q * b).distance(a) < 1e-5);
    }

    fn rig() -> (SceneGraph, Vec<JointRecord>) {
        use ssx_formats::crsf::{NodeKind, SceneNode};
        let mut nodes = Vec::new();
        let mut recs = Vec::new();
        let mut node = |name: &str, parent: Option<usize>, p: [f32; 3]| {
            nodes.push(SceneNode {
                parent,
                child_count: 0,
                name: name.into(),
                unk_a: 0,
                flags: 0,
                attributes: None,
                unk_group_flag: 1,
                kind: NodeKind::Group,
            });
            recs.push(JointRecord { s: Vec3::ONE, q: Quat::IDENTITY, p: Vec3::from_array(p) });
            nodes.len() - 1
        };
        let hips = node("Hips", None, [0.0, 1.0, 0.0]);
        let s = node("Spine", Some(hips), [0.0, 1.2, 0.0]);
        for (side, x) in [("Left", 1.0f32), ("Right", -1.0)] {
            let a = node(&format!("{side}Arm"), Some(s), [0.2 * x, 1.45, 0.0]);
            let b = node(&format!("{side}ForeArm"), Some(a), [0.25 * x, 1.2, 0.0]);
            let c = node(&format!("{side}Hand"), Some(b), [0.28 * x, 0.95, 0.0]);
            node(&format!("{side}Finger"), Some(c), [0.29 * x, 0.88, 0.0]);
        }
        (SceneGraph { nodes }, recs)
    }

    #[test]
    fn the_hands_reach_the_handles() {
        let (rig, mut recs) = rig();
        let handles = [Vec3::new(0.3, 1.15, 0.3), Vec3::new(-0.3, 1.15, 0.3)];
        let pose =
            HoldPose { heading: Vec3::Z, board: Vec3::Z, handles, body: 1.0, hands: 1.0, rock: 0.0, ground: None };
        let before = recs.clone();
        apply(&rig, &mut recs, &pose);
        for (k, n) in ["LeftHand", "RightHand"].into_iter().enumerate() {
            let i = rig.find(n).unwrap();
            assert!(recs[i].p.distance(handles[k]) < 0.02, "{n} at {:?}, not {:?}", recs[i].p, handles[k]);
            let (a, b) =
                (rig.find(&n.replace("Hand", "Arm")).unwrap(), rig.find(&n.replace("Hand", "ForeArm")).unwrap());
            let len = |r: &[JointRecord], x: usize, y: usize| r[x].p.distance(r[y].p);
            assert!((len(&recs, a, b) - len(&before, a, b)).abs() < 1e-4, "the upper arm keeps its length");
            assert!((len(&recs, b, i) - len(&before, b, i)).abs() < 1e-4, "the forearm keeps its length");
        }
    }

    #[test]
    fn the_gate_lets_go_after_go() {
        assert_eq!(smooth(HANDS_GO, 0.0), 0.0);
        assert_eq!(smooth(HANDS_GO, 1.0), 1.0);
        assert!(smooth(BODY_GO, HANDS_GO.1) < 0.5, "the body turns back after the hands let go");
    }
}
