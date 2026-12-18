use std::collections::HashMap;
use std::sync::Arc;

use glam::Vec3;

use super::track::Point;
use super::{Finding, Measure, RiderValidation};

// PORT(choice): 0.10 m. Honest runs measured 0.000 m at most in 886 checks (ride_sim's runs into a container and along
// a train track's rail on rockies0704 replayed offline, 102 and 49; the loopback's 13 runs of two riders, the rail
// ground and the container hit, 735): the correction sweeps keep the rider's point off a prop's faces, so a chord
// between two of its points stays outside but where it cuts a bend round an edge, which 0.10 m leaves room for. Runs
// edited to ride through measured 13.35 m (the container) and 3.77 m (the rail) at their deepest, 0.103 to 0.236 m
// where their chords enter at an edge. The original has no validation.
pub const PROP_DEPTH_MARGIN_M: f32 = 0.10;
const DEPTH_SPACING_M: f32 = 0.01;
const DEPTH_POINTS: usize = 64;
const SAME_CROSSING_M: f32 = 1e-4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enclosure {
    Solid,
    Closed,
    Open,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShapePiece {
    pub enclosure: Enclosure,
    pub triangles: Vec<[Vec3; 3]>,
    pub rim: Vec<[Vec3; 2]>,
}

fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

pub fn shape_pieces(triangles: &[[Vec3; 3]]) -> Vec<ShapePiece> {
    let mut ids: HashMap<[u32; 3], u32> = HashMap::new();
    let mut corners: Vec<Vec3> = Vec::new();
    let mut id = |c: Vec3| {
        let key = c.to_array().map(|v| if v == 0.0 { 0u32 } else { v.to_bits() });
        *ids.entry(key).or_insert_with(|| {
            corners.push(c);
            (corners.len() - 1) as u32
        })
    };
    let indexed: Vec<[u32; 3]> = triangles.iter().map(|t| t.map(&mut id)).collect();
    let kept: Vec<usize> = (0..indexed.len())
        .filter(|&i| {
            let [a, b, c] = indexed[i];
            a != b && b != c && a != c
        })
        .collect();
    let mut edges: HashMap<(u32, u32), (u32, i32, usize)> = HashMap::new();
    let mut parent: Vec<usize> = (0..indexed.len()).collect();
    for &i in &kept {
        for k in 0..3 {
            let (a, b) = (indexed[i][k], indexed[i][(k + 1) % 3]);
            let e = edges.entry((a.min(b), a.max(b))).or_insert((0, 0, i));
            e.0 += 1;
            e.1 += if a < b { 1 } else { -1 };
            let (ra, rb) = (root(&mut parent, e.2), root(&mut parent, i));
            parent[ra] = rb;
        }
    }
    let mut pieces: Vec<(usize, Vec<usize>)> = Vec::new();
    for &i in &kept {
        let r = root(&mut parent, i);
        match pieces.iter_mut().find(|(k, _)| *k == r) {
            Some((_, list)) => list.push(i),
            None => pieces.push((r, vec![i])),
        }
    }
    let mut rims: HashMap<usize, Vec<[Vec3; 2]>> = HashMap::new();
    let mut wound: HashMap<usize, bool> = HashMap::new();
    let mut closed: HashMap<usize, bool> = HashMap::new();
    for (&(a, b), &(count, runs, first)) in &edges {
        let r = root(&mut parent, first);
        if count % 2 == 1 {
            rims.entry(r).or_default().push([corners[a as usize], corners[b as usize]]);
            closed.insert(r, false);
        }
        if count != 2 || runs != 0 {
            wound.insert(r, false);
        }
    }
    pieces
        .into_iter()
        .map(|(r, list)| {
            let mut tris: Vec<[Vec3; 3]> = list.iter().map(|&i| indexed[i].map(|c| corners[c as usize])).collect();
            let volume: f64 = tris
                .iter()
                .map(|t| {
                    let [a, b, c] = t.map(|v| v.as_dvec3());
                    a.dot(b.cross(c))
                })
                .sum();
            let enclosure = match (closed.get(&r).copied().unwrap_or(true), wound.get(&r).copied().unwrap_or(true)) {
                (true, true) if volume != 0.0 => Enclosure::Solid,
                (true, _) => Enclosure::Closed,
                (false, _) => Enclosure::Open,
            };
            if enclosure == Enclosure::Solid && volume < 0.0 {
                for t in &mut tris {
                    t.swap(1, 2);
                }
            }
            ShapePiece { enclosure, triangles: tris, rim: rims.remove(&r).unwrap_or_default() }
        })
        .collect()
}

const CHUNK: usize = 128;

#[derive(Clone, Debug, PartialEq)]
struct Chunk {
    lo: Vec3,
    hi: Vec3,
    triangles: Vec<[Vec3; 3]>,
}

fn bounds<'a>(points: impl Iterator<Item = &'a Vec3>) -> (Vec3, Vec3) {
    points.fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), c| (lo.min(*c), hi.max(*c)))
}

#[derive(Clone, Debug, PartialEq)]
pub struct SolidPiece {
    enclosure: Enclosure,
    lo: Vec3,
    hi: Vec3,
    chunks: Vec<Chunk>,
    rim: Vec<[Vec3; 2]>,
}

impl SolidPiece {
    pub fn new(enclosure: Enclosure, triangles: Vec<[Vec3; 3]>, rim: Vec<[Vec3; 2]>) -> Self {
        let chunks: Vec<Chunk> = triangles
            .chunks(CHUNK)
            .map(|c| {
                let (lo, hi) = bounds(c.iter().flatten());
                Chunk { lo, hi, triangles: c.to_vec() }
            })
            .collect();
        let (lo, hi) = bounds(chunks.iter().flat_map(|c| [&c.lo, &c.hi]));
        Self { enclosure, lo, hi, chunks, rim }
    }

    fn crossings(&self, a: Vec3, d: Vec3, (lo, hi): (Vec3, Vec3), len: f32) -> Vec<(f32, i32)> {
        let mut out: Vec<(f32, i32)> = Vec::new();
        for c in self.chunks.iter().filter(|c| boxes_meet(lo, hi, c.lo, c.hi)) {
            out.extend(c.triangles.iter().filter_map(|t| crossing(a, d, t)));
        }
        out.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        let same = SAME_CROSSING_M / len;
        out.dedup_by(|y, x| y.1 == x.1 && (y.0 - x.0).abs() <= same);
        out
    }

    fn rim_distance(&self, p: Vec3) -> f32 {
        self.rim.iter().map(|&[a, b]| point_segment_distance(p, a, b)).fold(f32::INFINITY, f32::min)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PropSolid {
    pub prop: u32,
    pub from: u32,
    pub until: Option<u32>,
    lo: Vec3,
    hi: Vec3,
    pieces: Vec<SolidPiece>,
}

impl PropSolid {
    pub fn new(prop: u32, from: u32, until: Option<u32>, pieces: Vec<SolidPiece>) -> Self {
        let (lo, hi) = bounds(pieces.iter().flat_map(|p| [&p.lo, &p.hi]));
        Self { prop, from, until, lo, hi, pieces }
    }

    pub fn depth(&self, a: Vec3, b: Vec3) -> Option<f32> {
        let (lo, hi) = (a.min(b), a.max(b));
        if !boxes_meet(lo, hi, self.lo, self.hi) {
            return None;
        }
        let d = b - a;
        let len = d.length();
        if len.is_nan() || len <= 0.0 {
            return Some(0.0);
        }
        let mut deepest = 0.0f32;
        for piece in self.pieces.iter().filter(|p| boxes_meet(lo, hi, p.lo, p.hi)) {
            let cs = piece.crossings(a, d, (lo, hi), len);
            if cs.is_empty() {
                continue;
            }
            let stretch = |t0: f32, t1: f32| self.deepest(a, d, (t0, t1), len);
            let depth = match piece.enclosure {
                Enclosure::Solid => {
                    let least = cs
                        .iter()
                        .scan(0i32, |n, c| {
                            *n += c.1;
                            Some(*n)
                        })
                        .min()
                        .unwrap_or(0)
                        .min(0);
                    let (mut inside, mut at, mut most) = (-least, 0.0f32, 0.0f32);
                    for &(t, s) in cs.iter().chain(std::iter::once(&(1.0, 0))) {
                        if inside > 0 {
                            most = most.max(stretch(at, t));
                        }
                        inside += s;
                        at = t;
                    }
                    most
                }
                Enclosure::Closed => {
                    let mut bounds_at: Vec<f32> = cs.iter().map(|c| c.0).collect();
                    bounds_at.push(1.0);
                    let outside_first = bounds_at.windows(2).step_by(2).map(|w| stretch(w[0], w[1]));
                    let mut from_start = vec![0.0f32];
                    from_start.extend(cs.iter().map(|c| c.0));
                    from_start.push(1.0);
                    let inside_first = from_start.windows(2).step_by(2).map(|w| stretch(w[0], w[1]));
                    outside_first.fold(0.0, f32::max).min(inside_first.fold(0.0, f32::max))
                }
                Enclosure::Open => {
                    let rim = |t: f32| piece.rim_distance(a + d * t);
                    let ts: Vec<f32> = cs.iter().map(|c| c.0).collect();
                    let from_first = ts.chunks(2).map(|w| if let [t0, t1] = w { stretch(*t0, *t1) } else { rim(w[0]) });
                    let (first, rest) = (ts[0], &ts[1..]);
                    let after_first =
                        rest.chunks(2).map(|w| if let [t0, t1] = w { stretch(*t0, *t1) } else { rim(w[0]) });
                    let paired = from_first.fold(0.0, f32::max);
                    let alone = after_first.fold(rim(first), f32::max);
                    paired.min(alone)
                }
            };
            deepest = deepest.max(depth);
        }
        Some(deepest)
    }

    fn deepest(&self, a: Vec3, d: Vec3, (t0, t1): (f32, f32), len: f32) -> f32 {
        let n = (((t1 - t0) * len / DEPTH_SPACING_M).ceil() as usize).clamp(1, DEPTH_POINTS);
        let mut deepest = 0.0f32;
        for k in 0..n {
            let p = a + d * (t0 + (t1 - t0) * (k as f32 + 0.5) / n as f32);
            deepest = deepest.max(self.nearest(p));
        }
        deepest
    }

    fn nearest(&self, p: Vec3) -> f32 {
        let mut best = f32::INFINITY;
        for c in self.pieces.iter().flat_map(|q| &q.chunks) {
            let off = (c.lo - p).max(p - c.hi).max(Vec3::ZERO).length();
            if off >= best {
                continue;
            }
            for t in &c.triangles {
                best = best.min(point_triangle_distance(p, t));
            }
        }
        if best.is_finite() { best } else { 0.0 }
    }
}

fn boxes_meet(alo: Vec3, ahi: Vec3, blo: Vec3, bhi: Vec3) -> bool {
    alo.cmple(bhi).all() && blo.cmple(ahi).all()
}

fn crossing(a: Vec3, d: Vec3, t: &[Vec3; 3]) -> Option<(f32, i32)> {
    let (e1, e2) = (t[1] - t[0], t[2] - t[0]);
    let n = e1.cross(e2);
    let dn = d.dot(n);
    if dn.abs() <= f32::EPSILON * d.length() * n.length() {
        return None;
    }
    let s = (t[0] - a).dot(n) / dn;
    if !(0.0..=1.0).contains(&s) {
        return None;
    }
    let p = a + d * s - t[0];
    let (d11, d12, d22) = (e1.dot(e1), e1.dot(e2), e2.dot(e2));
    let (p1, p2) = (p.dot(e1), p.dot(e2));
    let den = d11 * d22 - d12 * d12;
    if den.is_nan() || den <= 0.0 {
        return None;
    }
    let v = (d22 * p1 - d12 * p2) / den;
    let w = (d11 * p2 - d12 * p1) / den;
    (v >= 0.0 && w >= 0.0 && v + w <= 1.0).then_some((s, if dn < 0.0 { 1 } else { -1 }))
}

fn point_segment_distance(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let l = ab.length_squared();
    let t = if l > 0.0 { ((p - a).dot(ab) / l).clamp(0.0, 1.0) } else { 0.0 };
    p.distance(a + ab * t)
}

fn point_triangle_distance(p: Vec3, t: &[Vec3; 3]) -> f32 {
    let [a, b, c] = *t;
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return p.distance(a);
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return p.distance(b);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return p.distance(a + ab * v);
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return p.distance(c);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return p.distance(a + ac * w);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return p.distance(b + (c - b) * w);
    }
    let den = va + vb + vc;
    if den.is_nan() || den.abs() <= 0.0 {
        return p.distance(a);
    }
    let (v, w) = (vb / den, vc / den);
    p.distance(a + ab * v + ac * w)
}

#[derive(Clone, Debug, Default)]
pub(super) struct RunProps {
    pub solids: Arc<[PropSolid]>,
    pub start: u32,
}

impl RiderValidation {
    pub fn props(&mut self, solids: Arc<[PropSolid]>, start: u32) {
        self.props = RunProps { solids, start };
    }

    pub(super) fn check_props(&mut self, a: &Point, p: &Point, out: &mut Vec<Finding>) {
        if self.props.solids.is_empty() {
            return;
        }
        let solids = Arc::clone(&self.props.solids);
        let start = f64::from(self.props.start);
        let h = self.horizon.max(0.0);
        for s in solids.iter() {
            let first = f64::from(s.from) - start + h;
            let last = s.until.map_or(f64::INFINITY, |u| f64::from(u) - start - 1.0 - h - self.frozen_ticks);
            if a.exec < first || p.exec >= last {
                continue;
            }
            let Some(depth) = s.depth(a.pos, p.pos) else { continue };
            self.finding(
                out,
                Measure::Prop,
                p.exec,
                f64::from(depth),
                f64::from(PROP_DEPTH_MARGIN_M),
                format!(
                    "the step from execution {:.0} to {:.0} ({:.2} to {:.2}) goes {depth:.3} m deep through prop {} \
                     (at most {PROP_DEPTH_MARGIN_M:.3} m)",
                    a.exec, p.exec, a.pos, p.pos, s.prop
                ),
            );
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
