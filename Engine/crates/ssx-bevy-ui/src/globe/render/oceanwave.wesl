import package::render::sky::midground::oceanwave_light::{WaveInterpolants, WaveSurface, wave_pixel, xnormalize};

struct Wave {
    world: array<vec4<f32>, 4>,
    view_proj: array<vec4<f32>, 4>,
    view: array<vec4<f32>, 4>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    light_colour: vec4<f32>,
    light_view_offset: vec4<f32>,
    bounce_view: vec4<f32>,
    ramp0: vec4<f32>,
    ramp1: vec4<f32>,
    ramp2: vec4<f32>,
    ramp: vec4<f32>,
    misc: vec4<f32>,
    spec_colour: vec4<f32>,
    beta_r: vec4<f32>,
    beta_dash_r: vec4<f32>,
    beta_m: vec4<f32>,
    beta_dash_m: vec4<f32>,
    heights: vec4<f32>,
    multipliers: vec4<f32>,
    uv: vec4<f32>,
    tiles: vec4<f32>,
    hable_a: vec4<f32>,
    hable_b: vec4<f32>,
}

struct Exposure {
    log2_mean: f32,
    lavg: f32,
    exposure: f32,
    bloom_exposure: f32,
}

@group(0) @binding(0) var<uniform> g: Wave;
@group(0) @binding(1) var normal_tex: texture_2d<f32>;
@group(0) @binding(2) var diffuse_tex: texture_2d<f32>;
@group(0) @binding(3) var spec_tex: texture_2d<f32>;
@group(0) @binding(4) var wrap_trilinear: sampler;
@group(0) @binding(5) var<storage, read> exposure: Exposure;

fn row_mul(p: vec3<f32>, m: array<vec4<f32>, 4>) -> vec4<f32> {
    return p.x * m[0] + p.y * m[1] + p.z * m[2] + m[3];
}

fn rot_mul(p: vec3<f32>, m: array<vec4<f32>, 4>) -> vec3<f32> {
    return p.x * m[0].xyz + p.y * m[1].xyz + p.z * m[2].xyz;
}

struct WaveOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) o1: vec4<f32>,
    @location(1) o2: vec4<f32>,
    @location(2) o3: vec3<f32>,
    @location(3) o4: vec3<f32>,
    @location(4) o5: vec3<f32>,
    @location(5) o6: vec4<f32>,
}

@vertex
fn wave_vs(
    @location(0) p: vec3<f32>,
    @location(1) n: vec3<f32>,
    @location(2) t: vec3<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) colour: vec4<f32>,
) -> WaveOut {
    var o: WaveOut;
    let w = row_mul(p, g.world).xyz;
    o.pos = row_mul(w, g.view_proj);
    let scroll = fract(g.camera_pos.w * g.uv.xy);
    let suv = uv + scroll;
    o.o1 = vec4<f32>(rot_mul(n, g.world), suv.x);
    o.o2 = vec4<f32>(rot_mul(t, g.world), suv.y);
    o.o3 = w;
    o.o6 = colour;
    let d = w - g.camera_pos.xyz;
    let s = sqrt(abs(dot(d, d)));
    let vw = xnormalize(d);
    let cw = saturate(dot(vw, g.light_dir.xyz));
    let rp = g.beta_dash_r.w;
    let hy = w.y - 1200.0 + rp;
    let h = sqrt(abs(w.x * w.x + w.z * w.z + hy * hy)) - rp;
    let rho_r = exp2((g.heights.y - h) * (g.heights.x * 1.442695));
    let rho_m = exp2((g.heights.w - h) * (g.heights.z * 1.442695));
    let sigma = rho_r * g.beta_r.xyz + rho_m * g.beta_m.xyz;
    let tr = exp2(-(s * 1.442695) * sigma);
    o.o4 = tr * g.multipliers.x;
    let gg = g.beta_r.w;
    let mie = exp2(log2(abs(1.0 + gg * gg - 2.0 * gg * cw)) * 1.5);
    let bd = (1.0 + cw * cw) * g.beta_dash_r.xyz + g.beta_dash_m.xyz * (1.0 - gg * gg) / mie;
    let fr = bd / (g.beta_r.xyz + g.beta_m.xyz);
    o.o5 = fr * (1.0 - tr) * g.multipliers.y * g.light_colour.xyz;
    return o;
}

@fragment
fn wave_fs(in: WaveOut) -> @location(0) vec4<f32> {
    let s = WaveSurface(
        g.light_view_offset.xyz,
        g.bounce_view.xyz,
        g.ramp0.xyz,
        g.ramp1.xyz,
        g.ramp2.xyz,
        g.ramp,
        g.misc.xyz,
        g.spec_colour.xyz,
        g.multipliers.zw,
        g.uv.zw,
        g.tiles.xy,
        g.tiles.zw,
        g.hable_a,
        g.hable_b.xyz,
        g.hable_b.w / exposure.lavg,
    );
    let view = mat4x4<f32>(g.view[0], g.view[1], g.view[2], g.view[3]);
    let v = WaveInterpolants(in.o1, in.o2, in.o3, in.o4, in.o5, in.o6);
    return wave_pixel(s, view, v, normal_tex, diffuse_tex, spec_tex, wrap_trilinear);
}
