use ssx_content::data::schema::{Class, FieldSchema, FieldType, RecordSchema, Scalar};
use ssx_formats::spdt::{SpdtCells, SpdtFile};
use ssx_formats::subd::SubdMesh;
use ssx_rules::placement::Placement;

use crate::subdiv::{GAME_LEVELS, SubdLevel};

pub const START: &str = "start";
const POSITION: &str = "position";
const HEADING: &str = "heading";

// PORT(choice): a package's event start stands at most 152.374 m above its ground and lies at most 0.387 m in it, the
// range of the disc's own starts: its 654 start slots of finished tracks measure −0.387 (africa0302 `02c36603` slot 0)
// … +152.374 between the slot and the first surface a ray from 200 m above it meets (alaska0504's `137e13d2`,
// 7.9–8.9 m under a surface, and tutorial0001's slot at 3 500 m, no ground, apart). The console's starts are the
// disc's; it checks none.
pub const MAX_ABOVE_GROUND: f32 = 152.374;
pub const MAX_INTO_GROUND: f32 = 0.387;
const RAY_ABOVE: f32 = 200.0;
pub const MAX_HEADING_RISE: f32 = 0.015;
const UNIT_TOLERANCE: f32 = 0.001;

pub fn start_field() -> FieldSchema {
    let m = f64::from(ssx_content::map::MAX_COORDINATE);
    let float = |min: f64, max: f64| FieldType::Scalar(Scalar::Float { min, max, f32: true });
    let field = |ty: FieldType, source: &str| FieldSchema {
        ty,
        class: Class::Simulation,
        source: source.into(),
        note: String::new(),
        optional: false,
    };
    let mut table = RecordSchema::new(START);
    let pos = FieldType::Tuple(vec![float(-m, m); 3]);
    table.fields.insert(POSITION.into(), field(pos, "x, y, z (m): above the drop's ground, in its track's bounds"));
    let heading = FieldType::Tuple(vec![float(-1.0, 1.0); 3]);
    table.fields.insert(HEADING.into(), field(heading, "x, y, z: the travel direction, of length 1 and level"));
    FieldSchema {
        ty: FieldType::Table(Box::new(table)),
        class: Class::Simulation,
        source: "the port's (round modevents2): the start slot of a ge_drop that reaches no start instance, in place \
                 of the game's slot at the origin (0x82923C10)"
            .into(),
        note: "only on a ge_drop without a start instance of its own or its track's (on the disc test_scene)".into(),
        optional: true,
    }
}

pub fn start_of(event: &toml::Table) -> Option<([f32; 3], [f32; 3])> {
    let t = event.get(START)?.as_table()?;
    let three = |name: &str| -> Option<[f32; 3]> {
        let a = t.get(name)?.as_array()?;
        let v: Vec<f32> = a
            .iter()
            .map(|x| x.as_float().or_else(|| x.as_integer().map(|i| i as f64)))
            .map(|x| x.map(|x| x as f32))
            .collect::<Option<_>>()?;
        <[f32; 3]>::try_from(v).ok()
    };
    Some((three(POSITION)?, three(HEADING)?))
}

pub fn heading_refused(h: [f32; 3]) -> Option<String> {
    let len = (h[0] * h[0] + h[1] * h[1] + h[2] * h[2]).sqrt();
    if !len.is_finite() || (len - 1.0).abs() > UNIT_TOLERANCE {
        return Some(format!("its length is {len:.4}; a heading is of length 1"));
    }
    (h[1].abs() > MAX_HEADING_RISE).then(|| {
        format!("it rises {:.4}; a start faces level (the disc's slots rise at most {MAX_HEADING_RISE})", h[1])
    })
}

pub fn slot(position: [f32; 3], heading: [f32; 3]) -> Placement {
    let [x, y, z] = heading;
    let q = match 1.0 + z > 1e-6 {
        true => [-y, x, 0.0, 1.0 + z],
        false => [0.0, 1.0, 0.0, 0.0],
    };
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    Placement { rotation: q.map(|c| c / n), position, ..ssx_rules::locators::ORIGIN_SLOT }
}

pub fn first_surface_from_above(cages: &[&SubdMesh], p: [f32; 3]) -> Option<f32> {
    let (px, pz, top) = (f64::from(p[0]), f64::from(p[2]), f64::from(p[1] + RAY_ABOVE));
    let mut best: Option<f64> = None;
    for cage in cages {
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for v in &cage.vertices {
            let (x, z) = (f64::from(v.position[0]), f64::from(v.position[2]));
            (lo, hi) = ([lo[0].min(x), lo[1].min(z)], [hi[0].max(x), hi[1].max(z)]);
        }
        if px < lo[0] || px > hi[0] || pz < lo[1] || pz > hi[1] {
            continue;
        }
        let level = SubdLevel::from_subd(cage).refined(GAME_LEVELS);
        for (f, l) in level.faces.iter().zip(level.face_loops()) {
            if crate::terrain::is_hidden_face(f.unk_a) {
                continue;
            }
            for k in 1..l.len().saturating_sub(1) {
                let [a, b, c] = [l[0], l[k], l[k + 1]].map(|i| level.vertices[i as usize].position);
                if let Some(y) = height_in(a, b, c, px, pz).filter(|&y| y <= top) {
                    best = Some(best.map_or(y, |h| h.max(y)));
                }
            }
        }
    }
    best.map(|y| y as f32)
}

fn height_in(a: [f64; 3], b: [f64; 3], c: [f64; 3], x: f64, z: f64) -> Option<f64> {
    let d = (b[2] - c[2]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[2] - c[2]);
    if d.abs() < 1e-12 {
        return None;
    }
    let l1 = ((b[2] - c[2]) * (x - c[0]) + (c[0] - b[0]) * (z - c[2])) / d;
    let l2 = ((c[2] - a[2]) * (x - c[0]) + (a[0] - c[0]) * (z - c[2])) / d;
    let l3 = 1.0 - l1 - l2;
    (l1 >= 0.0 && l2 >= 0.0 && l3 >= 0.0).then(|| l1 * a[1] + l2 * b[1] + l3 * c[1])
}

pub fn ground_refused(p: [f32; 3], surface: Option<f32>) -> Option<String> {
    let Some(g) = surface else { return Some("no ground of the drop lies below it".into()) };
    let above = p[1] - g;
    if above > MAX_ABOVE_GROUND {
        return Some(format!("it stands {above:.3} m above its ground; a start stands at most {MAX_ABOVE_GROUND} m"));
    }
    (-above > MAX_INTO_GROUND)
        .then(|| format!("it lies {:.3} m in the ground; a start lies at most {MAX_INTO_GROUND} m in it", -above))
}

pub fn strictly_in_bounds(file: &SpdtFile, p: [f32; 3]) -> bool {
    let SpdtCells::Boundary(cells) = &file.cells else { return false };
    let [cx, cz] = file.cell_size();
    let (fx, fz) = ((p[0] - file.bbox_min[0]) / cx, (p[2] - file.bbox_min[2]) / cz);
    if !(fx >= 0.0 && fz >= 0.0 && fx < f32::from(file.width) && fz < f32::from(file.height)) {
        return false;
    }
    let i = fz.floor() as usize * usize::from(file.width) + fx.floor() as usize;
    cells.get(i).is_some_and(|c| c & 0xC000 == 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ssx_formats::spdt::SpdtKind;
    use ssx_formats::subd::{SubdFace, SubdVertex};

    fn flat(y: f32) -> SubdMesh {
        let v = |x: f32, z: f32| SubdVertex { position: [x, y, z], attributes: [0.0; 8] };
        SubdMesh {
            version: 0xEA00_0006,
            unk_header: [0x20, 1, 2],
            vertices: vec![v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0), v(0.0, 10.0)],
            edges: vec![[0, 1], [1, 2], [2, 3], [3, 0]],
            faces: vec![SubdFace { unk_a: 0, reversed_mask: 0, edges: vec![0, 1, 2, 3] }],
            unk_face_flags: vec![0],
            unk_tail: [0, 0xFFFF],
        }
    }

    #[test]
    fn a_heading_is_level_and_of_length_one() {
        assert_eq!(heading_refused([0.0, 0.0, 1.0]), None);
        assert_eq!(heading_refused([0.6, 0.01, 0.8]), None);
        assert!(heading_refused([0.0, 0.0, 2.0]).is_some_and(|w| w.contains("length")));
        assert!(heading_refused([0.0, 0.1, 0.995]).is_some_and(|w| w.contains("rises")));
        assert!(heading_refused([f32::NAN, 0.0, 1.0]).is_some());
    }

    #[test]
    fn a_slot_faces_its_heading_from_the_position() {
        for h in [[0.0f32, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [-0.6, 0.0, 0.8]] {
            let s = slot([1.0, 2.0, 3.0], h);
            assert_eq!(s.position, [1.0, 2.0, 3.0]);
            assert_eq!(
                (s.scale, s.unk),
                (ssx_rules::locators::ORIGIN_SLOT.scale, ssx_rules::locators::ORIGIN_SLOT.unk)
            );
            let [x, y, z, w] = s.rotation;
            assert!(((x * x + y * y + z * z + w * w).sqrt() - 1.0).abs() < 1e-5);
            let c = [y, -x, 0.0];
            let cc = [y * c[2] - z * c[1], z * c[0] - x * c[2], x * c[1] - y * c[0]];
            let f: Vec<f32> = (0..3).map(|k| [0.0, 0.0, 1.0][k] + 2.0 * w * c[k] + 2.0 * cc[k]).collect();
            assert!((0..3).all(|k| (f[k] - h[k]).abs() < 1e-5), "{h:?} -> {f:?}");
        }
    }

    #[test]
    fn a_start_stands_on_its_ground_within_the_discs_range() {
        let ground = flat(5.0);
        let cages = [&ground];
        assert_eq!(first_surface_from_above(&cages, [5.0, 6.0, 5.0]), Some(5.0));
        assert_eq!(first_surface_from_above(&cages, [15.0, 6.0, 5.0]), None);
        assert_eq!(first_surface_from_above(&cages, [5.0, -300.0, 5.0]), None);
        assert_eq!(ground_refused([5.0, 6.0, 5.0], Some(5.0)), None);
        assert_eq!(ground_refused([5.0, 4.7, 5.0], Some(5.0)), None);
        assert!(ground_refused([5.0, 4.5, 5.0], Some(5.0)).is_some_and(|w| w.contains("in the ground")));
        assert!(ground_refused([5.0, 160.0, 5.0], Some(5.0)).is_some_and(|w| w.contains("above")));
        assert!(ground_refused([5.0, 6.0, 5.0], None).is_some());
    }

    #[test]
    fn a_start_lies_strictly_in_an_in_bounds_cell() {
        let grid = SpdtFile {
            kind: SpdtKind::Boundary,
            type_name: "snowboun".into(),
            version: 0,
            bbox_min: [0.0, 0.0, 0.0],
            bbox_max: [20.0, 0.0, 20.0],
            width: 2,
            height: 2,
            cells: SpdtCells::Boundary(vec![0, 0x8000, 0x4000, 0x0123]),
        };
        assert!(strictly_in_bounds(&grid, [5.0, 0.0, 5.0]));
        assert!(strictly_in_bounds(&grid, [15.0, 0.0, 15.0]));
        assert!(!strictly_in_bounds(&grid, [15.0, 0.0, 5.0]));
        assert!(!strictly_in_bounds(&grid, [5.0, 0.0, 15.0]));
        assert!(!strictly_in_bounds(&grid, [-0.5, 0.0, 5.0]));
        assert!(!strictly_in_bounds(&grid, [20.0, 0.0, 15.0]));
    }

    #[test]
    fn an_events_start_reads_as_two_triples() {
        let t: toml::Table = "start = { position = [1.0, 2, 3.5], heading = [0.0, 0.0, 1.0] }".parse().unwrap();
        assert_eq!(start_of(&t), Some(([1.0, 2.0, 3.5], [0.0, 0.0, 1.0])));
        let t: toml::Table = "start = { position = [1.0, 2.0], heading = [0.0, 0.0, 1.0] }".parse().unwrap();
        assert_eq!(start_of(&t), None);
    }
}
