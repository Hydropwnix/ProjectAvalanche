use std::f32::consts::FRAC_1_SQRT_2 as HALF;

use super::*;

const REST: Srt = Srt { scale: [1.0; 3], rotation: [0.0, 0.0, 0.0, 1.0], translation: [0.0; 3] };
const TURN_X: [f32; 4] = [HALF, 0.0, 0.0, HALF];
const TURN_Z: [f32; 4] = [0.0, 0.0, HALF, HALF];

fn poser() -> FacePoser {
    FacePoser {
        library: "faceposer_test".into(),
        bind: FacePose {
            scale: vec![(1, [2.0; 3])],
            rotation: vec![(1, TURN_Z)],
            translation: vec![(1, [1.0, 0.0, 0.0])],
        },
        poses: vec![
            FacePose { scale: Vec::new(), rotation: vec![(1, TURN_X)], translation: vec![(1, [0.0, 4.0, 0.0])] },
            FacePose {
                scale: vec![(1, [1.0, 0.0, -1.0])],
                rotation: vec![(1, TURN_Z.map(|x| -x))],
                translation: Vec::new(),
            },
        ],
        weights: vec![2, 3],
        per_weight: 0.01,
    }
}

fn face(before: Srt, a: f32, b: f32) -> Srt {
    let mut nodes = [before; 3];
    poser().apply(&mut nodes, &[9.0, 9.0, a, b]);
    assert_eq!([nodes[0], nodes[2]], [before; 2], "only the library's joints");
    nodes[1]
}

fn near(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)
}

#[test]
fn the_face_starts_from_the_librarys_bind_pose() {
    let moved = Srt { scale: [0.1; 3], rotation: TURN_X, translation: [7.0; 3] };
    let bind = Srt { scale: [2.0; 3], rotation: TURN_Z, translation: [1.0, 0.0, 0.0] };
    assert_eq!(face(moved, 0.0, 0.0), bind);
    assert_eq!(face(moved, 50.0, 80.0), face(REST, 50.0, 80.0));
}

#[test]
fn a_weight_is_clamped_to_the_range() {
    assert_eq!(face(REST, 25.0, 0.0).translation, [1.0, 1.0, 0.0]);
    assert_eq!(face(REST, 109.0, 0.0), face(REST, 100.0, 0.0));
    for w in [-4.0, -0.0, f32::NAN, f32::NEG_INFINITY] {
        assert_eq!(face(REST, w, w), face(REST, 0.0, 0.0), "{w}");
    }
}

#[test]
fn the_poses_add_their_offsets() {
    let f = face(REST, 50.0, 50.0);
    assert_eq!((f.scale, f.translation), ([2.5, 2.0, 1.5], [1.0, 2.0, 0.0]));
}

#[test]
fn the_poses_turn_in_their_order_from_the_left() {
    assert!(near(face(REST, 100.0, 0.0).rotation, quat_mul(TURN_X, TURN_Z)));
    assert!(near(face(REST, 100.0, 100.0).rotation, quat_mul(TURN_Z, quat_mul(TURN_X, TURN_Z))));
    let step = ssx_formats::ant_anim::normalize([0.0, 0.0, 0.5 * HALF, 0.5 + 0.5 * HALF]);
    assert!(near(face(REST, 0.0, 50.0).rotation, quat_mul(step, TURN_Z)));
}

#[test]
fn the_pose_lists_are_cut_by_their_counts() {
    let nodes = [Some(4), None, Some(6)];
    let got = cut(&[1, 2, 3], &[0, 1, 2], &[2, 0, 1], &nodes, 3).unwrap();
    assert_eq!(got, [vec![(4, 1)], vec![], vec![(6, 3)]]);
    for (values, dofs, sizes, count) in [
        (&[1, 2][..], &[0][..], &[1][..], 1),
        (&[1, 2], &[0, 1], &[1, 0], 2),
        (&[1, 2], &[0, 1], &[2], 2),
        (&[1, 2], &[0, 1], &[usize::MAX, 3], 2),
        (&[1, 2], &[0, 3], &[2], 1),
    ] {
        assert!(cut(values, dofs, sizes, &nodes, count).is_err(), "{dofs:?} {sizes:?}");
    }
}

#[test]
fn unusable_values_are_refused() {
    assert_eq!(vec3(&Value::Vector3([1.0, 2.0, 3.0])), Some([1.0, 2.0, 3.0]));
    assert_eq!(vec3(&Value::Vector3([1.0, f32::NAN, 3.0])), None);
    assert_eq!(quaternion(&Value::Quaternion(TURN_X)), Some(TURN_X));
    assert_eq!(quaternion(&Value::Quaternion([0.0; 4])), None);
    assert_eq!(quaternion(&Value::Quaternion([f32::INFINITY, 0.0, 0.0, 1.0])), None);
}
