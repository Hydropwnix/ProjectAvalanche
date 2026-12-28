struct Shape {
    edge_start: u32,
    edge_count: u32,
    row_lo: u32,
    row_hi: u32,
    hit_base: u32,
    kind: u32,
    open: f32,
    shift: f32,
    width: f32,
    pad0: f32,
    pad1: f32,
    pad2: f32,
}

struct Plane {
    n: vec3<f32>,
    k: f32,
}

struct Params {
    size: vec2<u32>,
    atlas: vec2<u32>,
    plume_origin: vec2<i32>,
    plume_size: vec2<u32>,
    r: f32,
    ox: f32,
    oy: f32,
    t: f32,
    sub: u32,
    subs: u32,
    shape_count: u32,
    flags: u32,
    ca: f32,
    sa: f32,
    xoff: f32,
    yoff: f32,
    shift: f32,
    rise: f32,
    gc: f32,
    gs: f32,
    aim: vec2<f32>,
    hot: vec2<f32>,
    fog_x: f32,
    fc: f32,
    fs: f32,
    drift: f32,
    seal: f32,
    strength: f32,
    sun: f32,
    peak: f32,
    impact: f32,
    cut: f32,
    pivot: vec2<f32>,
    cs: f32,
    sn: f32,
    s_scale: f32,
    cos_tilt: f32,
    sin_tilt: f32,
    jewel: f32,
    gem: vec4<f32>,
    gem_box: vec4<u32>,
    strip0: f32,
    reach: f32,
    pad1: f32,
    pad2: f32,
    cull: vec4<f32>,
    shapes: array<Shape, 24>,
    planes: array<Plane, 12>,
}

struct Finish {
    size: vec2<u32>,
    low: vec2<u32>,
    bloom: f32,
    fade: f32,
    frame: u32,
    pad: u32,
    weights: array<vec4<f32>, 21>,
}

@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var<uniform> fin: Finish;
@group(1) @binding(0) var<storage, read_write> relief_map: array<f32>;
@group(1) @binding(1) var<storage, read_write> plume: array<f32>;
@group(1) @binding(2) var<storage, read_write> ice: array<f32>;
@group(1) @binding(3) var<storage, read_write> work: array<f32>;
@group(1) @binding(4) var<storage, read_write> powder: array<atomic<u32>>;
@group(1) @binding(5) var<storage, read_write> inputs: array<f32>;
@group(1) @binding(6) var<storage, read_write> hits: array<f32>;
@group(1) @binding(7) var<storage, read_write> xorshift: array<u32>;
@group(1) @binding(8) var output: texture_storage_2d<rgba8unorm, write>;

const WHITE: vec3<f32> = vec3<f32>(240.0, 252.0, 255.0);
const CYAN: vec3<f32> = vec3<f32>(63.0, 210.0, 255.0);
const BLUE: vec3<f32> = vec3<f32>(0.0, 85.0, 155.0);
const ICE_W: u32 = 3000u;
const ICE_H: u32 = 1200u;
const GRAINS: u32 = 8200u;
const POWDER_ONE: f32 = 262144.0;
const KIND_LOGO: u32 = 0u;
const KIND_TRACK: u32 = 1u;
const KIND_LINE: u32 = 2u;
const KIND_TITLE: u32 = 3u;
const KIND_JEWEL: u32 = 4u;

fn sat(v: f32) -> f32 {
    return min(1.0, max(0.0, v));
}

fn s(v0: f32) -> f32 {
    let v = sat(v0);
    return v * v * (3.0 - 2.0 * v);
}

fn b(v: f32) -> f32 {
    let a = sat(1.0 - v * v);
    return a * a * a;
}

fn sq(a: f32) -> f32 {
    return a * a;
}

fn roundf(v: f32) -> f32 {
    let t = trunc(v);
    if abs(v - t) >= 0.5 {
        return t + sign(v);
    }
    return t;
}

fn remainderf(v: f32, d: f32) -> f32 {
    return v - d * round(v / d);
}

fn noise(x: i32, y: i32) -> f32 {
    var k = bitcast<u32>(x) * 317527u + bitcast<u32>(y) * 1019917u;
    k ^= k >> 16u;
    k *= 0x7feb352du;
    k ^= k >> 15u;
    k *= 0x846ca68bu;
    k ^= k >> 16u;
    return f32(k) * (1.0 / 4294967296.0) - 0.5;
}

fn rock(x: f32, y: f32) -> f32 {
    let fi = floor(x);
    let fj = floor(y);
    let i = i32(fi);
    let j = i32(fj);
    let a = s(x - fi);
    let c = s(y - fj);
    return (noise(i, j) * (1.0 - a) + noise(i + 1, j) * a) * (1.0 - c)
        + (noise(i, j + 1) * (1.0 - a) + noise(i + 1, j + 1) * a) * c;
}

fn cloud(x0: f32, y0: f32) -> f32 {
    var n = 0.0;
    var w = 1.0;
    var x = x0;
    var y = y0;
    for (var k = 0; k < 8; k++) {
        n += w * rock(x, y);
        let u = x * 1.63 + y * 1.24;
        y = y * 1.63 - x * 1.24 + 39.0;
        x = u + 17.0;
        w *= 0.57;
    }
    return n;
}

fn ridge(x: f32) -> f32 {
    if x < -227.0 {
        return -313.0 + (-227.0 - x) * 0.964;
    }
    if x < -184.0 {
        return -313.0 + (x + 227.0) * 0.93;
    }
    if x < 2.0 {
        return -273.0 - (x + 184.0) * 1.188;
    }
    if x < 190.0 {
        return -494.0 + (x - 2.0) * 1.245;
    }
    if x < 230.0 {
        return -260.0 - (x - 190.0) * 1.575;
    }
    return -323.0 + (x - 230.0) * 1.01;
}

fn terrain(x: f32, y: f32) -> f32 {
    let u = x + 73.0 * sin(0.008 * y + 0.003 * x) + 22.0 * sin(0.017 * y - 0.012 * x);
    let v = y + 78.0 * sin(0.005 * x - 0.004 * y) + 18.0 * cos(0.021 * x + 0.011 * y);
    let a = (u - 210.0) * 0.77 + (v - 890.0) * 0.46;
    let d = (v - 890.0) * 1.06 - (u - 210.0) * 0.52;
    let e = (u - 1790.0) * 0.62 + (v - 180.0) * 0.73;
    let f = (v - 180.0) * 1.13 - (u - 1790.0) * 0.47;
    return 735.0 * exp(-(a * a / 327000.0 + d * d / 112000.0)) + 790.0 * exp(-(e * e / 373000.0 + f * f / 124000.0))
        + 57.0 * sin(u * 0.0083 + v * 0.006) + 33.0 * cos(v * 0.013 - u * 0.009) + 12.0 * sin(x * 0.029 + y * 0.012)
        + 5.0 * sin(x * 0.034 - y * 0.041) + 2.0 * cos(y * 0.073 + x * 0.055);
}

@compute @workgroup_size(8, 8, 1)
fn relief(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= p.atlas.x || id.y >= p.atlas.y {
        return;
    }
    let r = p.r;
    let x = f32(id.x) / r;
    let y = f32(id.y) / r;
    let h = terrain(x, y);
    let up = terrain(x, f32(max(i32(id.y) - 1, 0)) / r);
    let left = terrain(f32(max(i32(id.x) - 1, 0)) / r, y);
    let slope = sqrt(sq(h - up) + sq(h - left) + 0.006) * r;
    let dist = abs(remainderf(h, 24.0)) / slope;
    let major = abs(remainderf(h, 120.0)) < 10.0;
    let mask = s((abs(x - 960.0) + 0.52 * abs(y - 520.0) - 86.0) / 640.0) * (0.59 + 0.41 * s((h - 22.0) / 330.0));
    let line = select(b(dist / 1.02) * 33.0, b(dist / 1.57) * 55.0, major);
    relief_map[id.y * p.atlas.x + id.x] = mask * (line + 0.012 * max(0.0, h));
}

@compute @workgroup_size(8, 8, 1)
fn weather(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= p.plume_size.x || id.y >= p.plume_size.y {
        return;
    }
    let i = p.plume_origin.x + i32(id.x);
    let j = p.plume_origin.y + i32(id.y);
    let x = f32(i - 1536) * 0.005 + 12.7;
    let y = f32(j - 1536) * 0.007 + 6.2;
    let u = x + 0.87 * cloud(0.8 * x, 0.8 * y);
    let v = y + 0.75 * cloud(0.83 * x + 89.0, 0.83 * y + 23.0);
    plume[id.y * p.plume_size.x + id.x] = cloud(u + 0.52 * cloud(u + 10.0, v), v + 0.59 * cloud(u - 9.0, v + 6.0));
}

@compute @workgroup_size(8, 8, 1)
fn create_ice(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= ICE_W || id.y >= ICE_H {
        return;
    }
    let x = f32(id.x) / 3.0 - 500.0;
    let y = f32(id.y) / 2.0 - 600.0;
    let q = abs(x);
    let h = y - ridge(x);
    let clouds = rock(x * 0.023, y * 0.023) * 0.76 + rock(0.054 * x, 0.054 * y) * 0.38 + rock(0.12 * x, 0.12 * y) * 0.18;
    let grain = noise(i32(id.x), i32(id.y));
    let rough = clouds * 4.0 + grain * 0.7;
    var facet = y + 440.0 - q * 1.185;
    if x < -173.0 {
        facet = y + 274.0 - (q - 220.0) * 0.79;
    }
    if x > 195.0 {
        facet = y + 273.0 - (x - 234.0) * 0.83;
    }
    let d = facet + rough;
    var f = 0.0;
    var crack = 0.0;
    for (var k = 0u; k < 4u; k++) {
        let sc = f32(1u << k);
        let u = (0.026 * x + 0.009 * y) * sc + 0.10 * clouds;
        let v = (0.014 * y - 0.004 * x) * sc;
        let m = rock(u, v) + rock(u * 0.46, v * 1.5) * 0.49;
        f += (0.8 * m + 0.095 * select(-1.0, 1.0, m > 0.0)) / sc;
        crack += b((m - 0.03) * 62.0) / sc;
    }
    let spec = 0.3 + f * 0.48 + clouds * 0.51 + 0.038 * grain;
    let bevel = b(d / 3.5) + 0.46 * b(d / 10.0) + 0.47 * b((h + rough - 2.0) / 6.0);
    let bottom = vec3<f32>(1.0, 15.0, 37.0) + vec3<f32>(8.0, 107.0, 177.0) * max(0.0, spec + 0.56 * b((d - 49.0) / 49.0))
        + vec3<f32>(0.0, 52.0, 80.0) * b((x + rough) / 16.0);
    let top = vec3<f32>(6.0, 70.0, 113.0)
        + vec3<f32>(35.0, 151.0, 154.0) * max(0.0, 0.44 + spec + select(0.0, 0.25, x > 0.0));
    let col = bottom + (top - bottom) * s(-d / 1.35 + 0.5)
        + vec3<f32>(109.0, 165.0, 197.0) * (0.62 * bevel + 0.45 * crack + 0.035 * grain);
    let at = 3u * (id.y * ICE_W + id.x);
    ice[at] = col.x;
    ice[at + 1u] = col.y;
    ice[at + 2u] = col.z;
}

fn world(x: f32, y: f32) -> vec2<f32> {
    let q = vec2<f32>(x * p.cos_tilt - y * p.sin_tilt, x * p.sin_tilt + y * p.cos_tilt);
    return p.pivot + q * p.s_scale;
}

@compute @workgroup_size(64, 1, 1)
fn particles(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= GRAINS {
        return;
    }
    let g = 8u * id.x;
    let birth = inputs[g];
    let u = p.t - birth;
    if u < 0.0 || u > 0.93 {
        return;
    }
    let m = inputs[g + 1u];
    let ridge_m = inputs[g + 2u];
    let k = inputs[g + 3u];
    let v = inputs[g + 4u];
    let w = inputs[g + 5u];
    let r5 = inputs[g + 6u];
    let j = inputs[g + 7u];
    let z = 1.0 + u * (0.5 - k) * 1.2;
    let dx = (w - 0.65) * 282.0 * u;
    let dy = -(22.0 + 274.0 * v * v) * u + 204.0 * u * u;
    let centre = vec2<f32>(960.0, 521.0);
    let at = centre + (world(m + dx, ridge_m + dy + 6.0 * j) - centre) * (1.0 / z);
    let radius = clamp((0.078 + 0.46 * r5) * p.s_scale / z, 0.46, 4.0);
    let strength = s((0.85 - u) / 0.72) * (0.14 + 0.97 * j) * (0.5 + 0.5 * p.sun) * s(u / 0.018);
    if at.x < p.cull.x || at.x > p.cull.z || at.y < p.cull.y || at.y > p.cull.w {
        return;
    }
    let rr = 2.0 * radius * p.r;
    let px = at.x * p.r + p.ox;
    let py = at.y * p.r + p.oy;
    let y1 = min(i32(p.size.y), i32(py + rr + 1.0));
    let x1 = min(i32(p.size.x), i32(px + rr + 1.0));
    for (var y = max(0, i32(py - rr)); y < y1; y++) {
        for (var x = max(0, i32(px - rr)); x < x1; x++) {
            let weight = strength * b((sq(f32(x) - px) + sq(f32(y) - py)) / (rr * rr));
            let fixed = u32(weight * POWDER_ONE + 0.5);
            if fixed > 0u {
                atomicAdd(&powder[u32(y) * p.size.x + u32(x)], fixed);
            }
        }
    }
}

@compute @workgroup_size(64, 1, 1)
fn spans(@builtin(global_invocation_id) id: vec3<u32>) {
    let index = id.y;
    if index >= p.shape_count {
        return;
    }
    let shape = p.shapes[index];
    let row = shape.row_lo + id.x;
    if row >= shape.row_hi {
        return;
    }
    let y = f32(row) + 0.5;
    let base = shape.hit_base + (row - shape.row_lo) * shape.edge_count;
    var n = 0u;
    for (var e = 0u; e < shape.edge_count; e++) {
        let at = 4u * (shape.edge_start + e);
        let px = inputs[at];
        let py = inputs[at + 1u];
        let qx = inputs[at + 2u];
        let qy = inputs[at + 3u];
        if (py > y) != (qy > y) {
            let x = px + (y - py) * (qx - px) / (qy - py);
            var i = n;
            while i > 0u && hits[base + i - 1u] > x {
                hits[base + i] = hits[base + i - 1u];
                i--;
            }
            hits[base + i] = x;
            n++;
        }
    }
    hits[index * p.size.y + row] = f32(n);
}

fn fog(x0: f32, y0: f32) -> f32 {
    let x = x0 + 1536.0;
    let y = y0 + 1536.0;
    let fi = floor(x);
    let fj = floor(y);
    let a = x - fi;
    let c = y - fj;
    let i = clamp(i32(fi) - p.plume_origin.x, 0, i32(p.plume_size.x) - 2);
    let j = clamp(i32(fj) - p.plume_origin.y, 0, i32(p.plume_size.y) - 2);
    let at = u32(j) * p.plume_size.x + u32(i);
    let w = p.plume_size.x;
    return (plume[at] * (1.0 - a) + plume[at + 1u] * a) * (1.0 - c) + (plume[at + w] * (1.0 - a) + plume[at + w + 1u] * a) * c;
}

fn background(xx: f32, yy: f32) -> vec3<f32> {
    let X = xx - 960.0;
    let Z = yy - 520.0;
    let l = b(X / 1120.0) * b(Z / 790.0);
    let sweep = b((abs(X) + 0.23 * abs(Z) - 1120.0 * (p.t - 1.43)) / 342.0);
    let U = X * p.ca + Z * p.sa + p.xoff;
    let VV = Z * p.ca - X * p.sa + p.yoff;
    let u = (U + 960.0) * p.r;
    let v = (VV + 540.0) * p.r;
    let i = clamp(i32(u), 0, i32(p.atlas.x) - 2);
    let j = clamp(i32(v), 0, i32(p.atlas.y) - 2);
    let h = sat(u - f32(i));
    let k = sat(v - f32(j));
    let at = u32(j) * p.atlas.x + u32(i);
    let aw = p.atlas.x;
    var contours = (relief_map[at] * (1.0 - h) + relief_map[at + 1u] * h) * (1.0 - k)
        + (relief_map[at + aw] * (1.0 - h) + relief_map[at + aw + 1u] * h) * k;
    contours *= s((958.0 - max(-U, U - p.reach)) / 67.0) * s((538.0 - abs(VV)) / 42.0);
    let gx = (X - 0.34 * p.shift) * p.gc + (Z - 0.54 * p.rise) * p.gs + 0.16 * p.aim.x;
    let gy = (Z - 0.54 * p.rise) * p.gc - (X - 0.34 * p.shift) * p.gs + 0.16 * p.aim.y - 20.0;
    let dx = abs(gx - roundf(gx / 296.0) * 296.0);
    let dy = abs(gy - roundf(gy / 224.0) * 224.0);
    let gxline = sat((0.87 - dx) * 1.6);
    let gyline = sat((0.87 - dy) * 1.6);
    let ticks = gxline * sat((3.0 - abs(gy - 15.0 * roundf(gy / 15.0))) * 1.3)
        + gyline * sat((3.0 - abs(gx - 15.0 * roundf(gx / 15.0))) * 1.3);
    let lines = 11.0 * ticks + 44.0 * (gxline * sat(6.0 - dy) + gyline * sat(6.0 - dx));
    let fx = (X - p.fog_x) * p.fc + (Z - 0.85 * p.rise) * p.fs;
    let fy = (Z - 0.85 * p.rise) * p.fc - (X - p.fog_x) * p.fs;
    let dxm = 0.76 * fx;
    let dym = 0.78 * fy;
    let front = fog(0.86 * dxm - 58.0 * p.drift, 0.88 * dym + 305.0);
    let veil = fog(dxm - 39.0 * p.drift + front * 50.0, dym + front * 33.0);
    let thin = fog(0.95 * dxm - 68.0 * p.drift + 234.0, 0.96 * dym - 348.0);
    let bank = b((fy + 0.394 * fx + 63.0 + 125.0 * front) / 595.0) + 0.55 * b((fy - 0.20 * fx - 25.0) / 490.0);
    let density = s(0.48 + veil * 0.94 + front * 0.43 + thin * 0.28);
    let vapour = 0.155 * bank * (0.065 + 0.935 * density) * (0.86 + 0.42 * thin);
    let falloff = sq(X / 1050.0) + sq(Z / 657.0);
    let vignette = 1.0 - 0.81 * s((falloff - 0.115) / 1.19);
    let blend = (0.49 + 1.23 * density) * (1.0 - 0.66 * s(0.19 + front * 1.02 + thin * 0.38)) + 0.12;
    let ink = blend * contours * (1.17 + 0.77 * sweep) * (0.74 + 0.26 * p.seal) + lines * (1.0 - 0.82 * l) * p.strength;
    let ax = xx - p.hot.x;
    let ay = yy - p.hot.y;
    let air = b(ax / 725.0) * b(ay / 512.0) * p.sun;
    let core = b(ax / 172.0) * b(ay / 121.0) * p.sun;
    let flash = b(ax / 830.0) * b(ay / 3.2) * p.peak;
    let mist = b((fy + 0.42 * fx + 65.0 - 7.0 * p.drift) / 380.0) * l;
    return (vec3<f32>(0.25, 0.78, 1.0) * ink + vec3<f32>(4.0, 7.0, 10.0) + vec3<f32>(3.0, 9.0, 13.0) * l
        + vec3<f32>(0.65, 3.55, 4.87) * mist + vec3<f32>(2.0, 15.0, 22.0) * (b(X / 460.0) * b((Z + 115.0) / 320.0) * p.seal)
        + CYAN * (p.impact * 0.22 * l) + vec3<f32>(10.0, 66.0, 100.0) * (air * (0.53 + 0.47 * p.peak))
        + vec3<f32>(75.0, 151.0, 175.0) * (core * (0.44 + 0.62 * p.peak) + 0.35 * flash)
        + vec3<f32>(35.0, 61.0, 75.0) * (vapour * (0.62 + 0.18 * p.seal + p.impact * 0.08 + 0.14 * core)
            * (1.0 - 0.65 * l * b(X / 645.0) * b(Z / 350.0)))) * vignette;
}

fn shade(shape: Shape, xx: f32, yy: f32, edge: f32, old: vec3<f32>) -> vec3<f32> {
    switch shape.kind {
        case KIND_TRACK, KIND_LOGO: {
            let x = (xx - p.pivot.x) * p.cs + (yy - p.pivot.y) * p.sn;
            let y = (yy - p.pivot.y) * p.cs - (xx - p.pivot.x) * p.sn;
            let delta = p.cut - x;
            let h = y - ridge(x);
            let reveal = s((delta + 51.0 - h * 0.12) / 62.0);
            let hotlight = b(delta / 80.0) * p.sun;
            let gloss = b((x + 0.41 * y - 880.0 * (p.t - 2.57)) / 158.0);
            if shape.kind == KIND_TRACK {
                return old + (vec3<f32>(135.0, 211.0, 228.0) * (0.82 + 0.51 * gloss) - old)
                    * s((p.t - 1.22 - abs(x) * 0.00031) / 0.36);
            }
            let i = clamp(i32(3.0 * (x + 500.0)), 0, 2999);
            let j = clamp(i32(2.0 * (y + 600.0)), 0, 1199);
            let at = 3u * (u32(j) * ICE_W + u32(i));
            let base = vec3<f32>(ice[at], ice[at + 1u], ice[at + 2u]);
            let rim = b((h - 3.0) / 10.0) + b(edge / 2.5);
            let color = base * (0.34 + 0.81 * p.seal + 0.26 * p.impact + 0.66 * b(delta / 220.0) + 0.37 * gloss)
                + WHITE * (rim * (0.25 + 0.64 * hotlight) + gloss * 0.43 + hotlight * (0.17 + 0.46 * b(h / 51.0)))
                + CYAN * (0.14 * p.seal + 0.32 * b((delta - 44.0) / 156.0));
            return old + (color - old) * reveal;
        }
        case KIND_LINE, KIND_TITLE: {
            let title = shape.kind == KIND_TITLE;
            let d = abs(xx - 960.0) / p.s_scale;
            var a = s((shape.width * shape.open - d - 10.0) / 160.0);
            if title {
                a = s((shape.open * 493.0 - 0.174 * d - ((yy - 521.0 - shape.shift) / p.s_scale - 89.0)) / 106.0);
            }
            let glint = select(b((d - shape.width * shape.open + 100.0) / 116.0), 0.0, title);
            let c = select(vec3<f32>(154.0, 213.0, 229.0), vec3<f32>(244.0, 250.0, 255.0), title);
            return old + (c + WHITE * (0.42 * glint) - old) * a;
        }
        default: {
            return old + (vec3<f32>(88.0, 161.0, 188.0) - old) * p.jewel;
        }
    }
}

fn draw(index: u32, x: u32, y: u32, old: vec3<f32>) -> vec3<f32> {
    let shape = p.shapes[index];
    if y < shape.row_lo || y >= shape.row_hi {
        return old;
    }
    let n = u32(hits[index * p.size.y + y]);
    let base = shape.hit_base + (y - shape.row_lo) * shape.edge_count;
    let fx = f32(x);
    let xx = (fx + 0.5 - p.ox) / p.r;
    let yy = (f32(y) + 0.5 - p.oy) / p.r;
    var v = old;
    for (var i = 0u; i + 1u < n; i += 2u) {
        let l = hits[base + i];
        let r = hits[base + i + 1u];
        if max(0, i32(l)) > i32(x) {
            break;
        }
        if i32(x) < min(i32(p.size.x), i32(r) + 1) {
            let a = sat(min(fx + 1.0, r) - max(fx, l));
            let color = shade(shape, xx, yy, min(r - fx, fx + 1.0 - l) / p.r, v);
            v = v + (color - v) * a;
        }
    }
    return v;
}

fn unit(v: vec3<f32>) -> vec3<f32> {
    return v * (1.0 / sqrt(dot(v, v)));
}

fn env(D: vec3<f32>, P: vec3<f32>) -> vec3<f32> {
    let x = D.x + 0.32 * P.x;
    let y = D.y + 0.32 * P.y;
    let z = D.z + 0.32 * P.z;
    let strip = x * 0.8 + y * 0.48 + z * 0.21 + p.strip0;
    return CYAN * (0.11 + 0.78 * b((y - 0.33) / 0.44) + 0.95 * b((strip + 0.5) / 0.14))
        + WHITE * (2.2 * b((strip + 0.48) / 0.048) + 1.85 * b((y + 0.66) / 0.09) + 1.5 * b((x - 0.84) / 0.05))
        + BLUE * (0.3 + 0.64 * z * z);
}

fn crystal(P0: vec3<f32>, N: vec3<f32>, I: vec3<f32>) -> vec3<f32> {
    let a = -dot(I, N);
    let q = 0.706;
    var D = I * q + N * (q * a - sqrt(1.0 - q * q * (1.0 - a * a)));
    let fresnel = sq(sq(1.0 - a));
    var L = env(I + N * (2.0 * a), P0) * (0.14 + 0.8 * fresnel);
    var P = P0;
    var tr = 1.0;
    for (var k = 0; k < 6; k++) {
        var best = 1e5;
        var n = vec3<f32>(0.0);
        for (var e = 0; e < 12; e++) {
            let f = p.planes[e];
            let den = dot(D, f.n);
            if den < 0.0001 {
                continue;
            }
            let h = (f.k - dot(P, f.n)) / den;
            if h < best {
                best = h;
                n = f.n;
            }
        }
        if best > 100.0 {
            break;
        }
        P = P + D * best;
        tr *= exp(-0.47 * best);
        let c = dot(D, n);
        let w = 1.0 - (1.0 - c * c) / (q * q);
        L = L + vec3<f32>(2.0, 33.0, 63.0) * (tr * best);
        if w > 0.0 {
            let E = D * (1.0 / q) + n * (sqrt(w) - c / q);
            let A = env(E, P);
            L = L + vec3<f32>(A.x * tr * tr, A.y * tr, A.z) * (tr * 0.91);
            tr *= 0.09;
            if tr < 0.08 {
                break;
            }
        }
        D = D - n * (2.0 * c);
    }
    return L;
}

fn gem(x: u32, y: u32, old: vec3<f32>) -> vec3<f32> {
    let cx = p.gem.x;
    let cy = p.gem.y;
    let size = p.gem.z;
    let intensity = p.gem.w;
    let q = vec3<f32>(((f32(x) + 0.5 - p.ox) / p.r - cx) / size, ((f32(y) + 0.5 - p.oy) / p.r - cy) / size, 0.0);
    let d = unit(vec3<f32>(q.x * 0.12, q.y * 0.12, 1.0));
    var normal = vec3<f32>(0.0);
    var lo = -100.0;
    var hi = 100.0;
    var second = -100.0;
    for (var e = 0; e < 12; e++) {
        let f = p.planes[e];
        let n = dot(d, f.n);
        let h = (f.k - dot(q, f.n)) / n;
        if n < 0.0 {
            if h > lo {
                second = lo;
                lo = h;
                normal = f.n;
            } else {
                second = max(second, h);
            }
        } else {
            hi = min(hi, h);
        }
    }
    if lo >= hi {
        return old;
    }
    let X = q + d * lo;
    var col = crystal(X, normal, d);
    let edge = min(hi - lo, lo - second);
    col = col + WHITE * (0.74 * b(edge * size * 0.49) + 0.23 * b(edge * size * 0.087));
    return old * (1.0 - sat(intensity * 1.25)) + col * intensity;
}

@compute @workgroup_size(8, 8, 1)
fn scene(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= p.size.x || id.y >= p.size.y {
        return;
    }
    let x = id.x;
    let y = id.y;
    let pixel = y * p.size.x + x;
    var v = background((f32(x) - p.ox) / p.r, (f32(y) - p.oy) / p.r);
    for (var i = 0u; i < min(4u, p.shape_count); i++) {
        v = draw(i, x, y, v);
    }
    v = v + vec3<f32>(141.0, 219.0, 251.0) * (f32(atomicLoad(&powder[pixel])) / POWDER_ONE);
    if (p.flags & 1u) != 0u {
        for (var i = 4u; i < p.shape_count; i++) {
            v = draw(i, x, y, v);
        }
        if (p.flags & 2u) != 0u && x >= p.gem_box.x && x < p.gem_box.z && y >= p.gem_box.y && y < p.gem_box.w {
            v = gem(x, y, v);
        }
    }
    let at = 3u * pixel;
    var sum = v;
    if p.sub > 0u {
        sum = vec3<f32>(work[at], work[at + 1u], work[at + 2u]) + v;
    }
    if p.subs > 1u && p.sub + 1u == p.subs {
        sum = sum * (1.0 / f32(p.subs));
    }
    work[at] = sum.x;
    work[at + 1u] = sum.y;
    work[at + 2u] = sum.z;
}

fn low_a() -> u32 {
    return 3u * fin.size.x * fin.size.y;
}

fn low_b() -> u32 {
    return low_a() + 3u * fin.low.x * fin.low.y;
}

fn frame_at(x: u32, y: u32) -> vec3<f32> {
    let at = 3u * (y * fin.size.x + x);
    return vec3<f32>(work[at], work[at + 1u], work[at + 2u]);
}

fn low_at(base: u32, x: u32, y: u32) -> vec3<f32> {
    let at = base + 3u * (y * fin.low.x + x);
    return vec3<f32>(work[at], work[at + 1u], work[at + 2u]);
}

fn set_low(base: u32, x: u32, y: u32, v: vec3<f32>) {
    let at = base + 3u * (y * fin.low.x + x);
    work[at] = v.x;
    work[at + 1u] = v.y;
    work[at + 2u] = v.z;
}

fn weight(k: u32) -> f32 {
    return fin.weights[k / 4u][k % 4u];
}

var<workgroup> block: array<vec3<f32>, 64>;

@compute @workgroup_size(8, 8, 1)
fn downsample(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) local: vec3<u32>) {
    let inside = wg.x < fin.low.x && wg.y < fin.low.y;
    if inside {
        let v = frame_at(wg.x * 8u + local.x, wg.y * 8u + local.y);
        block[local.y * 8u + local.x] = v * sat((v.y - 98.0) / 162.0);
    }
    workgroupBarrier();
    if !inside || local.x != 0u || local.y != 0u {
        return;
    }
    var sum = vec3<f32>(0.0);
    for (var k = 0u; k < 64u; k++) {
        sum = sum + block[k];
    }
    set_low(low_a(), wg.x, wg.y, sum * (1.0 / 64.0));
}

@compute @workgroup_size(8, 8, 1)
fn blur_h(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= fin.low.x || id.y >= fin.low.y {
        return;
    }
    var sum = vec3<f32>(0.0);
    for (var k = 0; k <= 80; k++) {
        let x = clamp(i32(id.x) + k - 40, 0, i32(fin.low.x) - 1);
        sum = sum + low_at(low_a(), u32(x), id.y) * weight(u32(k));
    }
    set_low(low_b(), id.x, id.y, sum);
}

@compute @workgroup_size(8, 8, 1)
fn blur_v(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= fin.low.x || id.y >= fin.low.y {
        return;
    }
    var sum = vec3<f32>(0.0);
    for (var k = 0; k <= 80; k++) {
        let y = clamp(i32(id.y) + k - 40, 0, i32(fin.low.y) - 1);
        sum = sum + low_at(low_b(), id.x, u32(y)) * weight(u32(k));
    }
    set_low(low_a(), id.x, id.y, sum);
}

fn tone(v0: f32, grain: f32) -> f32 {
    var v = v0;
    if v > 225.0 {
        v = 255.0 - 900.0 / (v - 195.0);
    }
    return floor(clamp((v + grain) * fin.fade + 0.5, 0.0, 255.0));
}

const FINISH_RUN: u32 = 8u;

var<workgroup> runs: array<u32, 8>;

@compute @workgroup_size(8, 8, 1)
fn finish(
    @builtin(global_invocation_id) id: vec3<u32>,
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) local: vec3<u32>,
) {
    if local.x == 0u {
        let seed = 327721u * id.y + 88119u + fin.frame * 323729u;
        var start = 0u;
        let column = 32u * wg.x;
        for (var bit = 0u; bit < 32u; bit++) {
            if ((seed >> bit) & 1u) != 0u {
                start ^= xorshift[column + bit];
            }
        }
        runs[local.y] = start;
    }
    workgroupBarrier();
    if id.x >= fin.size.x || id.y >= fin.size.y {
        return;
    }
    var state = runs[local.y];
    for (var k = 0u; k < local.x; k++) {
        state ^= state << 13u;
        state ^= state >> 17u;
        state ^= state << 5u;
    }
    let M = i32(fin.low.x);
    let N = i32(fin.low.y);
    let X = (f32(id.x) + 0.5) / 8.0 - 0.5;
    let Y = (f32(id.y) + 0.5) / 8.0 - 0.5;
    let i = clamp(i32(X), 0, M - 2);
    let j = clamp(i32(Y), 0, N - 2);
    let a = sat(X - f32(i));
    let c = sat(Y - f32(j));
    let base = low_a();
    let g = (low_at(base, u32(i), u32(j)) * (1.0 - a) + low_at(base, u32(i + 1), u32(j)) * a) * (1.0 - c)
        + (low_at(base, u32(i), u32(j + 1)) * (1.0 - a) + low_at(base, u32(i + 1), u32(j + 1)) * a) * c;
    let q = frame_at(id.x, id.y) + g * fin.bloom;
    let grain = (f32(state) * (1.0 / 4294967296.0) - 0.5) * 3.0;
    let rgb = vec3<f32>(tone(q.x, grain), tone(q.y, grain), tone(q.z, grain));
    textureStore(output, vec2<u32>(id.x, id.y), vec4<f32>(rgb / 255.0, 1.0));
}
