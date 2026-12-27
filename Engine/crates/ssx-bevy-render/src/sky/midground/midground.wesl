import package::render::sky::midground::midground_common::{GameLight, Scattering, aerial_perspective};

@if(SSX_HOOK_SURFACE || SSX_HOOK_VERTEX)
import super::hook;
@if(SSX_HOOK_SURFACE || SSX_HOOK_VERTEX)
import package::render::sky::midground::hook_types;
@if(SSX_HOOK_SURFACE || SSX_HOOK_VERTEX)
import package::render::hooks::guard;

struct Part {
    world: mat4x4<f32>,
    light: GameLight,
    beta_r: vec4<f32>,
    beta_dash_r: vec4<f32>,
    beta_m: vec4<f32>,
    beta_dash_m: vec4<f32>,
    heights: vec4<f32>,
    multipliers: vec4<f32>,
    sun_dir: vec4<f32>,
    sun_colour: vec4<f32>,
    tiles: vec4<f32>,
    ao_tile: vec4<f32>,
}

struct ViewData {
    view_from_world: mat4x4<f32>,
    clip_from_view: mat4x4<f32>,
    camera: vec4<f32>,
    clock: vec4<f32>,
}

@group(0) @binding(0) var<uniform> view_data: ViewData;
@group(0) @binding(1) var<uniform> part: Part;
@group(0) @binding(2) var normal_texture: texture_2d<f32>;
@group(0) @binding(3) var occlusion_texture: texture_2d<f32>;
@group(0) @binding(4) var mask_texture: texture_2d<f32>;
@group(0) @binding(5) var red_texture: texture_2d<f32>;
@group(0) @binding(6) var green_texture: texture_2d<f32>;
@group(0) @binding(7) var base_texture: texture_2d<f32>;
@group(0) @binding(8) var mg_sampler: sampler;
@group(0) @binding(9) var scene_depth: texture_depth_2d;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec3<f32>,
    @location(3) uv: vec2<f32>,
}

struct VertexOutput {
    @builtin(position) @invariant clip: vec4<f32>,
    @location(0) world_normal: vec3<f32>,
    @location(1) world_tangent: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) world_position: vec3<f32>,
    @location(4) extinction: vec3<f32>,
    @location(5) inscatter: vec3<f32>,
}

@vertex
fn vertex(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    var position = in.position;
@if(SSX_HOOK_VERTEX)
    let pw = (part.world * vec4(position, 1.0)).xyz + guard::offset_in(
        hook::vertex_offset(hook_types::VertexIn(in.position, in.normal, in.uv, view_data.clock.x)),
        mat3x3(part.world[0].xyz, part.world[1].xyz, part.world[2].xyz),
        guard::OFFSET_REACH * part.beta_dash_m.w,
    );
@else
    let pw = (part.world * vec4(position, 1.0)).xyz;
    let pv = (view_data.view_from_world * vec4(pw, 1.0)).xyz;
    out.clip = view_data.clip_from_view * vec4(pv / part.beta_dash_m.w, 1.0);
    out.world_normal = (part.world * vec4(in.normal, 0.0)).xyz;
    out.world_tangent = (part.world * vec4(in.tangent, 0.0)).xyz;
    out.uv = in.uv;
    out.world_position = pw;

    let scattering = Scattering(
        part.beta_r,
        part.beta_dash_r,
        part.beta_m,
        part.beta_dash_m,
        part.heights,
        part.multipliers,
        part.sun_dir,
        part.sun_colour,
    );
    let aerial = aerial_perspective(pw, view_data.camera.xyz, scattering);
    out.extinction = aerial.extinction;
    out.inscatter = aerial.inscatter;
    return out;
}

fn safe_normalize(v: vec3<f32>) -> vec3<f32> {
    let l = dot(v, v);
    return select(v * inverseSqrt(l), vec3(0.0), l == 0.0);
}

fn game_tbn(world_normal: vec3<f32>, world_tangent: vec3<f32>, nt: vec3<f32>) -> vec3<f32> {
    let n = safe_normalize(world_normal);
    let t = safe_normalize(world_tangent);
    let b = cross(n, t);
    return safe_normalize(nt.x * t + nt.y * b + nt.z * n);
}

fn ramp_diffuse(l: GameLight, n: vec3<f32>, v: vec3<f32>) -> vec3<f32> {
    var k = saturate(dot(n, l.light_dir.xyz));
    let rim = saturate(pow(max(1.0 - abs(dot(n, v)), 1e-7), l.ramp_shade.w));
    k = mix(k, rim, mix(l.rim_shadow.y, l.rim_shadow.x, k));
    let spread = l.bounce_dir.w;
    let t = saturate((dot(n, l.bounce_dir.xyz) - spread) / max(1.0 - spread, 1e-4));
    let bounce = l.ramp_bounce.w * t * t * (3.0 - 2.0 * t);
    return l.ramp_lit.w * mix(l.ramp_shade.rgb, l.ramp_lit.rgb, k) + bounce * l.ramp_bounce.rgb;
}

fn on_geometry(clip: vec4<f32>) -> bool {
    return textureLoad(scene_depth, vec2<i32>(clip.xy), 0) > 0.0;
}

@fragment
fn depth_fragment(in: VertexOutput) {
    if on_geometry(in.clip) {
        discard;
    }
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    if on_geometry(in.clip) {
        discard;
    }
    let uv = in.uv;
    let base = textureSample(base_texture, mg_sampler, uv * part.tiles.x).rgb;
    let red = textureSample(red_texture, mg_sampler, uv * part.tiles.y).rgb;
    let green = textureSample(green_texture, mg_sampler, uv * part.tiles.z).rgb;
    let occ = textureSample(occlusion_texture, mg_sampler, uv * part.ao_tile.xy).y;
    let m = textureSample(mask_texture, mg_sampler, uv).rgb;
    let tn = textureSample(normal_texture, mg_sampler, uv).xy;
    var ao = occ * occ;
    var alb = mix(base * base, green * green, m.g);
    alb = mix(alb, vec3(0.5), saturate(m.b + part.tiles.w));
    alb = mix(alb, red * red, m.r);
    var n = game_tbn(in.world_normal, in.world_tangent, normalize(vec3(tn * 2.0 - 1.0, 1.0)));
    let v = normalize(view_data.camera.xyz - in.world_position);
@if(SSX_HOOK_SURFACE)
    var emission = vec3(0.0);
@if(SSX_HOOK_SURFACE) {
    let hooked = hook::surface(
        hook_types::SurfaceIn(uv, in.world_position, safe_normalize(in.world_normal), v, view_data.clock.x),
        hook_types::Surface(alb, n, ao, vec3(0.0)),
        mask_texture,
        base_texture,
        red_texture,
        green_texture,
        occlusion_texture,
        normal_texture,
        mg_sampler,
    );
    alb = guard::texel3(alb, hooked.albedo);
    n = guard::normal(n, hooked.normal);
    ao = guard::texel(ao, hooked.ao);
    emission = guard::emission(emission, hooked.emission, part.beta_m.w);
}
    var c = ramp_diffuse(part.light, n, v) * mix(part.light.ramp_shade.rgb, vec3(1.0), ao) * alb;
@if(SSX_HOOK_SURFACE)
    c += emission;
    let col = c * in.extinction + in.inscatter * part.multipliers.z;
    return vec4(col, 1.0);
}
