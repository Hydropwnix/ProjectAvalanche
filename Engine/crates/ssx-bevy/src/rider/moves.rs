// PORT(choice): the game has no walking rider in a ride, and its cutscenes' few steps look ahead at nothing and slide
// once they are played faster; these were recorded as whole, even strides.
use bevy::math::{Quat, Vec3};

const DATA: &[u8] = include_bytes!("moves.bin");
const FLOATS: usize = 43;
const ANKLE: f32 = 0.118;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Side {
    pub foot: Vec3,
    pub pitch: f32,
    pub out: f32,
    pub knee: Vec3,
    pub elbow: Vec3,
    pub hand: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub hips: Vec3,
    pub pelvis: Quat,
    pub chest: Quat,
    pub sides: [Side; 2],
}

struct Move {
    frames: Vec<Pose>,
    length: f32,
    contact: f32,
}

pub struct Moves(Vec<Move>);

const RUN_UNDER: f32 = 0.08;

const BOUND_FROM: f32 = 3.0;
const BOUND_OPEN: f32 = 0.20;
const BOUND_RISE: f32 = 0.07;

fn widest(runs: bool) -> f32 {
    if runs { 0.94 } else { 1.06 }
}

fn nlerp(a: Quat, b: Quat, t: f32) -> Quat {
    a.lerp(if a.dot(b) < 0.0 { -b } else { b }, t)
}

impl Side {
    fn lerp(&self, to: &Side, t: f32) -> Side {
        let way = |a: Vec3, b: Vec3| a.lerp(b, t).normalize_or(a);
        Side {
            foot: self.foot.lerp(to.foot, t),
            pitch: self.pitch + (to.pitch - self.pitch) * t,
            out: self.out + (to.out - self.out) * t,
            knee: way(self.knee, to.knee),
            elbow: way(self.elbow, to.elbow),
            hand: way(self.hand, to.hand),
        }
    }

    fn mirrored(&self) -> Side {
        let m = |v: Vec3| Vec3::new(-v.x, v.y, v.z);
        Side { foot: m(self.foot), knee: m(self.knee), elbow: m(self.elbow), hand: m(self.hand), ..*self }
    }
}

impl Pose {
    pub fn lerp(&self, to: &Pose, t: f32) -> Pose {
        Pose {
            hips: self.hips.lerp(to.hips, t),
            pelvis: nlerp(self.pelvis, to.pelvis, t),
            chest: nlerp(self.chest, to.chest, t),
            sides: std::array::from_fn(|k| self.sides[k].lerp(&to.sides[k], t)),
        }
    }

    pub fn mirrored(&self) -> Pose {
        let q = |q: Quat| Quat::from_xyzw(q.x, -q.y, -q.z, q.w);
        Pose {
            hips: Vec3::new(-self.hips.x, self.hips.y, self.hips.z),
            pelvis: q(self.pelvis),
            chest: q(self.chest),
            sides: [self.sides[1].mirrored(), self.sides[0].mirrored()],
        }
    }
}

impl Move {
    fn at(&self, x: f32, looped: bool) -> Pose {
        let n = self.frames.len();
        let i = (x.max(0.0) as usize).min(n - 1);
        let next = if looped { (i + 1) % n } else { (i + 1).min(n - 1) };
        self.frames[i].lerp(&self.frames[next], (x - i as f32).clamp(0.0, 1.0))
    }

    fn stride(&self, phase: f32, length: f32) -> Pose {
        let runs = self.contact < 0.4;
        let scale = (length / self.length).min(widest(runs));
        let contact = (self.contact * self.length * scale / length.max(0.1)).min(0.49);
        let half = phase.rem_euclid(1.0) * 2.0;
        let (second, p) = (half.floor() * 0.5, half.fract() * 0.5);
        let from = if p < contact {
            p / contact * self.contact
        } else {
            self.contact + (p - contact) / (0.5 - contact) * (0.5 - self.contact)
        };
        let mut pose = self.at((second + from) * self.frames.len() as f32, true);
        let bound = if runs { ((length - BOUND_FROM) / 2.4).clamp(0.0, 1.0) } else { 0.0 };
        let air = ((p - contact) / (0.5 - contact)).clamp(0.0, 1.0);
        pose.hips.y += BOUND_RISE * bound * (air * std::f32::consts::PI).sin().powi(2);
        for (s, half) in pose.sides.iter_mut().zip([0.0, 0.5]) {
            let own = (phase + half).rem_euclid(1.0);
            let swung = ((own - contact) / (1.0 - contact)).clamp(0.0, 1.0);
            let up = (swung * std::f32::consts::PI).sin();
            s.foot.z -= BOUND_OPEN * bound * up * ((swung * std::f32::consts::TAU).sin() + 0.25 * up);
            s.foot.y += BOUND_RISE * bound * up * up;
            s.foot.z = s.foot.z * scale - if runs { RUN_UNDER } else { 0.0 };
            s.foot.y += (s.foot.y - ANKLE).max(0.0) * (0.75 * (scale - 1.0)).clamp(-0.55, 0.2);
        }
        pose
    }
}

pub fn pump(pose: &mut Pose, phase: f32, reach: f32, weight: f32) {
    for (k, own) in [1.0f32, -1.0].into_iter().enumerate() {
        let swing = -(phase * std::f32::consts::TAU).cos() * own;
        let front = 0.5 + 0.5 * swing;
        let upper = -0.27 + (0.70 + 0.20 * reach) * swing;
        let bent = 1.28 + 0.50 * front;
        let way = |aside: f32, a: f32| Vec3::new(own * aside, -a.cos(), a.sin()).normalize();
        let s = &mut pose.sides[k];
        s.elbow = s.elbow.lerp(way(0.22 - 0.06 * front, upper), weight).normalize_or(s.elbow);
        s.hand = s.hand.lerp(way(0.10 - 0.34 * front, upper + bent), weight).normalize_or(s.hand);
    }
}

impl Moves {
    pub fn read() -> Option<Moves> {
        let word = |at: usize| <[u8; 4]>::try_from(DATA.get(at..at + 4)?).ok();
        let float = |at: usize| word(at).map(f32::from_le_bytes);
        let count = |at: usize| word(at).map(|w| u32::from_le_bytes(w) as usize);
        if word(0)? != *b"MOV1" {
            return None;
        }
        let mut at = 8;
        let mut moves = Vec::new();
        for _ in 0..count(4)? {
            let (n, length, contact, out) = (count(at)?, float(at + 4)?, float(at + 8)?, float(at + 12)?);
            at += 16;
            let mut frames = Vec::with_capacity(n);
            for _ in 0..n {
                let mut f = [0.0f32; FLOATS];
                for v in &mut f {
                    *v = float(at)?;
                    at += 4;
                }
                let v = |k: usize| Vec3::new(f[k], f[k + 1], f[k + 2]);
                let q = |k: usize| Quat::from_xyzw(f[k], f[k + 1], f[k + 2], f[k + 3]).normalize();
                let side = |k: usize| Side {
                    foot: v(k),
                    pitch: f[k + 3],
                    out,
                    knee: v(k + 5),
                    elbow: v(k + 8),
                    hand: v(k + 11),
                };
                frames.push(Pose { hips: v(0), pelvis: q(3), chest: q(7), sides: [side(15), side(29)] });
            }
            moves.push(Move { frames, length, contact });
        }
        (moves.len() == 6 && moves.iter().all(|m| !m.frames.is_empty())).then_some(Moves(moves))
    }

    pub fn stride(&self, woman: bool, run: f32, phase: f32, length: f32) -> Pose {
        let of = |k: usize| self.0[k + usize::from(!woman)].stride(phase, length);
        of(0).lerp(&of(2), run)
    }

    pub fn jump(&self, run: f32, t: f32) -> Pose {
        let of = |m: &Move| m.at(t.clamp(0.0, 1.0) * (m.frames.len() - 1) as f32, false);
        of(&self.0[4]).lerp(&of(&self.0[5]), run)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_foot_on_the_snow_stays_where_it_is() {
        let moves = Moves::read().unwrap();
        for (woman, run, length) in [
            (true, 0.0, 1.1),
            (false, 0.0, 1.7),
            (true, 0.0, 1.9),
            (true, 1.0, 3.9),
            (false, 1.0, 4.8),
            (true, 1.0, 2.6),
        ] {
            for (side, half) in [(0, 0.0), (1, 0.5)] {
                let at = |p: f32| moves.stride(woman, run, p + half, length).sides[side].foot.z + p * length;
                let m = &moves.0[if run > 0.5 { 2 } else { 0 } + usize::from(!woman)];
                let on = (m.contact * m.length * (length / m.length).min(widest(m.contact < 0.4)) / length).min(0.49);
                let spots: Vec<f32> = (1..10).map(|k| at(on * k as f32 / 10.0)).collect();
                let (low, high) = spots.iter().fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
                assert!(high - low < 0.03, "{woman} {run} {length}: {spots:?}");
            }
        }
    }

    #[test]
    fn the_left_for_the_right_is_half_a_stride_on() {
        let moves = Moves::read().unwrap();
        for run in [0.0, 1.0] {
            let (a, b) = (moves.stride(true, run, 0.1, 2.0), moves.stride(true, run, 0.6, 2.0).mirrored());
            assert!((a.sides[0].foot - b.sides[0].foot).length() < 0.03, "{a:?} {b:?}");
            assert!((a.hips - b.hips).length() < 0.03);
        }
    }
}
