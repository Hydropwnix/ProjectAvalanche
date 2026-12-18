use std::collections::{BTreeSet, HashMap};

use ssx_formats::subd::SubdMesh;

// PORT(choice): `seams` closes gaps of at most 10 cm between the drawn edges of two patches the data marks as
// neighbours (the cap set for round modevents2, 2026-12-11); each patch refined alone at the game's two levels, the
// open drawn-border gaps under 10 cm between marked neighbours measured 1 on the Intimidator, 8 on test_profile, 18 on
// snowjam and 4 on happiness, and those of 10 cm to 10 m (the unfinished data, left open) 1 824, 177, 872 and 492.
// The console draws the patches as they are.
pub const MAX_GAP: f32 = 0.10;

const CELL: f64 = 2.0;

pub fn neighbours(cages: &[&SubdMesh]) -> BTreeSet<(usize, usize)> {
    let mut ring: HashMap<[u32; 3], Vec<usize>> = HashMap::new();
    for (i, m) in cages.iter().enumerate() {
        let drawn = corners(m, false);
        for &v in corners(m, true).difference(&drawn) {
            ring.entry(key(m.vertices[v].position)).or_default().push(i);
        }
    }
    let mut out = BTreeSet::new();
    for (j, m) in cages.iter().enumerate() {
        for v in corners(m, false) {
            for &i in ring.get(&key(m.vertices[v].position)).into_iter().flatten() {
                if i != j {
                    out.insert((i.min(j), i.max(j)));
                }
            }
        }
    }
    out
}

fn corners(m: &SubdMesh, hidden: bool) -> BTreeSet<usize> {
    let faces = m.faces.iter().filter(|f| super::is_hidden_face(f.unk_a) == hidden);
    faces.flat_map(|f| m.face_vertices(f)).map(usize::from).filter(|&v| v < m.vertices.len()).collect()
}

fn key(p: [f32; 3]) -> [u32; 3] {
    p.map(|c| (c + 0.0).to_bits())
}

pub struct Patch<'a> {
    pub positions: &'a mut [[f32; 3]],
    pub triangles: &'a [u32],
    pub base: u32,
}

type Snap = (usize, u32, [f64; 3], (usize, usize));

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Closed {
    pub moved: usize,
    pub widest: f32,
}

struct Border {
    edges: Vec<[u32; 2]>,
    vertices: Vec<u32>,
}

impl Border {
    fn of(p: &Patch<'_>) -> Self {
        let mut count: HashMap<[u32; 2], u32> = HashMap::new();
        let n = p.positions.len() as u32;
        for t in p.triangles.as_chunks::<3>().0 {
            let l = t.map(|i| i.wrapping_sub(p.base));
            if l.iter().any(|&i| i >= n) {
                continue;
            }
            for k in 0..3 {
                let (a, b) = (l[k], l[(k + 1) % 3]);
                *count.entry([a.min(b), a.max(b)]).or_default() += 1;
            }
        }
        let mut edges: Vec<[u32; 2]> = count.into_iter().filter(|&(_, c)| c == 1).map(|(e, _)| e).collect();
        edges.sort_unstable();
        let mut vertices: Vec<u32> = edges.iter().flatten().copied().collect();
        vertices.sort_unstable();
        vertices.dedup();
        Border { edges, vertices }
    }
}

type Grid = HashMap<(i64, i64), Vec<(usize, usize)>>;

fn cell(x: f64, z: f64) -> (i64, i64) {
    ((x / CELL).floor() as i64, (z / CELL).floor() as i64)
}

fn grid(patches: &[Patch<'_>], borders: &[Border]) -> Grid {
    let grow = 2.0 * f64::from(MAX_GAP);
    let mut g = Grid::new();
    for (pi, (p, b)) in patches.iter().zip(borders).enumerate() {
        for (ei, e) in b.edges.iter().enumerate() {
            let [a, c] = e.map(|i| p.positions[i as usize].map(f64::from));
            let lo = cell(a[0].min(c[0]) - grow, a[2].min(c[2]) - grow);
            let hi = cell(a[0].max(c[0]) + grow, a[2].max(c[2]) + grow);
            for x in lo.0..=hi.0 {
                for z in lo.1..=hi.1 {
                    g.entry((x, z)).or_default().push((pi, ei));
                }
            }
        }
    }
    g
}

fn nearest(
    patches: &[Patch<'_>],
    borders: &[Border],
    g: &Grid,
    near: &[Vec<usize>],
    a: usize,
    v: u32,
) -> Option<(f64, [f64; 3], (usize, usize))> {
    let p = patches[a].positions[v as usize].map(f64::from);
    let mut best: Option<(f64, [f64; 3], (usize, usize))> = None;
    for &(pi, ei) in g.get(&cell(p[0], p[2])).into_iter().flatten() {
        if !near[a].contains(&pi) {
            continue;
        }
        let [s, e] = borders[pi].edges[ei].map(|i| patches[pi].positions[i as usize].map(f64::from));
        let q = closest_on_segment(p, s, e);
        let d = distance(p, q);
        if best.is_none_or(|(bd, _, _)| d < bd) {
            best = Some((d, q, (pi, ei)));
        }
    }
    best
}

fn distance(p: [f64; 3], q: [f64; 3]) -> f64 {
    (0..3).map(|k| (q[k] - p[k]).powi(2)).sum::<f64>().sqrt()
}

fn closest_on_segment(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let l2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
    let t = match l2 > 0.0 {
        true => (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1] + (p[2] - a[2]) * ab[2]) / l2).clamp(0.0, 1.0),
        false => 0.0,
    };
    [a[0] + ab[0] * t, a[1] + ab[1] * t, a[2] + ab[2] * t]
}

struct Sets(Vec<usize>);

impl Sets {
    fn root(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    fn join(&mut self, i: usize, j: usize) {
        let (a, b) = (self.root(i), self.root(j));
        self.0[a.max(b)] = a.min(b);
    }
}

pub fn close(patches: &mut [Patch<'_>], marks: &BTreeSet<(usize, usize)>) -> Closed {
    let mut near: Vec<Vec<usize>> = vec![Vec::new(); patches.len()];
    for &(i, j) in marks {
        if i < patches.len() && j < patches.len() && i != j {
            near[i].push(j);
            near[j].push(i);
        }
    }
    let borders: Vec<Border> = patches.iter().map(Border::of).collect();
    let cap = f64::from(MAX_GAP);
    let mut out = Closed::default();
    let ids: Vec<(usize, u32)> =
        borders.iter().enumerate().flat_map(|(a, b)| b.vertices.iter().map(move |&v| (a, v))).collect();
    let at = |patches: &[Patch<'_>], (a, v): (usize, u32)| patches[a].positions[v as usize].map(f64::from);
    let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, &id) in ids.iter().enumerate() {
        let p = at(patches, id);
        cells.entry(cell(p[0], p[2])).or_default().push(i);
    }
    let mut sets = Sets((0..ids.len()).collect());
    for (i, &(a, v)) in ids.iter().enumerate() {
        let p = at(patches, (a, v));
        let (cx, cz) = cell(p[0], p[2]);
        for (x, z) in (cx - 1..=cx + 1).flat_map(|x| (cz - 1..=cz + 1).map(move |z| (x, z))) {
            for &j in cells.get(&(x, z)).into_iter().flatten().filter(|&&j| j > i) {
                let (b, w) = ids[j];
                if a == b {
                    continue;
                }
                let d = distance(p, at(patches, (b, w)));
                if d == 0.0 || (d <= cap && near[a].contains(&b)) {
                    sets.join(i, j);
                }
            }
        }
    }
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..ids.len() {
        let r = sets.root(i);
        groups.entry(r).or_default().push(i);
    }
    let mut grouped = vec![false; ids.len()];
    let mut moves: Vec<(usize, u32, [f64; 3])> = Vec::new();
    for members in groups.values().filter(|m| m.len() > 1) {
        for &i in members {
            grouped[i] = true;
        }
        let ps: Vec<[f64; 3]> = members.iter().map(|&i| at(patches, ids[i])).collect();
        let mut owners: Vec<usize> = members.iter().map(|&i| ids[i].0).collect();
        owners.sort_unstable();
        owners.dedup();
        if owners.len() != members.len() || ps.iter().all(|p| *p == ps[0]) {
            continue;
        }
        let n = ps.len() as f64;
        let mean = [0, 1, 2].map(|k| ps.iter().map(|p| p[k]).sum::<f64>() / n);
        if ps.iter().any(|&p| distance(p, mean) > cap) {
            continue;
        }
        for (&i, &p) in members.iter().zip(&ps) {
            let widest = ps.iter().map(|&q| distance(p, q)).fold(0.0, f64::max);
            out.widest = out.widest.max(widest as f32);
            if p != mean {
                moves.push((ids[i].0, ids[i].1, mean));
            }
        }
    }
    for &(a, v, m) in &moves {
        patches[a].positions[v as usize] = m.map(|c| c as f32);
    }
    out.moved = moves.len();
    let g = grid(patches, &borders);
    let mut snaps: Vec<Snap> = Vec::new();
    for (i, &(a, v)) in ids.iter().enumerate() {
        if grouped[i] || near[a].is_empty() {
            continue;
        }
        if let Some((d, q, e)) = nearest(patches, &borders, &g, &near, a, v).filter(|&(d, _, _)| d > 0.0 && d <= cap) {
            out.widest = out.widest.max(d as f32);
            snaps.push((a, v, q, e));
        }
    }
    let snapping: std::collections::HashSet<(usize, u32)> = snaps.iter().map(|&(a, v, _, _)| (a, v)).collect();
    for &(a, v, q, (pi, ei)) in &snaps {
        if borders[pi].edges[ei].iter().any(|&w| snapping.contains(&(pi, w))) {
            continue;
        }
        patches[a].positions[v as usize] = q.map(|c| c as f32);
        out.moved += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ssx_formats::subd::{SubdFace, SubdVertex};

    fn cage(x0: f32, quads: &[(f32, bool)]) -> SubdMesh {
        let mut xs = vec![x0];
        for (w, _) in quads {
            xs.push(xs.last().copied().unwrap_or(x0) + w);
        }
        let v = |x: f32, z: f32| SubdVertex { position: [x, 0.0, z], attributes: [0.0; 8] };
        let vertices: Vec<SubdVertex> = xs.iter().flat_map(|&x| [v(x, 0.0), v(x, 1.0)]).collect();
        let mut edges: Vec<[u16; 2]> = Vec::new();
        let mut faces = Vec::new();
        for (k, (_, hidden)) in quads.iter().enumerate() {
            let k = k as u16;
            let e0 = edges.len() as u16;
            edges.extend([[2 * k, 2 * k + 2], [2 * k + 2, 2 * k + 3], [2 * k + 3, 2 * k + 1], [2 * k + 1, 2 * k]]);
            faces.push(SubdFace { unk_a: u8::from(*hidden), reversed_mask: 0, edges: (e0..e0 + 4).collect() });
        }
        let n = faces.len();
        SubdMesh {
            version: 0xEA00_0006,
            unk_header: [0x20, 1, 2],
            vertices,
            edges,
            faces,
            unk_face_flags: vec![0; n],
            unk_tail: [0, 0xFFFF],
        }
    }

    fn drawn(m: &SubdMesh) -> (Vec<[f32; 3]>, Vec<u32>) {
        let positions = m.vertices.iter().map(|v| v.position).collect();
        let mut tris = Vec::new();
        for f in m.faces.iter().filter(|f| !crate::terrain::is_hidden_face(f.unk_a)) {
            let l: Vec<u32> = m.face_vertices(f).map(u32::from).collect();
            tris.extend([l[0], l[1], l[2], l[0], l[2], l[3]]);
        }
        (positions, tris)
    }

    fn run(gap: f32, ring: bool) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Closed) {
        let b = cage(1.0 + gap, &[(1.0, false)]);
        let a = match ring {
            true => cage(0.0, &[(1.0, false), (gap, true), (1.0, true)]),
            false => cage(0.0, &[(1.0, false)]),
        };
        let marks = neighbours(&[&a, &b]);
        assert_eq!(marks.contains(&(0, 1)), ring);
        let ((mut pa, ta), (mut pb, tb)) = (drawn(&a), drawn(&b));
        let mut patches = [
            Patch { positions: &mut pa, triangles: &ta, base: 0 },
            Patch { positions: &mut pb, triangles: &tb, base: 0 },
        ];
        let closed = close(&mut patches, &marks);
        (pa, pb, closed)
    }

    #[test]
    fn a_gap_between_marked_neighbours_closes_in_the_middle() {
        let (a, b, closed) = run(0.05, true);
        assert_eq!(closed.moved, 4);
        assert!((closed.widest - 0.05).abs() < 1e-6);
        for (p, q) in [(a[2], b[0]), (a[3], b[1])] {
            assert!((p[0] - 1.025).abs() < 1e-6 && (q[0] - 1.025).abs() < 1e-6, "{p:?} {q:?}");
        }
        assert_eq!((a[0][0], b[2][0]), (0.0, 1.0 + 0.05 + 1.0));
    }

    #[test]
    fn a_wider_gap_or_an_unmarked_pair_stays_open() {
        for (gap, ring) in [(0.2, true), (0.05, false)] {
            let (a, b, closed) = run(gap, ring);
            assert_eq!(closed, Closed::default(), "gap {gap} ring {ring}");
            assert_eq!((a[2][0], b[0][0]), (1.0, 1.0 + gap));
        }
    }

    #[test]
    fn three_patches_at_a_corner_meet_in_one_point() {
        let a = cage(0.0, &[(1.0, false), (0.05, true), (1.0, true)]);
        let b = cage(1.05, &[(1.0, false)]);
        let mut c = cage(0.0, &[(1.0, false)]);
        for v in &mut c.vertices {
            v.position[2] += 1.0;
        }
        let marks = neighbours(&[&a, &b, &c]);
        assert_eq!(marks, BTreeSet::from([(0, 1)]));
        let ((mut pa, ta), (mut pb, tb), (mut pc, tc)) = (drawn(&a), drawn(&b), drawn(&c));
        let mut patches = [
            Patch { positions: &mut pa, triangles: &ta, base: 0 },
            Patch { positions: &mut pb, triangles: &tb, base: 0 },
            Patch { positions: &mut pc, triangles: &tc, base: 0 },
        ];
        let closed = close(&mut patches, &marks);
        assert_eq!((pa[3], pc[2]), (pb[1], pb[1]));
        assert!((pb[1][0] - (1.0 + 1.0 + 1.05) / 3.0).abs() < 1e-6, "{:?}", pb[1]);
        assert_eq!(pa[2], pb[0]);
        assert!((pa[2][0] - 1.025).abs() < 1e-6);
        assert_eq!(closed.moved, 5);
    }

    #[test]
    fn only_the_rings_outer_corners_mark_a_neighbour() {
        let a = cage(0.0, &[(1.0, false), (1.0, true)]);
        let b = cage(1.0, &[(0.5, false)]);
        assert!(neighbours(&[&a, &b]).is_empty());
        let b = cage(1.0, &[(1.0, false)]);
        assert_eq!(neighbours(&[&a, &b]), BTreeSet::from([(0, 1)]));
    }
}
