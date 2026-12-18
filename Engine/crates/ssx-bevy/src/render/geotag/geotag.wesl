import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::view;
@if(SSX_HOOK_SURFACE)
import super::hook;
@if(SSX_HOOK_SURFACE)
import package::render::geotag::hook_types;
@if(SSX_HOOK_SURFACE)
import package::render::hooks::guard;

struct GeotagParams {
    base_colour: vec4<f32>,
    exterior: vec4<f32>,
    core: vec4<f32>,
    specular: vec4<f32>,
    pulse: vec4<f32>,
    tile: vec4<f32>,
    light: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: GeotagParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var diffuse: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var diffuse_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var<storage, read> effect_time: f32;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let time = effect_time;
    let n = normalize(in.world_normal);
    let v = normalize(view.world_position.xyz - in.world_position.xyz);
    let l = normalize(params.light.xyz);
    let ndv = dot(n, v);
    let ext = pow(saturate((1.0 - abs(ndv)) * (params.exterior.z + 1.0)), params.exterior.y) * params.exterior.x;
    let core = pow(saturate(abs(ndv) * (params.core.z + 1.0)), params.core.y) * params.core.x;
    let r = l - 2.0 * dot(l, n) * n;
    let spec = params.specular.x * pow(saturate(dot(r, -v)), params.specular.y) * saturate(dot(l, n));
    let phase = fract(time * 0.15915494 * params.pulse.x + 0.5) * 6.2831855 - 3.1415927;
    let pulse = 1.0 - 0.5 * params.pulse.y + 0.5 * params.pulse.y * sin(phase);
    var uv = vec2(0.0);
@if(VERTEX_UVS_A)
    uv = in.uv;
    let st = vec2((uv.x + fract(time * params.pulse.z)) * params.tile.x, uv.y * params.tile.y);
    let t = textureSample(diffuse, diffuse_sampler, st);
    var c0 = vec4(0.0);
@if(VERTEX_COLORS)
    c0 = in.color;
    let front = select(0.0, 1.0, ndv >= 0.0);
    let core_term = core * pulse * c0.x;
    var a = saturate(t.g * t.g * c0.y * front + core_term + (ext * pulse + saturate(spec + t.a)) * c0.z);
    var colour = saturate(core_term + params.base_colour.rgb);
@if(SSX_HOOK_SURFACE) {
    let hooked = hook::surface(
        hook_types::SurfaceIn(uv, in.world_position.xyz, n, v, t, c0, pulse, time),
        hook_types::Surface(colour, a),
        diffuse,
        diffuse_sampler,
    );
    colour = guard::texel3(colour, hooked.color);
    a = guard::texel(a, hooked.alpha);
}
    return vec4(colour * a, a);
}
