use std::collections::VecDeque;

use glam::{Vec3, Vec4};
use ssx_formats::vmx;
use ssx_lua::game::events::{CROSSED_FINISH_LINE, RACE_ENDED, RACE_STARTED};

pub const TRAIL_S: f32 = 12.7;
pub const RECORD_POINTS: usize = 512;
pub const SPACING_S: f32 = f32::from_bits(0x3DCC_CCCD);
pub const HEAD_S: f32 = 0.5;
const HEAD_REACH_M: f32 = 5.0;
const STRAIGHT_COS: f32 = 0.999_4;
const SAME_PLACE_M: f32 = 0.01;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TrailPoint {
    pub position: Vec3,
    pub time: f32,
}

// PORT(choice): the trail keeps the console's length (its 127 samples 0.1 s apart) but takes its points from the
// replay's curve 60 times a second, and drops those on a straight stretch: a point stays where the path turns by more
// than 2°, and at least every 0.1 s. The console joined its 0.1 s samples of the rider's straight-line path by straight
// tube segments, which bent by 15° at the 95th percentile and 30° at the 99th over 61 disc replays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ribbon {
    points: VecDeque<TrailPoint>,
}

impl Ribbon {
    pub fn add_point(&mut self, time: f32, position: Vec3) {
        let new = TrailPoint { position, time };
        let n = self.points.len();
        if n >= 3 && !self.bends(self.points[n - 3], self.points[n - 2], new) {
            self.points.pop_back();
        }
        self.points.push_back(new);
        while self.points.len() > RECORD_POINTS
            || self.points.get(1).is_some_and(|second| second.time < time - TRAIL_S - SPACING_S)
        {
            self.points.pop_front();
        }
    }

    fn bends(&self, before: TrailPoint, kept: TrailPoint, new: TrailPoint) -> bool {
        if new.time - kept.time > SPACING_S {
            return true;
        }
        let (a, b) = (kept.position - before.position, new.position - kept.position);
        let lengths = a.length() * b.length();
        lengths > SAME_PLACE_M * SAME_PLACE_M && a.dot(b) < STRAIGHT_COS * lengths
    }

    pub fn cut(&mut self) {
        self.points.clear();
    }

    pub fn points(&self) -> impl ExactSizeIterator<Item = &TrailPoint> {
        self.points.iter()
    }

    // PORT(choice): the trail's head lies on the drawn rider: the rider rides the straight line between two samples,
    // the trail the curve, so the newest half second eases from the one to the other. Without a rider to follow (the
    // track has stopped at the finish, the rider across a jump of the replay) the head stays on the curve.
    pub fn drawn(&self, now: f32, rider: Option<Vec3>, out: &mut Vec<TrailPoint>) {
        out.clear();
        let tail = now - TRAIL_S;
        let i = self.points.partition_point(|p| p.time <= now);
        let at = |t: f32, i: usize| match (i.checked_sub(1).and_then(|k| self.points.get(k)), self.points.get(i)) {
            (Some(a), Some(b)) => a.position.lerp(b.position, (t - a.time) / (b.time - a.time).max(f32::EPSILON)),
            (Some(p), None) | (None, Some(p)) => p.position,
            (None, None) => Vec3::ZERO,
        };
        if i == 0 {
            return;
        }
        let head = at(now, i);
        let offset = rider.map(|r| r - head).filter(|o| o.length() < HEAD_REACH_M).unwrap_or(Vec3::ZERO);
        let (first, end) =
            (self.points.partition_point(|p| p.time <= tail), self.points.partition_point(|p| p.time < now));
        if first > 0 {
            out.push(TrailPoint { position: at(tail, first), time: tail });
        }
        out.extend(self.points.range(first.min(end)..end).copied());
        out.push(TrailPoint { position: head, time: now });
        for p in out.iter_mut().rev() {
            let x = 1.0 - (now - p.time) / HEAD_S;
            if x <= 0.0 {
                break;
            }
            p.position += offset * (x * x * (3.0 - 2.0 * x));
        }
        let extra = out.len().saturating_sub(RECORD_POINTS);
        out.drain(..extra);
    }
}

const PATH_STEP_S: f32 = 1.0 / 60.0;
pub const PATH_REACH_S: f32 = 8.0 * PATH_STEP_S;
const SNOW_RAY_UP_M: f32 = 1.5;
const SNOW_CLEARANCE_M: f32 = 0.1;
const RIDING_HEIGHT_M: f32 = 0.8;
const SNOW_MIN_NORMAL_Y: f32 = 0.3;

// PORT(choice): a landing or a bounce between two of a replay's samples is not in the replay, and a curve through them
// passes under the snow there, by metres after a steep fall: the trail is lifted onto the surface found below 1.5 m over
// the higher of the curve and the rider's straight line (less than a rider's height, so no roof over the rider is met),
// up to the rider's line but no more than 0.8 m clear (nine tenths of four replays' places on Grandgolliat lie higher
// over the collision surface, which the drawn snow covers), and at least 0.1 m, the tube's radius near the camera.
pub fn over_snow(collision: &crate::collision::CollisionWorld, p: Vec3, rider: Vec3) -> Vec3 {
    let from = p.with_y(p.y.max(rider.y) + SNOW_RAY_UP_M);
    match collision.ray_cast(from, -Vec3::Y, from.y - p.y + RIDING_HEIGHT_M) {
        Some(hit) if hit.normal.y > SNOW_MIN_NORMAL_Y => {
            let snow = from.y - hit.t;
            p.with_y(p.y.max(rider.y.clamp(snow + SNOW_CLEARANCE_M, snow + RIDING_HEIGHT_M)))
        }
        _ => p,
    }
}

// PORT(choice): the trail's path is smoothed over a short window (a raised cosine 0.13 s to each side), so a landing
// bends and does not break, and its places are kept between the calls: each is asked for once. The console's corners
// at the samples were left as they came.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SmoothPath {
    first: i64,
    places: VecDeque<Vec3>,
}

impl SmoothPath {
    pub fn clear(&mut self) {
        self.places.clear();
    }

    pub fn at(&mut self, t: f32, mut place: impl FnMut(f32) -> Vec3) -> Vec3 {
        let from = ((t - PATH_REACH_S) / PATH_STEP_S).ceil() as i64;
        let to = ((t + PATH_REACH_S) / PATH_STEP_S).floor() as i64;
        if from < self.first || from > self.first + self.places.len() as i64 {
            self.places.clear();
        }
        if self.places.is_empty() {
            self.first = from;
        }
        while self.first < from && self.places.pop_front().is_some() {
            self.first += 1;
        }
        for k in self.first + self.places.len() as i64..=to {
            self.places.push_back(place(k as f32 * PATH_STEP_S));
        }
        let (mut sum, mut weights) = (Vec3::ZERO, 0.0);
        for (k, p) in (self.first..=to).zip(&self.places) {
            let w = 1.0 + (std::f32::consts::PI * (k as f32 * PATH_STEP_S - t) / PATH_REACH_S).cos();
            sum += *p * w;
            weights += w;
        }
        sum / weights
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RibbonTrack {
    racing: bool,
    time: f32,
}

impl RibbonTrack {
    pub fn update(&mut self, flags: [bool; 3], dt: f32) -> bool {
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
    pub time: f32,
    pub colour: Vec4,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RibbonDraw {
    pub visible: bool,
    pub points: Vec<TrailPoint>,
    pub colour: Vec4,
}

impl RibbonRecord {
    pub fn interpolated(a: &Self, b: &Self, t: f32) -> Self {
        let from = if t < 0.5 { a } else { b };
        let time = if b.time > a.time { a.time + (b.time - a.time) * t } else { b.time };
        Self { visible: from.visible, time, colour: a.colour.lerp(b.colour, t) }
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

pub fn tube(points: &[TrailPoint], camera: Vec3, hexagon: &[Vec3; SIDES]) -> Vec<TubeVertex> {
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
// combinations) depend only on its neighbours, and between two frames only the newest half second moves, so they are
// taken from the last frame where the point and both neighbours are bit-for-bit the same and computed again elsewhere;
// the radius and the positions (the camera's) are computed every frame. The vertices are the bits of the full
// computation (tested over a moving, shifting ribbon). The console computed every point each frame (`RibbonRenderObj`
// 0x82FC8810).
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

    pub fn build(&mut self, points: &[TrailPoint], camera: Vec3, out: &mut Vec<TubeVertex>) {
        out.clear();
        self.computed = 0;
        let n = points.len();
        if n <= 1 {
            self.last.clear();
            return;
        }
        let inv = vmx::recip(RADIUS_OVER_M);
        let span = vmx::sub(RADIUS_FAR, RADIUS_NEAR);
        let (oldest, newest) = (points[0].time, points[n - 1].time);
        let second = points[1].position;
        let found = self.last.iter().take(SHIFT_SEARCH).position(|c| same_bits(c.key[1], second));
        let shift = found.map_or(0, |i| i.max(1) - 1);
        self.next.clear();
        out.reserve(SIDES * n);
        let mut before = None;
        for (i, &TrailPoint { position: p, time }) in points.iter().enumerate() {
            let fade = vmx::mul(vmx::min(time - oldest, 1.0), vmx::min(newest - time, 1.0));
            let key = [points[i.saturating_sub(1)].position, p, points[(i + 1).min(n - 1)].position];
            let directions = match self.last.get(i + shift) {
                Some(c) if c.key.iter().zip(&key).all(|(a, b)| same_bits(*a, *b)) => c.directions,
                _ => {
                    self.computed += 1;
                    directions(key[0], key[2], &self.hexagon).or(before).unwrap_or(self.hexagon)
                }
            };
            before = Some(directions);
            self.next.push(PointDirections { key, directions });
            let to_camera = lanes(|k| vmx::sub(p[k], camera[k]));
            let d2 = vmx::dot3(to_camera.to_array(), to_camera.to_array());
            let d = if vmx::eq(0.0, d2) { 0.0 } else { vmx::mul(d2, vmx::rsqrte(d2)) };
            let s = vmx::min(1.0, vmx::max(0.0, vmx::mul(inv, vmx::sub(d, RADIUS_FROM_M))));
            let radius = vmx::madd(span, s, RADIUS_NEAR);
            for dir in directions {
                let position = lanes(|k| vmx::madd(dir[k], radius, p[k]));
                out.push(TubeVertex { position, direction: dir, colour: Vec4::new(1.0, 1.0, 1.0, fade) });
            }
        }
        std::mem::swap(&mut self.last, &mut self.next);
    }
}

fn same_bits(a: Vec3, b: Vec3) -> bool {
    a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits)
}

fn directions(prev: Vec3, next: Vec3, hexagon: &[Vec3; SIDES]) -> Option<[Vec3; SIDES]> {
    let along = next - prev;
    let across = along.x.hypot(along.z);
    if along.length() < SAME_PLACE_M || across < 1e-3 * along.y.abs() {
        return None;
    }
    let tu = lanes(|k| vmx::sub(next[k], prev[k]));
    let ti = vmx::rsqrt(vmx::dot3(tu.to_array(), tu.to_array()));
    let t = lanes(|k| vmx::mul(tu[k], ti));
    let b = unit(cross(t, Vec3::Y));
    let nn = cross(t, b);
    Some(hexagon.map(|o| lanes(|k| vmx::madd(t[k], o.z, vmx::madd(nn[k], o.y, vmx::mul(b[k], o.x))))))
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
    let segments = points.saturating_sub(1).min(RECORD_POINTS - 1);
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

#[cfg(test)]
mod tests;
