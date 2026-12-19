use super::smooth::{TRAIL_POINTS, TrailPoint, trail_indices, trail_tube};
use super::*;
use crate::session::bots::{BOT_TINT, GENERIC_TINT};
use ssx_lua::game::events::PostedEvents;

const DT: f32 = 1.0 / 30.0;

fn placed(points: &[Vec3]) -> Vec<TrailPoint> {
    points.iter().enumerate().map(|(i, &position)| TrailPoint { position, time: 0.1 * i as f32 }).collect()
}

fn close(a: Vec3, b: Vec3, tol: f32) -> bool {
    (a - b).abs().max_element() <= tol
}

#[test]
fn the_track_runs_from_race_started_until_the_finish_or_the_end() {
    let mut flags = PostedEvents::default();
    let mut track = RibbonTrack::default();
    assert!(!track.advance(flags.flags, DT), "idle before the race start");
    flags.on_race_started();
    assert!(track.advance(flags.flags, DT));
    assert_eq!(track.time(), DT, "the first step's time");
    assert!(!track.advance(flags.flags, 0.0), "no time for dt 0");
    assert!(track.advance(flags.flags, DT));
    flags.on_crossed_finish_line();
    assert!(!track.advance(flags.flags, DT), "out on CrossedFinishLine");
    assert!(!track.racing() && track.time() == 2.0 * DT, "its time kept");
    flags.on_race_started();
    assert!(track.advance(flags.flags, DT));
    assert_eq!(track.time(), DT);
    flags.on_race_ended();
    assert!(!track.advance(flags.flags, DT), "out on RaceEnded");
    assert!(!track.racing());
}

#[test]
fn the_colour_and_the_visibility() {
    let gold = tint_colour(BOT_TINT, 1.0);
    assert!((gold - Vec4::new(0.953, 0.722, 0.0196, 1.0)).abs().max_element() < 1e-3, "{gold}");
    let own = tint_colour(GENERIC_TINT, 0.25);
    assert!((own - Vec4::new(0.047, 0.306, 0.314, 0.25)).abs().max_element() < 1e-3, "{own}");
    assert!(!ribbon_visible(true, 0.0));
    assert!(!ribbon_visible(true, f32::from_bits(0x3400_0000)));
    assert!(ribbon_visible(true, 1e-6));
    assert!(!ribbon_visible(false, 1.0));
}

#[test]
fn the_tube_is_a_hexagon_whose_radius_grows_with_the_distance() {
    let hex = hexagon();
    let want = [(-0.866, 0.5), (-0.866, -0.5), (0.0, -1.0), (0.866, -0.5), (0.866, 0.5), (0.0, 1.0)];
    for (o, (x, y)) in hex.iter().zip(want) {
        assert!(close(*o, Vec3::new(x, y, 0.0), 1e-3), "{o}");
    }
    let points: Vec<Vec3> = (0..25).map(|i| Vec3::new(i as f32, 0.0, 0.0)).collect();
    for (camera_at, radius) in [(10.0, 0.1), (525.0, 0.8), (2000.0, 1.5)] {
        let camera = Vec3::new(12.0, camera_at, 0.0);
        let v = trail_tube(&placed(&points), camera, &hex);
        assert_eq!(v.len(), 6 * points.len());
        let p = &v[6 * 12..6 * 13];
        for (vertex, o) in p.iter().zip(&hex) {
            let dir = Vec3::new(0.0, -o.y, o.x);
            assert!(close(vertex.direction, dir, 1e-5), "{} vs {dir}", vertex.direction);
            let want = points[12] + radius * dir;
            assert!(close(vertex.position, want, 1e-3 * radius), "{} vs {want} at {camera_at}", vertex.position);
        }
    }
    let v = trail_tube(&placed(&points), Vec3::ZERO, &hex);
    let fade = |i: usize| v[6 * i].colour.w;
    assert_eq!(fade(0), 0.0);
    assert!((fade(5) - 0.5).abs() < 1e-5 && (fade(12) - 1.0).abs() < 1e-5 && (fade(21) - 0.3).abs() < 1e-5);
    assert!(fade(24).abs() < 1e-5);
    assert!(v.iter().all(|x| x.colour.truncate() == Vec3::ONE));
    assert!(trail_tube(&placed(&points[..1]), Vec3::ZERO, &hex).is_empty(), "one point draws nothing");
}

#[test]
fn the_indices_join_each_ring_to_the_next() {
    let i = trail_indices(3);
    assert_eq!(i.len(), 2 * 36);
    assert_eq!(i[..6], [0, 1, 7, 0, 7, 6]);
    assert_eq!(i[30..36], [5, 0, 6, 5, 6, 11], "the last side wraps to the first");
    assert_eq!(*i.iter().max().expect("an index"), 17);
    assert_eq!(segment_indices(127).len(), 127 * 36, "the console's static buffer: 127 segments");
    assert_eq!(trail_indices(TRAIL_POINTS + 5).len(), (TRAIL_POINTS - 1) * 36, "the trail's: 511");
    assert!(trail_indices(1).is_empty());
}

#[test]
fn the_triangles_wind_counter_clockwise_seen_from_outside() {
    let hex = hexagon();
    let points: Vec<Vec3> = (0..4).map(|i| Vec3::new(i as f32, 0.0, 0.0)).collect();
    let v = trail_tube(&placed(&points), Vec3::new(0.0, 500.0, 0.0), &hex);
    for t in trail_indices(points.len()).chunks(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| v[usize::from(i)].position);
        let centre = (a + b + c) / 3.0;
        assert!((b - a).cross(c - a).dot(Vec3::new(0.0, centre.y, centre.z)) > 0.0, "{t:?}");
    }
}

#[test]
fn the_tint_takes_the_alpha_unquantized() {
    let k = f32::from_bits(0x3B80_8081);
    let gold = tint_colour(BOT_TINT, 1.0);
    let bytes = BOT_TINT.to_be_bytes();
    assert_eq!(gold.truncate(), Vec3::new(f32::from(bytes[3]) * k, f32::from(bytes[2]) * k, f32::from(bytes[1]) * k));
    for alpha in [0.0, 1.0] {
        assert_eq!(tint_colour(GENERIC_TINT, alpha).w, ((alpha * 255.0) as u32) as f32 / 255.0);
    }
    let own = tint_colour(GENERIC_TINT, 0.048);
    assert_eq!(own.w, 0.048);
    assert_ne!(own.w, ((0.048f32 * 255.0) as u32) as f32 / 255.0);
    assert_eq!(tint_colour(GENERIC_TINT, 1.5).w, 1.5, "not clamped");
}
