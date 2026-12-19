use super::*;
use crate::session::bots::{BOT_TINT, GENERIC_TINT};
use ssx_lua::game::events::PostedEvents;

const DT: f32 = 1.0 / 30.0;

fn fed(f: impl Fn(f32) -> Vec3, keys: usize) -> Ribbon {
    let (mut r, mut t) = (Ribbon::default(), 0.0f32);
    for _ in 0..keys {
        t += DT;
        r.add_point(t, f(t));
    }
    r
}

fn close(a: Vec3, b: Vec3, tol: f32) -> bool {
    (a - b).abs().max_element() <= tol
}

#[test]
fn the_first_key_sets_the_cursor_and_is_the_first_sample() {
    let line = |t: f32| Vec3::new(10.0 * t, 5.0, -2.0 * t);
    let r = fed(line, 1);
    assert_eq!(r.cursor(), DT);
    assert_eq!(r.samples().count(), 0, "one key: no spline");
    let r = fed(line, 2);
    assert_eq!(r.samples().copied().collect::<Vec<_>>(), vec![line(DT)]);
    assert_eq!(r.cursor(), DT + SAMPLE_STEP_S);
}

#[test]
fn samples_follow_the_catmull_rom_every_tenth_of_a_second() {
    let line = |t: f32| Vec3::new(30.0 * t, 1.0, 2.0);
    let r = fed(line, 60);
    let samples: Vec<Vec3> = r.samples().copied().collect();
    assert_eq!(samples.len(), 20, "cursor 1/30 + 0.1 k below the newest key's 2 s");
    for (k, s) in samples.iter().enumerate().skip(1) {
        assert!(close(*s, line(DT + 0.1 * k as f32), 2e-3), "sample {k}: {s}");
    }
    let keys: Vec<Key> =
        (0..4).map(|i| Key { position: Vec3::new(0.0, (i * i) as f32, 0.0), time: i as f32 }).collect();
    let mut cache = 0;
    let p = spline_at(&keys, 1.5, &mut cache).expect("a point");
    let (p0, p1, p2, p3) = (0.0f32, 1.0, 4.0, 9.0);
    let s = 0.5f32;
    let h = |a: f32, b: f32, c: f32, d: f32| {
        (2.0 * s.powi(3) - 3.0 * s * s + 1.0) * b
            + (3.0 * s * s - 2.0 * s.powi(3)) * c
            + (s.powi(3) - 2.0 * s * s + s) * 0.5 * (c - a)
            + (s.powi(3) - s * s) * 0.5 * (d - b)
    };
    assert!((p.y - h(p0, p1, p2, p3)).abs() < 1e-6, "{p}");
    assert_eq!(cache, 2);
    assert_eq!(spline_at(&keys, -1.0, &mut cache), Some(keys[0].position));
    assert_eq!(spline_at(&keys, 7.0, &mut cache), Some(keys[3].position));
}

#[test]
fn get_points_gives_the_newest_samples_oldest_first_then_the_newest_key() {
    let line = |t: f32| Vec3::new(t, 0.0, 0.0);
    assert!(Ribbon::default().points(RECORD_POINTS).is_empty());
    let r = fed(line, 31);
    let samples: Vec<Vec3> = r.samples().copied().collect();
    let newest = r.keys().last().expect("a key").position;
    let all = r.points(RECORD_POINTS);
    assert_eq!(all.len(), samples.len() + 1);
    assert_eq!(all[..samples.len()], samples[..]);
    assert_eq!(*all.last().expect("a point"), newest);
    let few = r.points(4);
    assert_eq!(few.len(), 4);
    assert_eq!(few[..3], samples[samples.len() - 3..]);
    assert!(r.points(0).is_empty());
    assert!(all.windows(2).all(|w| w[0].x <= w[1].x), "oldest first");
}

#[test]
fn the_rings_wrap_at_four_keys_and_128_samples() {
    let line = |t: f32| Vec3::new(t, -t, 0.0);
    let r = fed(line, 600);
    assert_eq!(r.keys().count(), KEYS);
    assert_eq!(r.samples().count(), SAMPLES);
    let first = *r.samples().next().expect("a sample");
    let made = ((r.cursor() - DT) / SAMPLE_STEP_S).round() as usize;
    let oldest_kept = DT + SAMPLE_STEP_S * (made - SAMPLES) as f32;
    assert!(close(first, line(oldest_kept), 5e-3), "{first} vs {}", line(oldest_kept));
    let points = r.points(RECORD_POINTS);
    assert_eq!(points.len(), RECORD_POINTS, "127 samples and the newest key");
    assert_eq!(points[0], *r.samples().nth(1).expect("a sample"));
}

#[test]
fn the_track_runs_from_race_started_until_the_finish_or_the_end() {
    let mut flags = PostedEvents::default();
    let (mut track, mut ribbon) = (RibbonTrack::default(), Ribbon::default());
    assert!(!track.update(flags.flags, DT, Vec3::ZERO, &mut ribbon), "idle before the race start");
    flags.on_race_started();
    assert!(track.update(flags.flags, DT, Vec3::X, &mut ribbon));
    assert_eq!(ribbon.keys().next().map(|k| k.time), Some(DT), "the first key at the first step's time");
    assert!(!track.update(flags.flags, 0.0, Vec3::X, &mut ribbon), "no point for dt 0");
    assert!(track.update(flags.flags, DT, Vec3::X, &mut ribbon));
    flags.on_crossed_finish_line();
    assert!(!track.update(flags.flags, DT, Vec3::X, &mut ribbon), "out on CrossedFinishLine");
    assert_eq!(ribbon.keys().count(), 2);
    flags.on_race_started();
    assert!(track.update(flags.flags, DT, Vec3::Y, &mut ribbon));
    assert_eq!(ribbon.keys().last().map(|k| k.time), Some(DT));
    flags.on_race_ended();
    assert!(!track.update(flags.flags, DT, Vec3::Y, &mut ribbon), "out on RaceEnded");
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
    let a = RibbonRecord { visible: true, points: vec![Vec3::X, Vec3::Y], colour: Vec4::new(1.0, 0.0, 0.0, 0.0) };
    let b = RibbonRecord { visible: false, points: vec![Vec3::Z, Vec3::ONE], colour: Vec4::new(0.0, 1.0, 0.0, 1.0) };
    let q = RibbonRecord::interpolated(&a, &b, 0.25);
    assert_eq!((q.visible, q.points.clone()), (true, a.points.clone()), "below ½: a's");
    assert_eq!(q.colour, Vec4::new(0.75, 0.25, 0.0, 0.25), "the colour lerped");
    let h = RibbonRecord::interpolated(&a, &b, 0.5);
    assert_eq!((h.visible, h.points), (false, b.points.clone()), "from ½: b's");
    let c = RibbonRecord { points: vec![Vec3::Z], ..b.clone() };
    assert_eq!(RibbonRecord::interpolated(&a, &c, 0.25).colour, a.colour, "another layout: whole");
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
        let v = tube(&points, camera, &hex);
        assert_eq!(v.len(), 6 * points.len());
        let p = &v[6 * 12..6 * 13];
        for (vertex, o) in p.iter().zip(&hex) {
            let dir = Vec3::new(0.0, -o.y, o.x);
            assert!(close(vertex.direction, dir, 1e-5), "{} vs {dir}", vertex.direction);
            let want = points[12] + radius * dir;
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
    assert_eq!(tube_indices(RECORD_POINTS + 5).len(), 127 * 36, "the static buffer's 127 segments");
    assert!(tube_indices(1).is_empty());
}

#[test]
fn the_triangles_wind_counter_clockwise_seen_from_outside() {
    let hex = hexagon();
    let points: Vec<Vec3> = (0..4).map(|i| Vec3::new(i as f32, 0.0, 0.0)).collect();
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
    for step in 0..600u32 {
        let t = step as f32 / 30.0;
        ribbon.add_point(t, Vec3::new(10.0 * (0.4 * t).sin(), 3.0 * (0.7 * t).cos() - 2.0 * t, -20.0 * t));
        let points = ribbon.points(RECORD_POINTS);
        let camera = Vec3::new(5.0, 40.0 - 2.0 * t, 30.0 - 20.0 * t);
        builder.build(&points, camera, &mut out);
        assert_eq!(bits(&out), bits(&tube(&points, camera, &hexagon)), "step {step}");
        if step > 0 {
            most = most.max(builder.computed());
        }
        if step == 599 {
            assert_eq!(points.len(), RECORD_POINTS, "the ring is full and drops its oldest");
        }
    }
    assert!(most <= 4, "at most the oldest point and the three newest computed again: {most}");
    builder.build(&[Vec3::ZERO], Vec3::ZERO, &mut out);
    assert!(out.is_empty());
}
