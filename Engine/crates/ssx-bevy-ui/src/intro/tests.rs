use bevy::math::{UVec2, Vec2};
use bevy::render::render_resource::WgpuLimits;
use bevy::shader::Source;

use super::scene::{self, FrameTimes, Framing, Layout};

#[test]
fn the_shader_parses_and_validates() {
    let [shader] = super::added_shaders();
    let Source::Wgsl(text) = &shader.source else { panic!("the intro's shader is WGSL") };
    let module = naga::front::wgsl::parse_str(text).unwrap_or_else(|e| panic!("{}", e.emit_to_string(text)));
    let mut v = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty());
    v.validate(&module).unwrap_or_else(|e| panic!("{e:?}"));
    let entries: Vec<&str> = module.entry_points.iter().map(|e| e.name.as_str()).collect();
    for entry in ["relief", "weather", "create_ice", "particles", "spans", "scene", "downsample", "blur_h", "blur_v"] {
        assert!(entries.contains(&entry), "{entry}");
    }
}

#[test]
fn the_powder_draws_are_video_cpps() {
    let g = scene::grains();
    assert_eq!(g.len(), 8 * scene::GRAINS);
    assert_eq!((g[0].to_bits(), g[1].to_bits()), (0x3f76408d, 0x42af5747));
    assert_eq!((g[8].to_bits(), g[9].to_bits()), (0x3ecd1764, 0xc378aa0c));
    assert_eq!((g[16].to_bits(), g[17].to_bits()), (0x3da856a7, 0xc3da4085));
    let close = |a: f32, b: f32| (a - b).abs() <= 1e-8;
    assert!(close(g[3], 0.002_388_880_6) && close(g[4], 0.089_273_56) && close(g[5], 0.033_212_997));
    assert!(close(g[6], 0.337_201_42f32.powf(5.0)) && close(g[7], 0.318_755_75));
    assert_eq!(g[2], scene::ridge(g[1]));
}

#[test]
fn the_grain_columns_step_the_xorshift() {
    let columns = scene::xorshift_columns(300, 8);
    assert_eq!(columns.len(), 32 * 38);
    for y in [0u32, 1, 539, 1079, 2159] {
        for f in [0u32, 1, 100, 420, 7200] {
            let seed0 = 327_721u32.wrapping_mul(y).wrapping_add(88_119).wrapping_add(f.wrapping_mul(323_729));
            let mut seed = seed0;
            for x in 0..300usize {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                if x % 8 == 0 {
                    let state = (0..32).filter(|b| seed0 >> b & 1 != 0).fold(0, |s, b| s ^ columns[32 * (x / 8) + b]);
                    assert_eq!(state, seed, "row {y}, frame {f}, column {x}");
                }
            }
        }
    }
}

#[test]
fn the_framing_keeps_the_composition_whole_at_16_9_and_centred_elsewhere() {
    let wide = 1920.0 + scene::ground_reach();
    let f = Framing::new(UVec2::new(1920, 1080));
    assert_eq!((f.r, f.origin, f.atlas), (1.0, Vec2::ZERO, UVec2::new(wide.round() as u32, 1080)));
    let f = Framing::new(UVec2::new(3840, 2160));
    assert_eq!((f.r, f.origin, f.atlas), (2.0, Vec2::ZERO, UVec2::new((2.0 * wide).round() as u32, 2160)));
    let f = Framing::new(UVec2::new(2560, 1080));
    assert_eq!((f.r, f.origin), (1.0, Vec2::new(320.0, 0.0)));
    assert_eq!(f.view(), (Vec2::new(-320.0, 0.0), Vec2::new(2240.0, 1080.0)));
    let f = Framing::new(UVec2::new(1440, 1080));
    assert_eq!((f.r, f.origin), (1.0, Vec2::new(-240.0, 0.0)));
    let f = Framing::new(UVec2::new(1080, 1920));
    assert_eq!(f.r, 0.75);
    assert_eq!(f.view().0.x, 240.0);
    assert_eq!(f.view().1.x, 1680.0);
}

#[test]
fn the_hold_eases_the_scene_to_rest_past_seven_seconds() {
    assert_eq!(scene::hold(3.25), 3.25);
    assert_eq!(scene::hold(7.0), 7.0);
    let slope = (scene::hold(7.001) - scene::hold(7.0)) / 0.001;
    assert!((slope - 1.0).abs() < 0.02, "{slope}");
    let mut last = 7.0;
    for k in 1..2000 {
        let h = scene::hold(7.0 + k as f32 * 0.05);
        assert!(h >= last && h <= 7.1);
        last = h;
    }
    assert!(scene::hold(8.0) > 7.0999);
}

#[test]
fn the_terrain_travels_on_past_the_sources_end_without_a_jolt_or_a_stop() {
    for k in 0..=700 {
        let t = k as f32 / 100.0;
        let (a, b) = (scene::camera(t), scene::held_camera(t));
        assert_eq!((a.xoff, a.yoff, a.fog_x, a.rise, a.scale), (b.xoff, b.yoff, b.fog_x, b.rise, b.scale), "{t}");
        assert_eq!(scene::reach(t), 0.0);
    }
    let mut last = scene::ground(7.0);
    for k in 1..=((scene::LONGEST_S - 7.0) * 100.0) as u32 {
        let t = 7.0 + k as f32 / 100.0;
        let now = scene::ground(t);
        let v = (now.0 - last.0) * 100.0;
        assert!((v - -11.0).abs() < 0.05, "{t}: {v}");
        assert_eq!(now.1, 0.0, "{t}");
        last = now;
    }
    for t in [8.0f32, 20.0, 45.0, 90.0, 130.0, 148.0] {
        let (a, b) = (scene::held_camera(t), scene::held_camera(t + 1.0));
        assert!((b.xoff - a.xoff - 11.06).abs() < 0.05, "{t}: {}", b.xoff - a.xoff);
        assert!((scene::reach(t + 1.0) - scene::reach(t) - 11.06).abs() < 0.05, "{t}");
        assert_eq!((a.scale, a.pivot, a.tilt), (b.scale, b.pivot, b.tilt), "{t}");
    }
    assert!(scene::ground_reach() >= scene::reach(scene::LONGEST_S) + 2.0);
    assert!((scene::ground_reach() - 1582.0).abs() < 2.0, "{}", scene::ground_reach());
}

#[test]
fn the_plume_covers_every_lookup_inside_the_sources_own_at_16_9() {
    let (origin, size) = scene::plume_range_until(&Framing::new(UVec2::new(1920, 1080)), scene::TRAVEL_END);
    assert!(origin.x >= 0 && origin.y >= 0, "{origin}");
    assert!(origin.x + size.x as i32 <= 3072 && origin.y + size.y as i32 <= 3072, "{origin} {size}");
    let (whole_origin, whole) = scene::plume_range(&Framing::new(UVec2::new(1920, 1080)));
    assert!(whole_origin.x <= origin.x && whole_origin.y <= origin.y, "{whole_origin} {origin}");
    assert!(whole.x > size.x, "{whole} {size}");
    let (origin, size) = scene::plume_range(&Framing::new(UVec2::new(5120, 1440)));
    assert!(origin.x < 0 || origin.x + size.x as i32 > 3072, "{origin} {size}");
}

#[test]
fn a_frame_before_101_is_four_sub_frames_and_later_one() {
    let t = FrameTimes::at(60.0 / 60.0, true);
    assert_eq!(t.frame, 60);
    assert_eq!(t.subs.len(), 4);
    assert_eq!(t.subs[0], (60.0f32 + 0.49 * ((0.0 + 0.5) / 4.0 - 0.5)) / 60.0);
    let t = FrameTimes::at(101.0 / 60.0, true);
    assert_eq!((t.frame, t.subs.len(), t.subs[0], t.t), (101, 1, 101.0 / 60.0, 101.0 / 60.0));
    assert_eq!(FrameTimes::at(1e9, false).t, scene::LONGEST_S);
}

#[test]
fn the_fog_lasts_as_long_as_the_intro_can_cover() {
    let covers = ssx_ui::game::fe::ava::intro::LONGEST_S;
    assert!(
        covers <= f64::from(scene::LONGEST_S),
        "the front end covers {covers} s, the fog lasts {} s",
        scene::LONGEST_S
    );
}

#[test]
fn the_shapes_and_their_edges_are_the_sources() {
    let layout = Layout::new(Framing::new(UVec2::new(1920, 1080)));
    assert_eq!(layout.logo.shapes.len(), 24);
    assert_eq!(
        layout.logo.shapes[23],
        vec![vec![
            Vec2::new(1413.96, 1082.0),
            Vec2::new(1499.4, 1314.71),
            Vec2::new(1584.85, 1082.0),
            Vec2::new(1499.4, 1259.21)
        ]]
    );
    assert_eq!(layout.logo.shapes[4].len(), 2);
    let mut edges = Vec::new();
    let p = layout.params(1.0, 1.0, 0, 4, &mut edges);
    assert_eq!(edges.len(), layout.edges as usize);
    assert!(p.shapes[0].row_hi == 0 && p.shapes[4].row_hi == 0 && p.flags == 0);
    assert!(p.shapes[2].row_hi > p.shapes[2].row_lo);
    let p = layout.params(6.0, 6.0, 0, 1, &mut Vec::new());
    assert_eq!(p.flags, 3);
    assert!(p.shapes.iter().take(23).all(|s| s.row_hi > s.row_lo));
    let last = p.shapes[22];
    let end = u64::from(last.hit_base) + u64::from(last.row_hi - last.row_lo) * u64::from(last.edge_count);
    assert!(end <= layout.hit_floats());
}

#[test]
fn a_picture_beyond_the_devices_buffers_is_drawn_smaller() {
    let limits = WgpuLimits::default();
    assert_eq!(super::picture_size(UVec2::new(1920, 1080), &limits), UVec2::new(1920, 1080));
    assert_eq!(super::picture_size(UVec2::new(3840, 2160), &limits), UVec2::new(3840, 2160));
    let big = super::picture_size(UVec2::new(7680, 4320), &limits);
    assert!(big.x < 7680 && big.y < 4320 && (big.x as f32 / big.y as f32 - 16.0 / 9.0).abs() < 0.01, "{big}");
}
