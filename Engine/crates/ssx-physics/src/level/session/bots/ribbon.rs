use glam::{Vec3, Vec4};
use ssx_formats::vmx;
use ssx_lua::game::events::{CROSSED_FINISH_LINE, RACE_ENDED, RACE_STARTED};

pub const SAMPLE_STEP_S: f32 = f32::from_bits(0x3DCC_CCCD);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RibbonTrack {
    racing: bool,
    time: f32,
}

impl RibbonTrack {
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

pub const RADIUS_FROM_M: f32 = 50.0;
pub const RADIUS_OVER_M: f32 = 950.0;
pub const RADIUS_NEAR: f32 = f32::from_bits(0x3DCC_CCCD);
pub const RADIUS_FAR: f32 = 1.5;
pub const SIDES: usize = 6;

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
