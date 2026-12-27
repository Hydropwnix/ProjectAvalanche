use super::*;
use ssx_bevy_world::camera::graph::CameraPresets;

const P: CameraPresets = CameraPresets::DISC;

#[test]
fn the_bounds_come_from_the_paused_view_and_the_presets() {
    let b = Bounds::about(4.0, 10f32.to_radians(), 90.0, &P);
    assert_eq!(b.distance, (6.0, 9.9 + 3.0));
    assert_eq!(b.elevation, (10f32.to_radians(), TOP));
    assert_eq!(b.fov, (P.fov_reverse, 90.0));
    let far = Bounds::about(20.0, 89f32.to_radians(), 40.0, &P);
    assert_eq!((far.distance, far.elevation.1, far.fov), ((20.0, 20.0), 89f32.to_radians(), (40.0, 40.0)));
}

#[test]
fn the_orbit_reads_the_paused_eye_and_keeps_its_bounds() {
    let target = Vec3::new(10.0, 5.0, -3.0);
    let eye = target + Vec3::ONE;
    assert!(Orbit::paused(target, target, 90.0, 0.1, &P).is_none(), "an eye on the target");
    let mut o = Orbit::paused(eye, target, 90.0, 0.1, &P).unwrap();
    assert!((o.yaw - std::f32::consts::FRAC_PI_4).abs() < 1e-5);
    assert!((o.elevation - (1.0 / 3f32.sqrt()).asin()).abs() < 1e-5);
    assert_eq!(o.distance, 6.0, "the paused eye (1.73 m) is nearer than FLT_CameraDistance");
    assert!(((o.transform().translation - target).length() - 6.0).abs() < 1e-4);
    let up = Moves { yaw: 7.0, pitch: 10.0, distance: 100.0, fov: -100.0 };
    assert_eq!(o.apply(up), [true, true, true]);
    assert_eq!((o.distance, o.elevation, o.fov), (9.9 + 3.0, TOP, P.fov_reverse));
    assert!((o.yaw - (std::f32::consts::FRAC_PI_4 + 7.0).rem_euclid(std::f32::consts::TAU)).abs() < 1e-5);
    assert_eq!(o.apply(Moves { distance: -1.0, ..Moves::default() }), [false; 3], "a bound held, not pushed");
    assert_eq!(o.apply(Moves { pitch: -100.0, fov: 100.0, ..Moves::default() }), [false, true, true]);
    assert_eq!((o.elevation, o.fov), (o.bounds.elevation.0, 90.0));
}

#[test]
fn the_eye_looks_at_the_target() {
    let target = Vec3::new(1.0, 2.0, 3.0);
    for elevation in [0.0, 0.5, TOP, std::f32::consts::FRAC_PI_2] {
        let bounds = Bounds { distance: (8.0, 8.0), elevation: (elevation, elevation), fov: (90.0, 90.0) };
        let o = Orbit { target, yaw: 1.0, elevation, distance: 8.0, fov: 90.0, near: 0.1, bounds };
        let t = o.transform();
        assert!(((t.translation - target).length() - 8.0).abs() < 1e-4);
        assert!((t.forward().as_vec3() - (target - t.translation).normalize()).length() < 1e-4, "{elevation}");
        assert!(t.rotation.is_finite());
    }
}

#[test]
fn a_bound_held_is_told_once() {
    let mut at = [false; 3];
    let push = Moves { distance: 0.1, ..Moves::default() };
    assert_eq!(newly_reached(&mut at, [true, false, false], push), [true, false, false]);
    assert_eq!(newly_reached(&mut at, [false; 3], Moves::default()), [false; 3], "a frame without a poll");
    assert_eq!(at, [true, false, false]);
    assert_eq!(newly_reached(&mut at, [true, false, false], push), [false; 3], "still held");
    let back = Moves { distance: -0.1, fov: 1.0, ..Moves::default() };
    assert_eq!(newly_reached(&mut at, [false, false, true], back), [false, false, true]);
    assert_eq!(at, [false, false, true]);
    assert_eq!(newly_reached(&mut at, [true, false, false], push), [true, false, false], "reached again");
}
