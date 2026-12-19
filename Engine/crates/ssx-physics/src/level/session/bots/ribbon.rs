use std::collections::VecDeque;

use glam::{Vec3, Vec4};
use ssx_formats::vmx;
use ssx_lua::game::events::{CROSSED_FINISH_LINE, RACE_ENDED, RACE_STARTED};

pub const KEYS: usize = 4;
pub const SAMPLES: usize = 128;
pub const SAMPLE_STEP_S: f32 = f32::from_bits(0x3DCC_CCCD);
pub const RECORD_POINTS: usize = 0x80;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub position: Vec3,
    pub time: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ribbon {
    keys: VecDeque<Key>,
    samples: VecDeque<Vec3>,
    cursor: f32,
}

impl Ribbon {
    pub fn add_point(&mut self, time: f32, position: Vec3) {
        if self.keys.is_empty() {
            self.cursor = time;
        }
        if self.keys.len() == KEYS {
            self.keys.pop_front();
        }
        self.keys.push_back(Key { position, time });
        if self.keys.len() <= 1 {
            return;
        }
        let keys: Vec<Key> = self.keys.iter().copied().collect();
        let mut cache = 0;
        while self.cursor < time {
            if let Some(p) = spline_at(&keys, self.cursor, &mut cache) {
                if self.samples.len() == SAMPLES {
                    self.samples.pop_front();
                }
                self.samples.push_back(p);
            }
            self.cursor += SAMPLE_STEP_S;
        }
    }

    pub fn points(&self, n: usize) -> Vec<Vec3> {
        let Some(newest) = self.keys.back().filter(|_| n > 0) else { return Vec::new() };
        let skip = self.samples.len().saturating_sub(n - 1);
        self.samples.iter().skip(skip).copied().chain(std::iter::once(newest.position)).collect()
    }

    pub fn keys(&self) -> impl Iterator<Item = &Key> {
        self.keys.iter()
    }

    pub fn samples(&self) -> impl Iterator<Item = &Vec3> {
        self.samples.iter()
    }

    pub fn cursor(&self) -> f32 {
        self.cursor
    }
}

fn spline_at(keys: &[Key], t: f32, cache: &mut usize) -> Option<Vec3> {
    let (first, last) = (keys.first()?, keys.len() - 1);
    if t <= first.time {
        return Some(first.position);
    }
    while *cache != 0 && keys[*cache].time > t {
        *cache -= 1;
    }
    let Some(i) = (*cache..keys.len()).find(|&i| t < keys[i].time) else {
        return (keys[last].time <= t).then_some(keys[last].position);
    };
    *cache = i;
    let p1 = keys[i.saturating_sub(1)];
    let p0 = keys[i.saturating_sub(2)];
    let p2 = keys[i];
    let p3 = keys[(i + 1).min(last)];
    Some(hermite(t, p0, p1, p2, p3))
}

fn hermite(t: f32, p0: Key, p1: Key, p2: Key, p3: Key) -> Vec3 {
    let s = (t - p1.time) / (p2.time - p1.time);
    let s2 = s * s;
    let s3 = s2 * s;
    let h00 = s3.mul_add(2.0, -(s2 * 3.0)) + 1.0;
    let h01 = (-(s.mul_add(2.0, -3.0)) * s) * s;
    let h10 = -(s2.mul_add(2.0, -s3)) + s;
    let h11 = s3 - s2;
    let half = 0.5f32;
    let lane = |k: usize| {
        let (a, b, c, d) = (p0.position[k], p1.position[k], p2.position[k], p3.position[k]);
        let m1 = vmx::mul(vmx::sub(c, a), half);
        let m2 = vmx::mul(vmx::sub(d, b), half);
        let acc = vmx::madd(b, h00, vmx::mul(c, h01));
        let acc = vmx::madd(m1, h10, acc);
        vmx::madd(m2, h11, acc)
    };
    Vec3::new(lane(0), lane(1), lane(2))
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RibbonTrack {
    racing: bool,
    time: f32,
}

impl RibbonTrack {
    pub fn update(&mut self, flags: [bool; 3], dt: f32, at: Vec3, ribbon: &mut Ribbon) -> bool {
        if !self.advance(flags, dt) {
            return false;
        }
        ribbon.add_point(self.time, at);
        true
    }

    pub fn advance(&mut self, flags: [bool; 3], dt: f32) -> bool {
        let finished = flags[CROSSED_FINISH_LINE] || flags[RACE_ENDED];
        if self.racing && finished {
            self.racing = false;
        } else if !self.racing && flags[RACE_STARTED] && !finished {
            *self = Self { racing: true, time: 0.0 };
        }
        if !self.racing || dt <= 0.0 {
            return false;
        }
        self.time += dt;
        true
    }

    pub fn time(&self) -> f32 {
        self.time
    }

    pub fn racing(&self) -> bool {
        self.racing
    }
}

pub fn tint_colour(tint: u32, alpha: f32) -> Vec4 {
    let b = tint.to_be_bytes();
    let k = f32::from_bits(0x3B80_8081);
    Vec4::new(f32::from(b[3]) * k, f32::from(b[2]) * k, f32::from(b[1]) * k, alpha)
}

pub fn ribbon_visible(flag: bool, alpha: f32) -> bool {
    flag && !(-super::RACER_ALPHA_DRAWN_ABOVE..=super::RACER_ALPHA_DRAWN_ABOVE).contains(&alpha)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RibbonRecord {
    pub visible: bool,
    pub points: Vec<Vec3>,
    pub colour: Vec4,
}

impl RibbonRecord {
    pub fn interpolated(a: &Self, b: &Self, t: f32) -> Self {
        let from = if t < 0.5 { a } else { b };
        let colour = if a.points.len() == b.points.len() {
            let lane = |k: usize| vmx::madd(vmx::sub(b.colour[k], a.colour[k]), t, a.colour[k]);
            Vec4::new(lane(0), lane(1), lane(2), lane(3))
        } else {
            from.colour
        };
        Self { visible: from.visible, points: from.points.clone(), colour }
    }
}

pub const RADIUS_FROM_M: f32 = 50.0;
pub const RADIUS_OVER_M: f32 = 950.0;
pub const RADIUS_NEAR: f32 = f32::from_bits(0x3DCC_CCCD);
pub const RADIUS_FAR: f32 = 1.5;
pub const SIDES: usize = 6;
pub const VERTICES: usize = SIDES * RECORD_POINTS;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TubeVertex {
    pub position: Vec3,
    pub direction: Vec3,
    pub colour: Vec4,
}

fn lanes(f: impl Fn(usize) -> f32) -> Vec3 {
    Vec3::new(f(0), f(1), f(2))
}

pub fn hexagon() -> [Vec3; SIDES] {
    let angle = vmx::mul(f32::from_bits(0x3E2A_AAAB), vmx::mul(1.0, f32::from_bits(0x40C9_0FDB)));
    let (s, c) = vmx::sin_cos(angle);
    let (ax, ay, az) = (0.0, 0.0, 1.0);
    let c1 = vmx::sub(1.0, c);
    let (v10, v9, v8) = (vmx::mul(c1, ax), vmx::mul(c1, ay), vmx::mul(c1, az));
    let (v6, v5, v4) = (vmx::mul(s, az), vmx::mul(s, ay), vmx::mul(s, ax));
    let row0 = [vmx::madd(v10, ax, c), vmx::madd(v10, ay, v6), vmx::sub(vmx::mul(v10, az), v5)];
    let row1 = [vmx::sub(vmx::mul(v9, ax), v6), vmx::madd(v9, ay, c), vmx::madd(v9, az, v4)];
    let row2 = [vmx::madd(v8, ax, v5), vmx::sub(vmx::mul(v8, ay), v4), vmx::madd(v8, az, c)];
    let turn = |o: Vec3| lanes(|k| vmx::madd(row2[k], o.z, vmx::madd(row1[k], o.y, vmx::mul(row0[k], o.x))));
    let mut out = [Vec3::ZERO; SIDES];
    let mut o = Vec3::Y;
    for slot in &mut out {
        o = turn(o);
        *slot = o;
    }
    out
}

pub fn tube(points: &[Vec3], camera: Vec3, hexagon: &[Vec3; SIDES]) -> Vec<TubeVertex> {
    let mut out = Vec::new();
    TubeBuilder::new(*hexagon).build(points, camera, &mut out);
    out
}

const SHIFT_SEARCH: usize = 8;

#[derive(Clone, Copy, Debug)]
struct PointDirections {
    key: [Vec3; 3],
    directions: [Vec3; SIDES],
}

// PORT(choice): a point's six directions (two thirds of the tube's vector operations: T, B, N and the hexagon's
// combinations) depend only on its neighbours, and between two samples (0.1 s) only the record's newest key moves, so
// they are taken from the last frame where the point and both neighbours are bit-for-bit the same and computed again
// elsewhere; the radius and the positions (the camera's) are computed every frame. The vertices are the bits of the
// full computation (tested over a moving, shifting ribbon). The console computed every point each frame
// (`RibbonRenderObj` 0x82FC8810).
#[derive(Clone, Debug)]
pub struct TubeBuilder {
    hexagon: [Vec3; SIDES],
    last: Vec<PointDirections>,
    next: Vec<PointDirections>,
    computed: usize,
}

impl TubeBuilder {
    pub fn new(hexagon: [Vec3; SIDES]) -> Self {
        Self { hexagon, last: Vec::new(), next: Vec::new(), computed: 0 }
    }

    pub fn computed(&self) -> usize {
        self.computed
    }

    pub fn build(&mut self, points: &[Vec3], camera: Vec3, out: &mut Vec<TubeVertex>) {
        out.clear();
        self.computed = 0;
        let n = points.len();
        if n <= 1 {
            self.last.clear();
            return;
        }
        let mut ends = (0.0f32, (n - 1) as f32 * SAMPLE_STEP_S);
        let shift = self.last.iter().take(SHIFT_SEARCH).position(|c| same_bits(c.key[1], points[0])).unwrap_or(0);
        self.next.clear();
        out.reserve(SIDES * n);
        for (i, &p) in points.iter().enumerate() {
            let fade = vmx::mul(vmx::min(ends.0, 1.0), vmx::min(ends.1, 1.0));
            let key = [points[i.saturating_sub(1)], p, points[(i + 1).min(n - 1)]];
            let directions = match self.last.get(i + shift) {
                Some(c) if c.key.iter().zip(&key).all(|(a, b)| same_bits(*a, *b)) => c.directions,
                _ => {
                    self.computed += 1;
                    directions(key[0], key[2], &self.hexagon)
                }
            };
            self.next.push(PointDirections { key, directions });
            ring(out, p, &directions, fade, camera);
            ends = (vmx::add(ends.0, SAMPLE_STEP_S), vmx::add(ends.1, -SAMPLE_STEP_S));
        }
        std::mem::swap(&mut self.last, &mut self.next);
    }
}

fn ring(out: &mut Vec<TubeVertex>, p: Vec3, directions: &[Vec3; SIDES], fade: f32, camera: Vec3) {
    let inv = vmx::recip(RADIUS_OVER_M);
    let span = vmx::sub(RADIUS_FAR, RADIUS_NEAR);
    let to_camera = lanes(|k| vmx::sub(p[k], camera[k]));
    let d2 = vmx::dot3(to_camera.to_array(), to_camera.to_array());
    let d = if vmx::eq(0.0, d2) { 0.0 } else { vmx::mul(d2, vmx::rsqrte(d2)) };
    let s = vmx::min(1.0, vmx::max(0.0, vmx::mul(inv, vmx::sub(d, RADIUS_FROM_M))));
    let radius = vmx::madd(span, s, RADIUS_NEAR);
    for &dir in directions {
        let position = lanes(|k| vmx::madd(dir[k], radius, p[k]));
        out.push(TubeVertex { position, direction: dir, colour: Vec4::new(1.0, 1.0, 1.0, fade) });
    }
}

fn same_bits(a: Vec3, b: Vec3) -> bool {
    a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits)
}

fn directions(prev: Vec3, next: Vec3, hexagon: &[Vec3; SIDES]) -> [Vec3; SIDES] {
    let tu = lanes(|k| vmx::sub(next[k], prev[k]));
    let ti = vmx::rsqrt(vmx::dot3(tu.to_array(), tu.to_array()));
    let t = lanes(|k| vmx::mul(tu[k], ti));
    let b = unit(cross(t, Vec3::Y));
    let nn = cross(t, b);
    hexagon.map(|o| lanes(|k| vmx::madd(t[k], o.z, vmx::madd(nn[k], o.y, vmx::mul(b[k], o.x)))))
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    let (ay, by) = (Vec3::new(a.y, a.z, a.x), Vec3::new(b.y, b.z, b.x));
    let c = lanes(|k| vmx::nmsub(ay[k], b[k], vmx::mul(a[k], by[k])));
    Vec3::new(c.y, c.z, c.x)
}

fn unit(v: Vec3) -> Vec3 {
    let k = vmx::rsqrt(vmx::dot3(v.to_array(), v.to_array()));
    lanes(|i| vmx::mul(v[i], k))
}

pub fn tube_indices(points: usize) -> Vec<u16> {
    segment_indices(points.saturating_sub(1).min(RECORD_POINTS - 1))
}

fn segment_indices(segments: usize) -> Vec<u16> {
    let mut out = Vec::with_capacity(segments * SIDES * 6);
    for r in 0..segments {
        for k in 0..SIDES {
            let base = SIDES * r;
            let (a, b) = ((base + k) as u16, (base + (k + 1) % SIDES) as u16);
            let six = SIDES as u16;
            out.extend_from_slice(&[a, b, b + six, a, b + six, a + six]);
        }
    }
    out
}

pub mod smooth;

#[cfg(test)]
mod tests;
