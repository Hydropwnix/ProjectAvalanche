use std::collections::VecDeque;

use glam::{Vec3, Vec4};
use ssx_formats::vmx;

use super::{SAMPLE_STEP_S, SIDES, TubeVertex, directions, ring, same_bits, segment_indices};

pub const TRAIL_S: f32 = 12.7;
pub const TRAIL_POINTS: usize = 512;
pub const TRAIL_VERTICES: usize = SIDES * TRAIL_POINTS;
pub const SPACING_S: f32 = SAMPLE_STEP_S;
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
// than 2°, and at least every 0.1 s. The console sampled the rider's path every 0.1 s (a Catmull-Rom through the last
// four of the racer's points, 0x829ACA28) and drew the render record's 128 samples joined by straight tube segments,
// which bend by 18° at the 95th percentile and 33° at the 99th (the 727 disc replays' trajectory paths sampled every
// 0.1 s, segments over 0.5 m).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trail {
    points: VecDeque<TrailPoint>,
}

impl Trail {
    pub fn add_point(&mut self, time: f32, position: Vec3) {
        let new = TrailPoint { position, time };
        let n = self.points.len();
        if n >= 3 && !bends(self.points[n - 3], self.points[n - 2], new) {
            self.points.pop_back();
        }
        self.points.push_back(new);
        while self.points.len() > TRAIL_POINTS
            || self.points.get(1).is_some_and(|second| second.time < time - TRAIL_S - SPACING_S)
        {
            self.points.pop_front();
        }
    }

    pub fn cut(&mut self) {
        self.points.clear();
    }

    pub fn points(&self) -> impl ExactSizeIterator<Item = &TrailPoint> {
        self.points.iter()
    }

    // PORT(choice): the trail's head lies on the drawn rider: the rider rides the straight line between two samples,
    // the trail the curve, so the newest half second eases from the one to the other. Without a rider to follow (the
    // track has stopped at the finish, the rider across a jump of the replay) the head stays on the curve. The console's
    // trail ended on the newest key, the racer's trajectory point of the step before.
    pub fn drawn(&self, now: f32, rider: Option<Vec3>, out: &mut Vec<TrailPoint>) {
        out.clear();
        let tail = now - TRAIL_S;
        let i = self.points.partition_point(|p| p.time <= now);
        if i == 0 {
            return;
        }
        let at = |t: f32, i: usize| match (i.checked_sub(1).and_then(|k| self.points.get(k)), self.points.get(i)) {
            (Some(a), Some(b)) => a.position.lerp(b.position, (t - a.time) / (b.time - a.time).max(f32::EPSILON)),
            (Some(p), None) | (None, Some(p)) => p.position,
            (None, None) => Vec3::ZERO,
        };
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
        let extra = out.len().saturating_sub(TRAIL_POINTS);
        out.drain(..extra);
    }
}

fn bends(before: TrailPoint, kept: TrailPoint, new: TrailPoint) -> bool {
    if new.time - kept.time > SPACING_S {
        return true;
    }
    let (a, b) = (kept.position - before.position, new.position - kept.position);
    let lengths = a.length() * b.length();
    lengths > SAME_PLACE_M * SAME_PLACE_M && a.dot(b) < STRAIGHT_COS * lengths
}

const PATH_STEP_S: f32 = 1.0 / 60.0;
const PATH_REACH_STEPS: i64 = 8;
pub const PATH_REACH_S: f32 = PATH_REACH_STEPS as f32 * PATH_STEP_S;
const PATH_TIME_LIMIT_S: f32 = 86_400.0;
const SNOW_RAY_UP_M: f32 = 1.5;
const SNOW_CLEARANCE_M: f32 = 0.1;
const RIDING_HEIGHT_M: f32 = 0.8;
const SNOW_MIN_NORMAL_Y: f32 = 0.3;

// PORT(choice): a landing or a bounce between two of a replay's samples is not in the replay, and a curve through them
// passes under the snow there, by metres after a steep fall: the trail is lifted onto the surface found below 1.5 m over
// the higher of the curve and the rider's straight line (less than a rider's height, so no roof over the rider is met),
// up to the rider's line but no more than 0.8 m clear (the racers' trajectory point stands 0.80 m over the collision
// surface at the median of the 188 455 places of 710 disc replays that lie within 3 m over it), and at least 0.1 m, the
// tube's radius near the camera. The console's trail ran through its samples wherever they lay.
pub fn over_snow(collision: &crate::collision::CollisionWorld, p: Vec3, rider: Vec3) -> Vec3 {
    if !p.is_finite() || !rider.is_finite() {
        return p;
    }
    let from = p.with_y(p.y.max(rider.y) + SNOW_RAY_UP_M);
    match collision.ray_cast(from, -Vec3::Y, from.y - p.y + RIDING_HEIGHT_M) {
        Some(hit) if hit.normal.y > SNOW_MIN_NORMAL_Y && hit.t.is_finite() => {
            let snow = from.y - hit.t;
            p.with_y(p.y.max(rider.y.max(snow + SNOW_CLEARANCE_M).min(snow + RIDING_HEIGHT_M)))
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
        if !t.is_finite() || t.abs() > PATH_TIME_LIMIT_S {
            return place(t);
        }
        let from = ((t - PATH_REACH_S) / PATH_STEP_S).ceil() as i64;
        let to = ((t + PATH_REACH_S) / PATH_STEP_S).floor() as i64;
        if to < from || to - from > 2 * PATH_REACH_STEPS + 1 {
            return place(t);
        }
        let kept = self.places.len() as i64;
        if from < self.first || from > self.first + kept {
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
        if weights > 0.0 { sum / weights } else { place(t) }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrailRecord {
    pub visible: bool,
    pub time: f32,
    pub colour: Vec4,
}

impl TrailRecord {
    pub fn interpolated(a: &Self, b: &Self, t: f32) -> Self {
        let from = if t < 0.5 { a } else { b };
        let time = if b.time > a.time { a.time + (b.time - a.time) * t } else { b.time };
        let lane = |k: usize| vmx::madd(vmx::sub(b.colour[k], a.colour[k]), t, a.colour[k]);
        Self { visible: from.visible, time, colour: Vec4::new(lane(0), lane(1), lane(2), lane(3)) }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrailDraw {
    pub visible: bool,
    pub points: Vec<TrailPoint>,
    pub colour: Vec4,
}

pub fn trail_tube(points: &[TrailPoint], camera: Vec3, hexagon: &[Vec3; SIDES]) -> Vec<TubeVertex> {
    let mut out = Vec::new();
    TrailTube::new(*hexagon).build(points, camera, &mut out);
    out
}

pub fn trail_indices(points: usize) -> Vec<u16> {
    segment_indices(points.saturating_sub(1).min(TRAIL_POINTS - 1))
}

#[derive(Clone, Copy, Debug)]
struct TrailDirections {
    key: [Vec3; 3],
    directions: Option<[Vec3; SIDES]>,
}

const SHIFT_SEARCH: usize = 8;

// PORT(choice): a point whose two neighbours lie at one place (a rider standing still) or straight above each other
// (a fall straight down) takes the directions of the point before it instead of none: the console's tube divides by
// the zero length there (`vrsqrtefp` of 0) and its vertices are not numbers. And a point's six directions (two thirds
// of the tube's vector operations) are taken from the last frame where the point and both neighbours are bit-for-bit
// the same, computed again elsewhere; the radius and the positions (the camera's) every frame, so the vertices are the
// full computation's bits (tested over a moving trail). The console computed every point each frame (0x82FC8810).
#[derive(Clone, Debug)]
pub struct TrailTube {
    hexagon: [Vec3; SIDES],
    last: Vec<TrailDirections>,
    next: Vec<TrailDirections>,
    computed: usize,
}

impl TrailTube {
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
        let (oldest, newest) = (points[0].time, points[n - 1].time);
        let second = points[1].position;
        let found = self.last.iter().take(SHIFT_SEARCH).position(|c| same_bits(c.key[1], second));
        let shift = found.map_or(0, |i| i.saturating_sub(1));
        self.next.clear();
        out.reserve(SIDES * n);
        let mut before = None;
        for (i, &TrailPoint { position: p, time }) in points.iter().enumerate() {
            let fade = vmx::mul(vmx::min(time - oldest, 1.0), vmx::min(newest - time, 1.0));
            let key = [points[i.saturating_sub(1)].position, p, points[(i + 1).min(n - 1)].position];
            let made = match self.last.get(i + shift) {
                Some(c) if c.key.iter().zip(&key).all(|(a, b)| same_bits(*a, *b)) => c.directions,
                _ => {
                    self.computed += 1;
                    trail_directions(key[0], key[2], &self.hexagon)
                }
            };
            self.next.push(TrailDirections { key, directions: made });
            let directions = made.or(before).unwrap_or(self.hexagon);
            before = Some(directions);
            ring(out, p, &directions, fade, camera);
        }
        std::mem::swap(&mut self.last, &mut self.next);
    }
}

fn trail_directions(prev: Vec3, next: Vec3, hexagon: &[Vec3; SIDES]) -> Option<[Vec3; SIDES]> {
    let along = next - prev;
    let across = along.x.hypot(along.z);
    if along.length() < SAME_PLACE_M || across < 1e-3 * along.y.abs() {
        return None;
    }
    Some(directions(prev, next, hexagon))
}

#[cfg(test)]
mod tests;
