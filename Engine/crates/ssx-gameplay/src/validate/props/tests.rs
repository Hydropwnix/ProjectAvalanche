use super::*;

pub(crate) fn cube(c: Vec3, s: f32) -> PropSolid {
    let p = |x: f32, y: f32, z: f32| c + Vec3::new(x - 0.5, y - 0.5, z - 0.5) * s;
    let quads = [
        [p(0., 1., 0.), p(0., 1., 1.), p(1., 1., 1.), p(1., 1., 0.)],
        [p(0., 0., 0.), p(1., 0., 0.), p(1., 0., 1.), p(0., 0., 1.)],
        [p(1., 0., 0.), p(1., 1., 0.), p(1., 1., 1.), p(1., 0., 1.)],
        [p(0., 0., 0.), p(0., 0., 1.), p(0., 1., 1.), p(0., 1., 0.)],
        [p(0., 0., 1.), p(1., 0., 1.), p(1., 1., 1.), p(0., 1., 1.)],
        [p(0., 0., 0.), p(0., 1., 0.), p(1., 1., 0.), p(1., 0., 0.)],
    ];
    let tris: Vec<[Vec3; 3]> = quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect();
    solid(&tris)
}

pub(crate) fn solid(triangles: &[[Vec3; 3]]) -> PropSolid {
    let pieces =
        shape_pieces(triangles).into_iter().map(|p| SolidPiece::new(p.enclosure, p.triangles, p.rim)).collect();
    PropSolid::new(7, 0, None, pieces)
}

#[test]
fn a_chord_through_a_solid_measures_its_deepest_point() {
    let c = cube(Vec3::ZERO, 1.0);
    let through = c.depth(Vec3::new(-2.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0)).expect("measured");
    assert!((0.492..=0.5).contains(&through), "{through}");
    assert_eq!(c.depth(Vec3::new(-2.0, 0.5, 0.0), Vec3::new(2.0, 0.5, 0.0)), Some(0.0), "along its top");
    assert_eq!(c.depth(Vec3::new(-2.0, 0.51, 0.0), Vec3::new(2.0, 0.51, 0.0)), None, "above it: its box missed");
    let from_inside = c.depth(Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0)).expect("measured");
    assert!((0.49..=0.5).contains(&from_inside), "{from_inside}");
    let ends_inside = c.depth(Vec3::new(-2.0, 0.2, 0.1), Vec3::new(-0.45, 0.2, 0.1)).expect("measured");
    assert!((0.0..=0.05).contains(&ends_inside), "{ends_inside}");
    let edges = c.depth(Vec3::new(-1.0, -1.0, 0.0), Vec3::new(1.0, 1.0, 0.0)).expect("measured");
    assert!((0.49..=0.5).contains(&edges), "{edges}");
    let past = c.depth(Vec3::new(0.05, 1.0, 0.0), Vec3::new(1.05, 0.0, 0.0)).expect("its box meets the cube's");
    assert_eq!(past, 0.0, "past its corner");
    let cut = c.depth(Vec3::new(-0.6, 0.505, 0.0), Vec3::new(-0.3, 0.495, 0.0)).expect("measured");
    assert!((0.004..=0.005).contains(&cut), "{cut}");
}

#[test]
fn a_crossing_has_the_side_of_its_face() {
    let t = [Vec3::ZERO, Vec3::Z, Vec3::X];
    assert_eq!(crossing(Vec3::new(0.2, 1.0, 0.2), Vec3::new(0.0, -2.0, 0.0), &t).map(|c| c.1), Some(1));
    assert_eq!(crossing(Vec3::new(0.2, -1.0, 0.2), Vec3::new(0.0, 2.0, 0.0), &t).map(|c| c.1), Some(-1));
    assert_eq!(crossing(Vec3::new(-1.0, 0.0, 0.2), Vec3::new(3.0, 0.0, 0.0), &t), None, "along its plane");
    assert_eq!(crossing(Vec3::new(2.0, 1.0, 2.0), Vec3::new(0.0, -2.0, 0.0), &t), None, "beside it");
    assert!((point_triangle_distance(Vec3::new(0.2, 3.0, 0.2), &t) - 3.0).abs() < 1e-6);
    assert!((point_triangle_distance(Vec3::new(-1.0, 0.0, 0.0), &t) - 1.0).abs() < 1e-6);
}

fn cube_triangles() -> Vec<[Vec3; 3]> {
    let p = |x: f32, y: f32, z: f32| Vec3::new(x - 0.5, y - 0.5, z - 0.5);
    let quads = [
        [p(0., 1., 0.), p(0., 1., 1.), p(1., 1., 1.), p(1., 1., 0.)],
        [p(0., 0., 0.), p(1., 0., 0.), p(1., 0., 1.), p(0., 0., 1.)],
        [p(1., 0., 0.), p(1., 1., 0.), p(1., 1., 1.), p(1., 0., 1.)],
        [p(0., 0., 0.), p(0., 0., 1.), p(0., 1., 1.), p(0., 1., 0.)],
        [p(0., 0., 1.), p(1., 0., 1.), p(1., 1., 1.), p(0., 1., 1.)],
        [p(0., 0., 0.), p(0., 1., 0.), p(1., 1., 0.), p(1., 0., 0.)],
    ];
    quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect()
}

#[test]
fn a_shape_is_cut_into_pieces_by_how_they_enclose() {
    let tris = cube_triangles();
    let pieces = shape_pieces(&tris);
    assert_eq!(pieces.len(), 1);
    assert_eq!((pieces[0].enclosure, pieces[0].triangles.len(), pieces[0].rim.len()), (Enclosure::Solid, 12, 0));
    let inward: Vec<[Vec3; 3]> = tris.iter().map(|t| [t[0], t[2], t[1]]).collect();
    assert_eq!(shape_pieces(&inward)[0].enclosure, Enclosure::Solid);
    let (a, b) = (Vec3::new(-2.0, 0.1, 0.0), Vec3::new(2.0, 0.1, 0.0));
    let through = solid(&inward).depth(a, b).expect("measured");
    assert!((0.392..=0.4).contains(&through), "{through}");
    assert_eq!(solid(&inward).depth(Vec3::ZERO, b), solid(&tris).depth(Vec3::ZERO, b), "a start inside alike");
    let mut turned = tris.clone();
    turned[0].swap(1, 2);
    assert_eq!(shape_pieces(&turned)[0].enclosure, Enclosure::Closed);
    let parity = solid(&turned).depth(a, b).expect("measured");
    assert!((0.392..=0.4).contains(&parity), "{parity}");
    let open = &tris[2..];
    let pieces = shape_pieces(open);
    assert_eq!((pieces[0].enclosure, pieces[0].rim.len()), (Enclosure::Open, 4));
    let far: Vec<[Vec3; 3]> = tris.iter().map(|t| t.map(|c| c + Vec3::X * 5.0)).chain(tris.iter().copied()).collect();
    assert_eq!(shape_pieces(&far).len(), 2);
    let degenerate = [[Vec3::ZERO, Vec3::ZERO, Vec3::X]];
    assert!(shape_pieces(&degenerate).is_empty(), "no area: left out");
}

#[test]
fn an_open_piece_is_measured_from_its_rim() {
    let q = [Vec3::new(-1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 0.0), Vec3::new(-1.0, 1.0, 0.0)];
    let fence = solid(&[[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
    let over = fence.depth(Vec3::new(0.0, 1.2, -1.0), Vec3::new(0.0, 0.74, 1.0)).expect("measured");
    assert!((0.029..=0.031).contains(&over), "{over}");
    let back = fence.depth(Vec3::new(0.0, 0.74, 1.0), Vec3::new(0.0, 1.2, -1.0)).expect("measured");
    assert!((0.029..=0.031).contains(&back), "either side: {back}");
    let middle = fence.depth(Vec3::new(0.3, 0.5, -1.0), Vec3::new(0.3, 0.5, 1.0)).expect("measured");
    assert!((0.499..=0.501).contains(&middle), "{middle}");
    let tris = cube_triangles();
    let floorless: Vec<[Vec3; 3]> = tris[..2].iter().chain(&tris[4..]).copied().collect();
    assert_eq!(shape_pieces(&floorless)[0].enclosure, Enclosure::Open);
    let floorless = solid(&floorless);
    let across = floorless.depth(Vec3::new(-2.0, 0.0, 0.1), Vec3::new(2.0, 0.0, 0.1)).expect("measured");
    assert!((0.392..=0.4).contains(&across), "{across}");
    let cut = floorless.depth(Vec3::new(-0.7, 0.39, 0.0), Vec3::new(-0.3, 0.59, 0.0)).expect("measured");
    assert!((0.0..=0.01).contains(&cut), "{cut}");
    let topless = solid(&tris[2..]);
    assert_eq!(topless.depth(Vec3::new(-0.6, 0.505, 0.0), Vec3::new(-0.3, 0.495, 0.0)), Some(0.0));
}
