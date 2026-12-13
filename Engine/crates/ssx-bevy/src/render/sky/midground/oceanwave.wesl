import package::render::sky::midground::midground_common::{GameLight, Scattering, aerial_perspective};
import package::render::sky::midground::oceanwave_light::{WaveInterpolants, WaveSurface, wave_pixel, xnormalize};

struct WavePart {
    world: mat4x4<f32>,
    light: GameLight,
    scattering: Scattering,
    uv: vec4<f32>,
    tiles: vec4<f32>,
    specular: vec4<f32>,
}

struct ViewData {
    view_from_world: mat4x4<f32>,
    clip_from_view: mat4x4<f32>,
    camera: vec4<f32>,
    clock: vec4<f32>,
}

struct LdrTonemap {
    hable_a: vec4<f32>,
    hable_b: vec4<f32>,
    exposure: vec4<f32>,
}

@group(0) @binding(0) var<uniform> view_data: ViewData;
@group(0) @binding(1) var<uniform> part: WavePart;
@group(0) @binding(2) var normal_tex: texture_2d<f32>;
@group(0) @binding(3) var diffuse_tex: texture_2d<f32>;
@group(0) @binding(4) var spec_tex: texture_2d<f32>;
@group(0) @binding(5) var wave_sampler: sampler;
@group(0) @binding(6) var<storage, read> tonemap: LdrTonemap;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec3<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) colour: vec4<f32>,
}

struct VertexOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) o1: vec4<f32>,
    @location(1) o2: vec4<f32>,
    @location(2) o3: vec3<f32>,
    @location(3) o4: vec3<f32>,
    @location(4) o5: vec3<f32>,
    @location(5) o6: vec4<f32>,
}

@vertex
fn vertex(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let pw = (part.world * vec4(in.position, 1.0)).xyz;
    let pv = (view_data.view_from_world * vec4(pw, 1.0)).xyz;
    out.clip = view_data.clip_from_view * vec4(pv / part.scattering.beta_dash_m.w, 1.0);
    let scroll = fract(view_data.clock.y * part.uv.xy);
    let suv = in.uv + scroll;
    out.o1 = vec4((part.world * vec4(in.normal, 0.0)).xyz, suv.x);
    out.o2 = vec4((part.world * vec4(in.tangent, 0.0)).xyz, suv.y);
    out.o3 = pw;
    out.o6 = in.colour;
    let aerial = aerial_perspective(pw, view_data.camera.xyz, part.scattering);
    out.o4 = aerial.extinction;
    out.o5 = aerial.inscatter;
    return out;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let l = part.light;
    let view = view_data.view_from_world;
    let s = WaveSurface(
        xnormalize((view * vec4(l.light_dir.xyz, 0.0)).xyz),
        xnormalize((view * vec4(l.bounce_dir.xyz, 0.0)).xyz),
        l.ramp_lit.rgb,
        l.ramp_shade.rgb,
        l.ramp_bounce.rgb,
        vec4(l.ramp_lit.w, l.ramp_shade.w, l.rim_shadow.x, l.rim_shadow.y),
        vec3(l.ramp_bounce.w, l.bounce_dir.w, part.scattering.beta_m.w),
        l.specular.rgb,
        part.specular.xy,
        part.uv.zw,
        part.tiles.xy,
        part.tiles.zw,
        tonemap.hable_a,
        tonemap.hable_b.xyz,
        tonemap.exposure.y,
    );
    let v = WaveInterpolants(in.o1, in.o2, in.o3, in.o4, in.o5, in.o6);
    return wave_pixel(s, view, v, normal_tex, diffuse_tex, spec_tex, wave_sampler);
}
