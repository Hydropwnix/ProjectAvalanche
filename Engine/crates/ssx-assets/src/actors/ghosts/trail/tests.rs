use super::*;
use crate::ghosts::GhostPose;
use ssx_formats::ghost::UserHeader;

fn pose(velocity_per_second: [f32; 3]) -> GhostPose {
    GhostPose {
        trajectory_rotation: [0.0, 0.0, 0.0, 1.0],
        trajectory_position: [0.0; 3],
        rotations: [[0.0, 0.0, 0.0, 1.0]; 29],
        translations: [[0.0; 3]; 12],
        flags: 0,
        classic_rig: false,
        velocity: velocity_per_second.map(|v| v / VELOCITY_TICKS_PER_SECOND),
        snow_spray_carving: [0.0; 3],
        snow_spray_speed: 0.0,
        landing_impact: 0.0,
        snow_coverage: 0.0,
    }
}

fn trail_replay(samples: &[([f32; 3], [f32; 3])]) -> GhostReplay {
    GhostReplay {
        id: 1,
        header: UserHeader { gamertag: String::new(), gear_flags: 0, score: 0, build: 0 },
        times: (0..samples.len()).map(|i| i as f32).collect(),
        positions: samples.iter().map(|s| s.0).collect(),
        scores: vec![0.0; samples.len()],
        poses: samples.iter().map(|s| GhostPose { trajectory_position: s.0, ..pose(s.1) }).collect(),
        rejected: 0,
    }
}

#[test]
fn the_trajectory_line_is_the_pose_blends() {
    let v = [10.0, 0.0, 0.0];
    let r = trail_replay(&[([0.3, 1.7, -2.9], v), ([10.1, 0.25, 5.3], v), ([20.7, -3.3, 0.1], v)]);
    for t in [-1.0, 0.0, 0.1, 0.37, 0.5, 1.0, 1.61, 2.0, 7.0] {
        assert_eq!(r.trajectory_position(t).map(f32::to_bits), r.pose(t).trajectory_position.map(f32::to_bits), "{t}");
    }
}

#[test]
fn the_trail_follows_the_recorded_velocities_through_every_sample() {
    let arc = |t: f32| ([30.0 * t.sin(), 0.0, 30.0 * t.cos()], [30.0 * t.cos(), 0.0, -30.0 * t.sin()]);
    let r = trail_replay(&[arc(0.0), arc(1.0), arc(2.0), arc(3.0)]);
    for k in 0..=30 {
        let t = k as f32 * 0.1;
        let off = length3(sub3(r.trail_position(t), arc(t).0));
        assert!(off < 0.15, "{off} m off the arc at {t}");
    }
    assert!(length3(sub3(r.position(0.5), arc(0.5).0)) > 3.0, "the rider's own straight line cuts the corner");
    assert_eq!(r.trail_position(2.0), r.positions[2]);
}

#[test]
fn a_replay_without_velocities_still_curves_and_a_jump_is_told() {
    let still = [0.0; 3];
    let r = trail_replay(&[([0.0; 3], still), ([10.0, 0.0, 0.0], still), ([20.0, 0.0, 10.0], still)]);
    assert!(r.trail_position(0.5)[2] < 0.0, "the neighbours' slope bends it");
    assert!(!r.jumped_between(0.0, 2.0));
    let v = [10.0, 0.0, 0.0];
    let r = trail_replay(&[([0.0; 3], v), ([10.0, 0.0, 0.0], v), ([500.0, 0.0, 0.0], v), ([510.0, 0.0, 0.0], v)]);
    assert!(!r.jumped_between(0.1, 0.9) && r.jumped_between(0.9, 1.1) && r.jumped_between(1.4, 1.5));
    assert!(!r.jumped_between(2.0, 2.5));
    assert!(r.trail_position(0.9)[0] <= 10.0, "no overshoot towards the far side of the jump");
}

#[test]
fn a_replay_whose_streams_differ_takes_the_straight_line() {
    let v = [10.0, 0.0, 0.0];
    let mut r = trail_replay(&[([0.0; 3], v), ([10.0, 0.0, 5.0], v), ([20.0, 0.0, 0.0], v)]);
    r.poses.truncate(1);
    assert_eq!(r.trail_position(0.5), r.position(0.5));
    assert!(!r.jumped_between(-1.0, 5.0));
    r.poses = vec![pose(v); 5];
    assert!(!r.jumped_between(-1.0, 5.0));
    assert_eq!(r.trail_position(1.5), r.position(1.5));
    r.times.clear();
    assert!(!r.jumped_between(-1.0, 5.0));
}
