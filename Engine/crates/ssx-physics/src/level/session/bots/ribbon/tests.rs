use super::*;
use crate::session::bots::{BOT_TINT, GENERIC_TINT};
use ssx_lua::game::events::PostedEvents;

const DT: f32 = 1.0 / 30.0;

fn fed(f: impl Fn(f32) -> Vec3, seconds: f32) -> Ribbon {
    let mut r = Ribbon::default();
    for k in 1..=(seconds * 60.0).round() as u32 {
        let t = k as f32 / 60.0;
        r.add_point(t, f(t));
    }
    r
}

fn drawn(r: &Ribbon, now: f32, head: Vec3) -> Vec<TrailPoint> {
    let mut out = Vec::new();
    r.drawn(now, Some(head), &mut out);
    out
}

fn placed(points: &[Vec3]) -> Vec<TrailPoint> {
    points.iter().enumerate().map(|(i, &position)| TrailPoint { position, time: 0.1 * i as f32 }).collect()
}

fn carve(t: f32) -> Vec3 {
    Vec3::new(12.0 * (2.5 * t).sin(), -10.0 * t, -35.0 * t)
}

fn close(a: Vec3, b: Vec3, tol: f32) -> bool {
    (a - b).abs().max_element() <= tol
}

#[test]
fn a_straight_path_keeps_a_point_every_tenth_of_a_second_and_a_carve_more() {
    let straight = fed(|t| Vec3::new(30.0 * t, 1.0, 2.0), 6.0);
    assert!(straight.points().len() <= 75, "{}", straight.points().len());
    let carved = fed(carve, 6.0);
    assert!(carved.points().len() > 100, "{}", carved.points().len());
    let gaps = |r: &Ribbon| {
        let t: Vec<f32> = r.points().map(|p| p.time).collect();
        t.windows(2).map(|w| w[1] - w[0]).fold(0.0, f32::max)
    };
    assert!(gaps(&straight) < 0.12 && gaps(&carved) < 0.12);
}

#[test]
fn a_smoothed_landing_bends_without_a_corner() {
    let bounce = |t: f32| Vec3::new(0.0, 12.0 * (t - 2.0).abs(), -30.0 * t);
    let (mut path, mut asked) = (SmoothPath::default(), 0);
    let mut points = Vec::new();
    for k in 0..=240 {
        points.push(path.at(k as f32 / 60.0, |t| {
            asked += 1;
            bounce(t)
        }));
    }
    assert!(asked <= 240 + 17, "each place once: {asked}");
    for w in points.windows(3) {
        assert!((w[1] - w[0]).angle_between(w[2] - w[1]).to_degrees() < 7.0);
    }
    assert!(close(points[60], bounce(1.0), 1e-3), "a straight stretch stays");
    assert!(points[120].y < 0.6, "the landing stays near the ground: {}", points[120].y);
    assert!(close(path.at(0.5, bounce), bounce(0.5), 1e-3), "back to an earlier time");
}

#[test]
fn a_trail_under_the_snow_is_lifted_onto_it_and_one_above_stays() {
    let mut snow = crate::collision::CollisionWorld::default();
    crate::testutil::add_floor(&mut snow, [-50.0, 50.0], [-50.0, 50.0], 10.0, 0);
    snow.finish();
    let at = |y: f32, rider: f32| over_snow(&snow, Vec3::new(1.0, y, 2.0), Vec3::new(1.5, rider, 2.0));
    assert!(close(at(9.0, 9.2), Vec3::new(1.0, 10.1, 2.0), 1e-3), "{}", at(9.0, 9.2));
    assert!(close(at(5.0, 10.5), Vec3::new(1.0, 10.5, 2.0), 1e-3), "metres under, the rider above: {}", at(5.0, 10.5));
    assert!(close(at(5.0, 14.0), Vec3::new(1.0, 10.8, 2.0), 1e-3), "the rider in the air: {}", at(5.0, 14.0));
    assert!(close(at(10.02, 10.02), Vec3::new(1.0, 10.1, 2.0), 1e-3));
    assert_eq!(at(12.0, 14.0), Vec3::new(1.0, 12.0, 2.0), "in the air");
    assert_eq!(at(3.0, 4.0), Vec3::new(1.0, 3.0, 2.0), "below a roof");
}

#[test]
fn a_carved_trail_has_no_corner() {
    let r = fed(carve, 20.0);
    let points = drawn(&r, 20.0, carve(20.0));
    assert!(points.len() <= RECORD_POINTS);
    for w in points.windows(3) {
        let (a, b) = (w[1].position - w[0].position, w[2].position - w[1].position);
        if a.length() > 0.05 && b.length() > 0.05 {
            assert!(a.angle_between(b).to_degrees() < 5.0, "{} at {}", a.angle_between(b).to_degrees(), w[1].time);
        }
    }
}

#[test]
fn the_drawn_trail_is_as_long_as_the_consoles_and_moves_without_steps() {
    let line = |t: f32| Vec3::new(30.0 * t, 0.0, 0.0);
    let r = fed(line, 20.0);
    for now in [19.97, 19.975, 19.98, 19.99, 20.0] {
        let points = drawn(&r, now, line(now));
        let (first, last) = (points[0], *points.last().expect("a point"));
        assert!((first.time - (now - TRAIL_S)).abs() < 1e-4 && (last.time - now).abs() < 1e-4);
        assert!(close(first.position, line(now - TRAIL_S), 0.01), "{} at {now}", first.position);
        assert!(close(last.position, line(now), 0.01));
        assert!(points.windows(2).all(|w| w[0].time < w[1].time));
    }
}

#[test]
fn the_head_meets_the_rider_and_eases_onto_the_curve() {
    let line = |t: f32| Vec3::new(30.0 * t, 0.0, 0.0);
    let r = fed(line, 5.0);
    let points = drawn(&r, 5.0, line(5.0) + Vec3::Z);
    assert!(close(points.last().expect("a point").position, line(5.0) + Vec3::Z, 1e-3));
    for p in &points {
        let off = p.position.z;
        assert!((0.0..=1.0).contains(&off));
        assert!(5.0 - p.time < HEAD_S || off == 0.0, "{off} at {}", p.time);
    }
    let mut left = Vec::new();
    r.drawn(5.0, None, &mut left);
    assert!(close(left.last().expect("a point").position, line(5.0), 1e-3), "no rider to follow");
    assert_eq!(drawn(&r, 5.0, line(5.0) + Vec3::Z * 60.0), left, "a rider far off the trail is not followed");
}

#[test]
fn a_cut_trail_starts_again_and_the_points_stay_within_the_record() {
    let mut r = fed(carve, 5.0);
    r.cut();
    assert!(drawn(&r, 5.0, carve(5.0)).is_empty());
    r.add_point(5.1, Vec3::new(900.0, 0.0, 0.0));
    r.add_point(5.2, Vec3::new(901.0, 0.0, 0.0));
    assert!(drawn(&r, 5.2, Vec3::new(901.0, 0.0, 0.0)).iter().all(|p| p.position.x > 890.0));
    let jagged = fed(|t| Vec3::new((t * 400.0).sin(), 0.0, t), 20.0);
    assert!(jagged.points().len() <= RECORD_POINTS);
    assert!(drawn(&jagged, 20.0, Vec3::ZERO).len() <= RECORD_POINTS);
}

#[test]
fn the_track_runs_from_race_started_until_the_finish_or_the_end() {
    let mut flags = PostedEvents::default();
    let mut track = RibbonTrack::default();
    assert!(!track.update(flags.flags, DT), "idle before the race start");
    flags.on_race_started();
    assert!(track.update(flags.flags, DT));
    assert_eq!(track.time(), DT, "the first point at the first step's time");
    assert!(!track.update(flags.flags, 0.0), "no point for dt 0");
    assert!(track.update(flags.flags, DT));
    flags.on_crossed_finish_line();
    assert!(!track.update(flags.flags, DT), "out on CrossedFinishLine");
    flags.on_race_started();
    assert!(track.update(flags.flags, DT));
    assert_eq!(track.time(), DT, "a new start counts from zero");
    flags.on_race_ended();
    assert!(!track.update(flags.flags, DT), "out on RaceEnded");
    assert!(!track.racing());
}

#[test]
fn colour_visibility_and_the_record_interpolation() {
    let gold = tint_colour(BOT_TINT, 1.0);
    assert!((gold - Vec4::new(0.953, 0.722, 0.0196, 1.0)).abs().max_element() < 1e-3, "{gold}");
    let own = tint_colour(GENERIC_TINT, 0.25);
    assert!((own - Vec4::new(0.047, 0.306, 0.314, 0.25)).abs().max_element() < 1e-3, "{own}");
    assert!(!ribbon_visible(true, 0.0));
    assert!(!ribbon_visible(true, f32::from_bits(0x3400_0000)));
    assert!(ribbon_visible(true, 1e-6));
    assert!(!ribbon_visible(false, 1.0));
    let a = RibbonRecord { visible: true, time: 1.0, colour: Vec4::new(1.0, 0.0, 0.0, 0.0) };
    let b = RibbonRecord { visible: false, time: 1.4, colour: Vec4::new(0.0, 1.0, 0.0, 1.0) };
    let q = RibbonRecord::interpolated(&a, &b, 0.25);
    assert!(q.visible && (q.time - 1.1).abs() < 1e-6, "below half: a's visibility, the time between");
    assert_eq!(q.colour, Vec4::new(0.75, 0.25, 0.0, 0.25), "the colour lerped");
    assert!(!RibbonRecord::interpolated(&a, &b, 0.5).visible, "from half: b's");
    let restarted = RibbonRecord { time: 0.1, ..b };
    assert_eq!(RibbonRecord::interpolated(&a, &restarted, 0.25).time, 0.1, "no time between two races");
}

#[test]
fn the_tube_is_a_hexagon_whose_radius_grows_with_the_distance() {
    let hex = hexagon();
    let want = [(-0.866, 0.5), (-0.866, -0.5), (0.0, -1.0), (0.866, -0.5), (0.866, 0.5), (0.0, 1.0)];
    for (o, (x, y)) in hex.iter().zip(want) {
        assert!(close(*o, Vec3::new(x, y, 0.0), 1e-3), "{o}");
    }
    let points = placed(&(0..25).map(|i| Vec3::new(i as f32, 0.0, 0.0)).collect::<Vec<_>>());
    for (camera_at, radius) in [(10.0, 0.1), (525.0, 0.8), (2000.0, 1.5)] {
        let camera = Vec3::new(12.0, camera_at, 0.0);
        let v = tube(&points, camera, &hex);
        assert_eq!(v.len(), 6 * points.len());
        let p = &v[6 * 12..6 * 13];
        for (vertex, o) in p.iter().zip(&hex) {
            let dir = Vec3::new(0.0, -o.y, o.x);
            assert!(close(vertex.direction, dir, 1e-5), "{} vs {dir}", vertex.direction);
            let want = points[12].position + radius * dir;
            assert!(close(vertex.position, want, 1e-3 * radius), "{} vs {want} at {camera_at}", vertex.position);
        }
    }
    let v = tube(&points, Vec3::ZERO, &hex);
    let fade = |i: usize| v[6 * i].colour.w;
    assert_eq!(fade(0), 0.0);
    assert!((fade(5) - 0.5).abs() < 1e-5 && (fade(12) - 1.0).abs() < 1e-5 && (fade(21) - 0.3).abs() < 1e-5);
    assert!(fade(24).abs() < 1e-5);
    assert!(v.iter().all(|x| x.colour.truncate() == Vec3::ONE));
    assert!(tube(&points[..1], Vec3::ZERO, &hex).is_empty(), "one point draws nothing");
}

#[test]
fn the_indices_join_each_ring_to_the_next() {
    let i = tube_indices(3);
    assert_eq!(i.len(), 2 * 36);
    assert_eq!(i[..6], [0, 1, 7, 0, 7, 6]);
    assert_eq!(i[30..36], [5, 0, 6, 5, 6, 11], "the last side wraps to the first");
    assert_eq!(*i.iter().max().expect("an index"), 17);
    assert_eq!(tube_indices(RECORD_POINTS + 5).len(), (RECORD_POINTS - 1) * 36, "the static buffer's segments");
    assert!(tube_indices(1).is_empty());
}

#[test]
fn the_triangles_wind_counter_clockwise_seen_from_outside() {
    let hex = hexagon();
    let points = placed(&(0..4).map(|i| Vec3::new(i as f32, 0.0, 0.0)).collect::<Vec<_>>());
    let v = tube(&points, Vec3::new(0.0, 500.0, 0.0), &hex);
    for t in tube_indices(points.len()).chunks(3) {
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

#[test]
fn the_builder_keeps_the_directions_and_gives_the_full_tubes_bits() {
    let bits = |v: &[TubeVertex]| -> Vec<[u32; 10]> {
        v.iter()
            .map(|x| {
                let [a, b, c] = x.position.to_array().map(f32::to_bits);
                let [d, e, f] = x.direction.to_array().map(f32::to_bits);
                let [g, h, i, j] = x.colour.to_array().map(f32::to_bits);
                [a, b, c, d, e, f, g, h, i, j]
            })
            .collect()
    };
    let hexagon = hexagon();
    let mut builder = TubeBuilder::new(hexagon);
    let mut ribbon = Ribbon::default();
    let mut out = Vec::new();
    let mut most = 0;
    for step in 1..1200u32 {
        let t = step as f32 / 60.0;
        ribbon.add_point(t, carve(t));
        let points = drawn(&ribbon, t, carve(t) + Vec3::Y * 0.2);
        let camera = carve(t) + Vec3::new(5.0, 40.0, 30.0);
        builder.build(&points, camera, &mut out);
        assert_eq!(bits(&out), bits(&tube(&points, camera, &hexagon)), "step {step}");
        assert!(out.iter().all(|v| v.position.is_finite() && v.direction.is_finite()), "step {step}");
        if step > 900 {
            most = most.max(builder.computed());
        }
    }
    assert!(most <= 40, "only the two ends are computed again: {most}");
    builder.build(&[TrailPoint::default()], Vec3::ZERO, &mut out);
    assert!(out.is_empty());
}

#[test]
fn a_rider_standing_still_or_falling_straight_down_leaves_a_sound_tube() {
    let mut path = vec![Vec3::ZERO; 4];
    path.extend([Vec3::X, Vec3::new(2.0, 0.0, 0.0), Vec3::new(2.0, -5.0, 0.0), Vec3::new(2.0, -10.0, 0.0)]);
    path.extend([Vec3::new(2.0, -10.0, 0.0); 3]);
    let v = tube(&placed(&path), Vec3::new(0.0, 40.0, 0.0), &hexagon());
    assert_eq!(v.len(), SIDES * path.len());
    assert!(v.iter().all(|x| x.position.is_finite() && (x.direction.length() - 1.0).abs() < 1e-2));
}
