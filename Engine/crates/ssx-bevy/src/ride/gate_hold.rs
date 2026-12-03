//! A map's start gate held through the countdown (`gate_handles` in its map.toml): the rider is drawn with the
//! board pointing out of the gate, the upper body turned down the lanes and both hands on the gate's handles; the
//! stick rocks the rider back and forth in the booth, and at GO the hands let go as the rider pushes out.
//!
// PORT(choice): drawn only, over the game's own level-start pose (its ready loop and GO clip), for a map that names
// its gate's handles: SSX 2012 starts every drop from the helicopter or standing, and has no gate start; the ride
// itself (its start, the GO clip, the push) is the game's, so a replay, a ghost or another rider is not changed.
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
}

#[derive(Resource, Default)]
pub struct GateRock {
    rock: f32,
    clock: f32,
}

/// This frame's hold, if the player's ride is at a gate start (or just leaving it).
pub fn hold_pose(ride: &Ride, count: &CountdownState, rock: &mut GateRock, dt: f32) -> Option<HoldPose> {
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
    let stick = ssx_physics::graph::stick_axes(ride.state.stick_prev).y;
    let target = if ride.state.start.is_some() { stick.clamp(-1.0, 1.0) * ROCK_M } else { 0.0 };
    rock.rock += (target - rock.rock) * (dt * ROCK_FOLLOW).min(1.0);
    let sway = SWAY.0 * (rock.clock * SWAY.1 * std::f32::consts::TAU).sin();
    let left = Vec3::Y.cross(heading);
    let at = ride.spawn.0;
    let place = |h: [f32; 3]| at + left * h[0] + Vec3::Y * h[1] + heading * h[2];
    Some(HoldPose {
        heading,
        board: flat(ride.state.heading).unwrap_or(heading),
        handles: [place(handles[0]), place(handles[1])],
        body,
        hands,
        rock: rock.rock + sway * body,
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
fn signed_yaw(a: Vec3, b: Vec3) -> f32 {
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
) -> Option<HoldPose> {
    let (count, rock) = (count?, rock?);
    hold_pose(ride, count, rock, time.delta_secs())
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

    #[test]
    fn the_gate_lets_go_after_go() {
        assert_eq!(smooth(HANDS_GO, 0.0), 0.0);
        assert_eq!(smooth(HANDS_GO, 1.0), 1.0);
        assert!(smooth(BODY_GO, HANDS_GO.1) < 0.5, "the body turns back after the hands let go");
    }
}
