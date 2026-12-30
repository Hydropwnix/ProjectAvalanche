use bevy::math::{IVec2, UVec2, UVec4, Vec2, Vec3, Vec4};
use bevy::render::render_resource::ShaderType;

use super::shapes::LOGO_PATHS;

pub const UNITS: Vec2 = Vec2::new(1920.0, 1080.0);
pub const NARROWEST: f32 = 1440.0;
pub const GRAINS: usize = 8200;
pub const SUPERSAMPLED_FRAMES: u32 = 101;
pub const SUBFRAMES: usize = 4;
pub const TAPS: usize = 81;
pub const DRAWN: [usize; 23] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 23];

pub const KIND_TRACK: u32 = 1;
pub const KIND_LOGO: u32 = 0;
pub const KIND_LINE: u32 = 2;
pub const KIND_TITLE: u32 = 3;
pub const KIND_JEWEL: u32 = 4;

pub fn sat(v: f32) -> f32 {
    1.0f32.min(0.0f32.max(v))
}

pub fn s(v: f32) -> f32 {
    let v = sat(v);
    v * v * (3.0 - 2.0 * v)
}

pub fn b(v: f32) -> f32 {
    let a = sat(1.0 - v * v);
    a * a * a
}

pub fn sq(a: f32) -> f32 {
    a * a
}

#[derive(Clone, Copy)]
struct Key(f32, f32, f32);

fn curve(t: f32, keys: &[Key]) -> f32 {
    let mut p = keys[0];
    if t <= p.0 {
        return p.1;
    }
    for &q in keys {
        if q.0 == p.0 {
            continue;
        }
        if t <= q.0 {
            let len = q.0 - p.0;
            let u = (t - p.0) / len;
            return p.1 + (q.1 - p.1) * s(u) + len * u * (1.0 - u) * ((1.0 - u) * p.2 - u * q.2);
        }
        p = q;
    }
    p.1
}

pub fn release(a: f32) -> f32 {
    let a = sat(a);
    1.0 - sq(1.0 - a) * sq(1.0 - a) * (1.0 + 4.0 * a)
}

pub fn ridge(x: f32) -> f32 {
    if x < -227.0 {
        return (-313.0 + f64::from(-227.0 - x) * 0.964) as f32;
    }
    if x < -184.0 {
        return (-313.0 + f64::from(x + 227.0) * 0.93) as f32;
    }
    if x < 2.0 {
        return (-273.0 - f64::from(x + 184.0) * 1.188) as f32;
    }
    if x < 190.0 {
        return (-494.0 + f64::from(x - 2.0) * 1.245) as f32;
    }
    if x < 230.0 {
        return (-260.0 - f64::from(x - 190.0) * 1.575) as f32;
    }
    (-323.0 + f64::from(x - 230.0) * 1.01) as f32
}

pub fn track(u: f32) -> f32 {
    if f64::from(u) < 0.82 {
        return -485.0 + 590.0 * u;
    }
    let d = f64::from(u) - 0.82;
    (-1.2 + 590.0 * d + f64::from(255.0 * sq(d as f32))) as f32
}

fn rz(v: Vec2, a: f32) -> Vec2 {
    let (c, sn) = (a.cos(), a.sin());
    Vec2::new(v.x * c - v.y * sn, v.x * sn + v.y * c)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Camera {
    pub t: f32,
    pub impact: f32,
    pub cut: f32,
    pub seal: f32,
    pub scale: f32,
    pub aim: Vec2,
    pub tilt: f32,
    pub pivot: Vec2,
    pub hot: Vec2,
    pub sun: f32,
    pub peak: f32,
    pub ca: f32,
    pub sa: f32,
    pub xoff: f32,
    pub yoff: f32,
    pub shift: f32,
    pub rise: f32,
    pub gc: f32,
    pub gs: f32,
    pub fog_x: f32,
    pub fc: f32,
    pub fs: f32,
    pub strength: f32,
    pub cs: f32,
    pub sn: f32,
}

impl Camera {
    pub fn world(&self, x: f32, y: f32) -> Vec2 {
        self.pivot + rz(Vec2::new(x, y), self.tilt) * self.scale
    }
}

pub fn drift(t: f32) -> f32 {
    0.043 * (t - 2.2) - 0.07 * 0.0f32.max(t - 1.42) * s((t - 1.42) / 0.44)
}

const TRAVEL: [Key; 9] = [
    Key(-0.15, 820.0, -249.0),
    Key(0.42, 563.0, -512.0),
    Key(0.82, 306.0, -592.0),
    Key(1.17, 142.0, -348.0),
    Key(1.38, 78.0, -252.0),
    Key(1.53, 50.0, -106.0),
    Key(1.64, 43.0, -35.0),
    Key(1.83, 39.5, -11.0),
    Key(7.1, -18.47, -11.0),
];
const RISE: [Key; 6] = [
    Key(-0.15, 0.0, 0.0),
    Key(0.43, 36.0, 95.0),
    Key(0.825, 73.0, 0.0),
    Key(1.18, 49.0, -123.0),
    Key(1.49, 11.0, -93.0),
    Key(1.81, 0.0, 0.0),
];

pub fn camera(t: f32) -> Camera {
    camera_with(t, curve(t, &TRAVEL), curve(t, &RISE))
}

pub fn held_camera(t: f32) -> Camera {
    let (travel, rise) = ground(t);
    camera_with(hold(t), travel, rise)
}

pub const TRAVEL_END: f32 = 7.1;

// PORT(choice): past the source's 7.1 s, while the boot holds the intro, the terrain does not stop: its travel goes
// on in its direction at its steady 11 units a second (the velocity it has from 1.83 s, so without a jolt) for as long
// as the intro is drawn, the relief map drawn wide enough for it ([`ground_reach`]) and the fog's plume with it; the
// background, its grid and the fog drift on while the logo, the wordmark and the gem hold as they end. A picture that
// stopped looked like a game that hung (the user, 2026-12-27: "the intro should also keep running like the background
// moving and smoke etc it currently just stops everybody gonna think they stuck"; "there should be NO stop of the
// drifting"). The console has no intro of the port's.
pub fn ground(t: f32) -> (f32, f32) {
    let last = TRAVEL[TRAVEL.len() - 1];
    if t <= last.0 {
        return (curve(t, &TRAVEL), curve(t, &RISE));
    }
    (last.1 + last.2 * (t - last.0), curve(t, &RISE))
}

pub fn reach(t: f32) -> f32 {
    if t <= TRAVEL_END {
        return 0.0;
    }
    (held_camera(t).xoff - held_camera(TRAVEL_END).xoff).max(0.0)
}

pub fn ground_reach() -> f32 {
    reach(LONGEST_S).ceil() + 2.0
}

fn camera_with(t: f32, travel: f32, rise: f32) -> Camera {
    let t64 = f64::from(t);
    let impact = s(((t64 - 1.566) / 0.083) as f32) * (-6.0 * 0.0f32.max(t - 1.65)).exp();
    let cut = track(t);
    let seal = s(((t64 - 1.25) / 0.54) as f32);
    let scale = curve(
        t,
        &[
            Key(-0.15, 2.1, -0.28),
            Key(0.43, 1.81, -0.97),
            Key(0.82, 1.19, -1.62),
            Key(1.15, 0.85, -1.22),
            Key(1.41, 0.054, -4.5),
            Key(1.64, -0.773, -0.77),
            Key(1.995, -0.851, -0.033),
            Key(4.32, -0.887, -0.01),
            Key(6.8, -0.903, 0.0),
        ],
    )
    .exp();
    let aim_x = curve(
        t,
        &[
            Key(-0.1, -480.0, 260.0),
            Key(0.42, -259.0, 435.0),
            Key(0.82, -16.0, 502.0),
            Key(1.17, 105.0, 126.0),
            Key(1.53, 7.0, -152.0),
            Key(1.76, 0.0, 0.0),
        ],
    );
    let aim_y = curve(
        t,
        &[
            Key(-0.12, -68.0, -270.0),
            Key(0.46, -240.0, -330.0),
            Key(0.826, -381.0, 0.0),
            Key(1.175, -289.0, 303.0),
            Key(1.44, -134.0, 790.0),
            Key(1.69, 2.0, 12.0),
            Key(2.0, 0.0, 0.0),
        ],
    );
    let tilt = curve(
        t,
        &[
            Key(-0.08, 0.565, -0.31),
            Key(0.58, 0.214, -0.7),
            Key(1.13, -0.303, -0.21),
            Key(1.64, -0.008, 0.12),
            Key(1.94, 0.0, 0.0),
        ],
    );
    let pivot = Vec2::new(960.0, 521.0) - rz(Vec2::new(aim_x, aim_y), tilt) * scale;
    let mut cam =
        Camera { t, impact, cut, seal, scale, aim: Vec2::new(aim_x, aim_y), tilt, pivot, ..Camera::default() };
    cam.hot = cam.world(cut, ridge(cut));
    cam.sun = s(((t64 - 0.05) / 0.21) as f32) * s(((1.66 - t64) / 0.41) as f32);
    cam.peak = b(((t64 - 0.825) / 0.16) as f32);
    let pull = if t < 1.15 {
        (scale / 0.416).ln()
    } else {
        curve(
            t,
            &[
                Key(1.15, 1.72707, -1.22),
                Key(1.4, 0.694, -4.75),
                Key(1.52, 0.244, -2.62),
                Key(1.64, 0.077, -0.47),
                Key(1.88, 0.031, -0.047),
                Key(1.995, 0.02607, -0.033),
                Key(4.32, -0.00993, -0.01),
                Key(6.8, -0.02593, 0.0),
            ],
        )
    };
    let bg_tilt = if t < 1.13 {
        tilt
    } else {
        curve(t, &[Key(1.13, -0.303, -0.21), Key(1.4, -0.115, 0.92), Key(1.57, -0.013, 0.185), Key(1.75, 0.0, 0.0)])
    };
    let pan = curve(
        t,
        &[
            Key(-0.15, -240.0, 53.0),
            Key(0.43, -188.0, 126.0),
            Key(0.82, -129.0, 157.0),
            Key(1.15, -76.0, 161.0),
            Key(1.41, -36.0, 131.0),
            Key(1.68, -14.0, 0.0),
            Key(7.1, -14.0, 0.0),
        ],
    );
    let build = 1.0 - s((t - 1.42) / 0.58);
    let shift = travel - pan;
    let mag = ((0.194 + 0.012 * build) * pull).exp();
    let theta = ((0.35 + 0.09 * f64::from(build)) * f64::from(bg_tilt)) as f32;
    let (ca, sa) = (theta.cos() / mag, theta.sin() / mag);
    let screen_x = 0.87 * pan + shift;
    cam.ca = ca;
    cam.sa = sa;
    cam.xoff = -screen_x * ca - rise * sa;
    cam.yoff = 0.105 * aim_y + screen_x * sa - rise * ca;
    cam.shift = shift;
    cam.rise = rise;
    let gm = (0.159 * pull).exp();
    let grid_angle = (0.45 * f64::from(bg_tilt)) as f32;
    cam.gc = grid_angle.cos() / gm;
    cam.gs = grid_angle.sin() / gm;
    let mut fog_scale = 0.893 + 0.107 * s((t - 0.12) / 1.92);
    fog_scale *= (-0.137 * pull * build).exp();
    let fog_angle = 0.46 * bg_tilt * build;
    cam.fc = fog_scale * fog_angle.cos();
    cam.fs = fog_scale * fog_angle.sin();
    cam.fog_x = pan + 0.84 * shift;
    cam.strength = (0.78 + 0.22 * f64::from(seal)) as f32;
    let inv = 1.0 / scale;
    cam.cs = tilt.cos() * inv;
    cam.sn = tilt.sin() * inv;
    cam
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct ShapeGpu {
    pub edge_start: u32,
    pub edge_count: u32,
    pub row_lo: u32,
    pub row_hi: u32,
    pub hit_base: u32,
    pub kind: u32,
    pub open: f32,
    pub shift: f32,
    pub width: f32,
    pub pad0: f32,
    pub pad1: f32,
    pub pad2: f32,
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct PlaneGpu {
    pub n: Vec3,
    pub k: f32,
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct Params {
    pub size: UVec2,
    pub atlas: UVec2,
    pub plume_origin: IVec2,
    pub plume_size: UVec2,
    pub r: f32,
    pub ox: f32,
    pub oy: f32,
    pub t: f32,
    pub sub: u32,
    pub subs: u32,
    pub shape_count: u32,
    pub flags: u32,
    pub ca: f32,
    pub sa: f32,
    pub xoff: f32,
    pub yoff: f32,
    pub shift: f32,
    pub rise: f32,
    pub gc: f32,
    pub gs: f32,
    pub aim: Vec2,
    pub hot: Vec2,
    pub fog_x: f32,
    pub fc: f32,
    pub fs: f32,
    pub drift: f32,
    pub seal: f32,
    pub strength: f32,
    pub sun: f32,
    pub peak: f32,
    pub impact: f32,
    pub cut: f32,
    pub pivot: Vec2,
    pub cs: f32,
    pub sn: f32,
    pub s_scale: f32,
    pub cos_tilt: f32,
    pub sin_tilt: f32,
    pub jewel: f32,
    pub gem: Vec4,
    pub gem_box: UVec4,
    pub strip0: f32,
    pub reach: f32,
    pub pad1: f32,
    pub pad2: f32,
    pub cull: Vec4,
    pub shapes: [ShapeGpu; 24],
    pub planes: [PlaneGpu; 12],
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct Finish {
    pub size: UVec2,
    pub low: UVec2,
    pub bloom: f32,
    pub fade: f32,
    pub frame: u32,
    pub pad: u32,
    pub weights: [Vec4; 21],
}

pub struct Logo {
    pub shapes: Vec<Vec<Vec<Vec2>>>,
}

impl Logo {
    pub fn parse() -> Self {
        let mut shapes = Vec::new();
        for line in LOGO_PATHS.lines() {
            let mut paths: Vec<Vec<Vec2>> = Vec::new();
            let mut words = line.split_whitespace();
            while let Some(word) = words.next() {
                if word == "M" {
                    paths.push(Vec::new());
                }
                if word != "Z" {
                    let mut number = || words.next().and_then(|w| w.parse::<f32>().ok()).unwrap_or(0.0);
                    let point = Vec2::new(number(), number());
                    if let Some(path) = paths.last_mut() {
                        path.push(point);
                    }
                }
            }
            shapes.push(paths);
        }
        Self { shapes }
    }

    pub fn edge_count(&self) -> usize {
        DRAWN.iter().map(|&id| self.shapes.get(id).map_or(0, |s| s.iter().map(Vec::len).sum::<usize>())).sum()
    }
}

// PORT(choice): the intro is drawn at the picture's own size and aspect: r = min(height / 1080, width / 1440), the
// 1920 x 1080 composition centred on whole pixels. 16:9 shows it whole (at 1920 x 1080 the source's own frame, pixel
// for pixel); a wider window shows it at full height and the background beyond its sides (video.cpp's background is a
// function of the position: terrain lines, grid, fog and vignette go on, the relief masked off past 958 units as in
// the source, on the right past 958 units plus the travel's reach once it travels on past 7.1 s), a narrower one down to 4:3 at full height with its sides cut (the logo spans 860 units at rest), and
// below 4:3 the middle 1440 units across with the background above and below. No black bars; the console has no
// intro of the port's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Framing {
    pub size: UVec2,
    pub r: f32,
    pub origin: Vec2,
    pub atlas: UVec2,
}

impl Framing {
    pub fn new(size: UVec2) -> Self {
        let px = size.as_vec2();
        let r = (px.y / UNITS.y).min(px.x / NARROWEST);
        let origin = ((px - UNITS * r) / 2.0).floor();
        let atlas = ((UNITS + Vec2::new(ground_reach(), 0.0)) * r).round().as_uvec2().max(UVec2::splat(2));
        Self { size, r, origin, atlas }
    }

    pub fn view(&self) -> (Vec2, Vec2) {
        ((Vec2::ZERO - self.origin) / self.r, (self.size.as_vec2() - self.origin) / self.r)
    }
}

// PORT(choice): past the source's 7.0 s (while the sound holds for a longer boot) the scene's time eases from 7.0 to
// 7.1 s and stops there, so the logo, the wordmark and the gem stay as they end; the terrain goes on moving
// ([`ground`], which takes the real time), and the fog's drift and the grain keep the real time. The console has no
// intro of the port's.
pub fn hold(t: f32) -> f32 {
    const END: f32 = 7.0;
    const EASE: f32 = 0.1;
    if t <= END { t } else { END + EASE * (1.0 - (-(t - END) / EASE).exp()) }
}

pub const LONGEST_S: f32 = 150.0;

pub fn plume_range(framing: &Framing) -> (IVec2, UVec2) {
    plume_range_until(framing, LONGEST_S)
}

pub fn plume_range_until(framing: &Framing, end: f32) -> (IVec2, UVec2) {
    const FRONT: f32 = 1.15;
    let (lo, hi) = framing.view();
    let corners = [lo - Vec2::new(960.0, 520.0), hi - Vec2::new(960.0, 520.0)];
    let (mut min, mut max) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
    let steps = (end * 60.0) as u32;
    for step in 0..=steps {
        let t = step as f32 / 60.0;
        let c = held_camera(t);
        let d = drift(t);
        for &x in &[corners[0].x, corners[1].x] {
            for &z in &[corners[0].y, corners[1].y] {
                let fx = (x - c.fog_x) * c.fc + (z - 0.85 * c.rise) * c.fs;
                let fy = (z - 0.85 * c.rise) * c.fc - (x - c.fog_x) * c.fs;
                let (dxm, dym) = (0.76 * fx, 0.78 * fy);
                let lookups = [
                    (Vec2::new(0.86 * dxm - 58.0 * d, 0.88 * dym + 305.0), Vec2::ZERO),
                    (Vec2::new(dxm - 39.0 * d, dym), Vec2::new(50.0, 33.0) * FRONT),
                    (Vec2::new(0.95 * dxm - 68.0 * d + 234.0, 0.96 * dym - 348.0), Vec2::ZERO),
                ];
                for (at, spread) in lookups {
                    min = min.min(at - spread);
                    max = max.max(at + spread);
                }
            }
        }
    }
    let origin = (min + 1536.0).floor().as_ivec2() - IVec2::splat(2);
    let end = (max + 1536.0).ceil().as_ivec2() + IVec2::splat(3);
    (origin, (end - origin).max(IVec2::splat(2)).as_uvec2())
}

struct Mt19937 {
    state: [u32; 624],
    index: usize,
}

impl Mt19937 {
    fn new(seed: u32) -> Self {
        let mut state = [0u32; 624];
        state[0] = seed;
        for i in 1..624 {
            state[i] = 1_812_433_253u32.wrapping_mul(state[i - 1] ^ (state[i - 1] >> 30)).wrapping_add(i as u32);
        }
        Self { state, index: 624 }
    }

    fn next(&mut self) -> u32 {
        if self.index >= 624 {
            for i in 0..624 {
                let y = (self.state[i] & 0x8000_0000) | (self.state[(i + 1) % 624] & 0x7fff_ffff);
                let mut v = self.state[(i + 397) % 624] ^ (y >> 1);
                if y & 1 != 0 {
                    v ^= 0x9908_b0df;
                }
                self.state[i] = v;
            }
            self.index = 0;
        }
        let mut y = self.state[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }
}

pub fn grains() -> Vec<f32> {
    let mut mt = Mt19937::new(2143);
    let mut random01 = move || mt.next() as f32 / 4_294_967_296.0;
    let mut out = Vec::with_capacity(8 * GRAINS);
    for _ in 0..GRAINS {
        let birth = (0.055 + 1.41 * f64::from(random01())) as f32;
        let m = track(birth);
        let (k, v, w, r, j) = (random01(), random01(), random01(), random01(), random01());
        out.extend_from_slice(&[birth, m, ridge(m), k, v, w, r.powf(5.0), j]);
    }
    out
}

pub fn xorshift_columns(width: u32, run: u32) -> Vec<u32> {
    let run = run.max(1);
    let mut columns: [u32; 32] = std::array::from_fn(|bit| 1u32 << bit);
    let mut out = Vec::with_capacity(32 * width.div_ceil(run) as usize);
    for x in 0..width {
        for c in &mut columns {
            *c ^= *c << 13;
            *c ^= *c >> 17;
            *c ^= *c << 5;
        }
        if x % run == 0 {
            out.extend_from_slice(&columns);
        }
    }
    out
}

pub fn bloom_weights(r: f32) -> [Vec4; 21] {
    let mut w = [0.0f32; TAPS];
    let mut total = 0.0f32;
    for (i, k) in (-40i32..=40).enumerate() {
        let k = k as f32;
        w[i] = (f64::from((-sq(k / (6.0 * r))).exp()) + 0.13 * f64::from((-sq(k / (17.0 * r))).exp())) as f32;
        total += w[i];
    }
    let mut out = [Vec4::ZERO; 21];
    for (i, v) in w.iter().enumerate() {
        out[i / 4][i % 4] = v / total;
    }
    out
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x)
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a.x * b.x + a.y * b.y + a.z * b.z
}

fn unit(v: Vec3) -> Vec3 {
    v * (1.0 / dot(v, v).sqrt())
}

pub fn gem_planes() -> [PlaneGpu; 12] {
    let a = [Vec3::new(-1.0, -0.692, 0.0), Vec3::new(1.0, -0.692, 0.0), Vec3::new(0.0, 1.384, 0.0)];
    let front = a.map(|p| p * 0.72 + Vec3::new(0.0, 0.0, -0.235));
    let rear = a.map(|p| p * 0.84 + Vec3::new(0.0, 0.0, 0.135));
    let mut planes = Vec::with_capacity(12);
    let mut facet = |a: Vec3, d: Vec3, e: Vec3| {
        let mut n = unit(cross(d - a, e - a));
        if dot(n, a) < 0.0 {
            n *= -1.0;
        }
        planes.push(PlaneGpu { n, k: dot(n, a) });
    };
    for i in 0..3 {
        let j = (i + 1) % 3;
        facet(a[i], a[j], front[i]);
        facet(a[i], a[j], rear[i]);
        facet(front[i], front[j], Vec3::new(0.06, -0.12, -0.345));
        facet(rear[i], rear[j], Vec3::new(-0.15, 0.12, 0.43));
    }
    std::array::from_fn(|i| planes[i])
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fade {
    In,
    Source,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrameTimes {
    pub frame: u32,
    pub subs: Vec<f32>,
    pub t: f32,
}

impl FrameTimes {
    pub fn at(t: f64, exact: bool) -> Self {
        let t = t.clamp(0.0, f64::from(LONGEST_S));
        let position = t * 60.0;
        let frame = position.round() as u32;
        let ns: u32 = if frame < SUPERSAMPLED_FRAMES { SUBFRAMES as u32 } else { 1 };
        let at = if exact { frame as f32 } else { position as f32 };
        let subs = (0..ns).map(|k| (at + 0.49 * ((k as f32 + 0.5) / ns as f32 - 0.5)) / 60.0).collect();
        let t = if exact { frame as f32 / 60.0 } else { t as f32 };
        Self { frame, subs, t }
    }

    pub fn finish(&self, framing: &Framing, fade: Fade, weights: [Vec4; 21]) -> Finish {
        let t = f64::from(self.t);
        let held = f64::from(hold(self.t));
        let bloom = (0.085 + 0.20 * f64::from(1.0 - s(((held - 1.42) / 0.42) as f32))) as f32;
        let fade_in = s((t / 0.26) as f32);
        let fade = match fade {
            Fade::In => fade_in,
            Fade::Source => fade_in * s(((6.78 - t) / 1.68) as f32),
        };
        let size = framing.size;
        Finish { size, low: size / 8, bloom, fade, frame: self.frame, pad: 0, weights }
    }
}

pub struct Layout {
    pub framing: Framing,
    pub plume: (IVec2, UVec2),
    pub logo: Logo,
    pub planes: [PlaneGpu; 12],
    pub edges: u32,
    pub edges_at: u32,
}

impl Layout {
    pub fn new(framing: Framing) -> Self {
        let logo = Logo::parse();
        let edges = logo.edge_count() as u32;
        let edges_at = (8 * GRAINS / 4) as u32;
        Self { framing, plume: plume_range(&framing), logo, planes: gem_planes(), edges, edges_at }
    }

    pub fn hit_floats(&self) -> u64 {
        (DRAWN.len() as u64 + u64::from(self.edges)) * u64::from(self.framing.size.y)
    }

    pub fn params(&self, t: f32, fog_t: f32, sub: u32, subs: u32, edges: &mut Vec<[f32; 4]>) -> Params {
        let f = &self.framing;
        let (travel, rise) = ground(fog_t);
        let c = camera_with(t, travel, rise);
        let t64 = f64::from(t);
        let (lo, hi) = f.view();
        let mut p = Params {
            size: f.size,
            atlas: f.atlas,
            plume_origin: self.plume.0,
            plume_size: self.plume.1,
            r: f.r,
            ox: f.origin.x,
            oy: f.origin.y,
            t,
            sub,
            subs,
            shape_count: DRAWN.len() as u32,
            ca: c.ca,
            sa: c.sa,
            xoff: c.xoff,
            yoff: c.yoff,
            shift: c.shift,
            rise: c.rise,
            gc: c.gc,
            gs: c.gs,
            aim: c.aim,
            hot: c.hot,
            fog_x: c.fog_x,
            fc: c.fc,
            fs: c.fs,
            drift: drift(fog_t),
            seal: c.seal,
            strength: c.strength,
            sun: c.sun,
            peak: c.peak,
            impact: c.impact,
            cut: c.cut,
            pivot: c.pivot,
            cs: c.cs,
            sn: c.sn,
            s_scale: c.scale,
            cos_tilt: c.tilt.cos(),
            sin_tilt: c.tilt.sin(),
            // PORT(choice): the powder is culled 10 units outside the picture's view (video.cpp: outside -10 … 1930 x
            // -10 … 1090, its frame), so a window wider than 16:9 shows the grains its frame leaves out; at 16:9 the
            // same rectangle. The console has no intro of the port's.
            cull: Vec4::new(lo.x - 10.0, lo.y - 10.0, hi.x + 10.0, hi.y + 10.0),
            reach: reach(fog_t),
            planes: self.planes,
            ..Params::default()
        };
        let appear = release(((t64 - 1.483) / 0.297) as f32);
        let line = release(((t64 - 1.53) / 0.445) as f32);
        let jewel = release(((t64 - 1.579) / 0.395) as f32);
        p.jewel = jewel;
        let wordmark = t >= 1.32;
        p.flags = u32::from(wordmark) | if wordmark && jewel > 0.0 { 2 } else { 0 };
        let mut hit_base = (DRAWN.len() as u32) * f.size.y;
        let region = self.edges_at + sub * self.edges;
        let first = edges.len();
        for (si, &id) in DRAWN.iter().enumerate() {
            let title = id >= 13;
            let open = if title { appear } else { line };
            let (cx, cy, angle, kind, shown) = match id {
                0 | 1 => (c.pivot.x, c.pivot.y, c.tilt, KIND_TRACK, t >= 1.17),
                2 | 3 => (c.pivot.x, c.pivot.y, c.tilt, KIND_LOGO, true),
                23 => (960.0, 521.0, 0.0, KIND_JEWEL, wordmark && jewel > 0.0),
                _ => {
                    let shift = if title { 26.0 * (1.0 - open) } else { -8.0 * (1.0 - open) };
                    (960.0, 521.0 + shift, 0.0, if title { KIND_TITLE } else { KIND_LINE }, wordmark)
                }
            };
            let before = edges.len();
            let start = region + (before - first) as u32;
            let (mut low, mut high) = (f.size.y as f32, 0.0f32);
            for path in &self.logo.shapes[id] {
                let mut prev = Vec2::ZERO;
                for j in 0..=path.len() {
                    let q = path[j % path.len()];
                    let q = (Vec2::new(cx, cy) + rz(q - Vec2::new(1500.0, 730.0), angle) * c.scale) * f.r + f.origin;
                    if j > 0 {
                        edges.push([prev.x, prev.y, q.x, q.y]);
                    }
                    low = low.min(q.y);
                    high = high.max(q.y);
                    prev = q;
                }
            }
            let count = (edges.len() - before) as u32;
            let row_lo = 0i32.max(low as i32) as u32;
            let row_hi = (f.size.y as i32).min((high + 1.0) as i32).max(0) as u32;
            let (row_lo, row_hi) = if shown && row_lo < row_hi { (row_lo, row_hi) } else { (0, 0) };
            let width = if title { 1240.0 } else { 1220.0 };
            let shift = if title { 26.0 * (1.0 - open) } else { -8.0 * (1.0 - open) };
            p.shapes[si] = ShapeGpu {
                edge_start: start,
                edge_count: count,
                row_lo,
                row_hi,
                hit_base,
                kind,
                open,
                shift,
                width,
                ..ShapeGpu::default()
            };
            hit_base += (row_hi - row_lo) * count;
        }
        if p.flags & 2 != 0 {
            let (cx, cy, size) = (960.0f32, (521.0 + 384.3 * f64::from(c.scale)) as f32, 64.0 * c.scale);
            p.gem = Vec4::new(cx, cy, size, (f64::from(jewel) * (0.81 + f64::from(c.impact))) as f32);
            let y0 = 0i32.max(((cy - size * 1.6) * f.r + f.origin.y) as i32);
            let y1 = (f.size.y as i32).min(((cy + size * 1.6) * f.r + f.origin.y + 1.0) as i32);
            let x0 = 0i32.max(((cx - size * 1.6) * f.r + f.origin.x) as i32);
            let x1 = (f.size.x as i32).min(((cx + size * 1.6) * f.r + f.origin.x + 1.0) as i32);
            p.gem_box = UVec4::new(x0 as u32, y0 as u32, x1.max(0) as u32, y1.max(0) as u32);
            p.strip0 = (0.12 * (t64 * 3.3).sin() + 0.85 * f64::from(1.0 - s((t64 / 1.35) as f32))) as f32;
        }
        p
    }
}
