import bevy_pbr::prepass::io as prepass_io;
import bevy_pbr::render::pbr_bindings;
import package::render::lighting::game_lighting as gl;
import package::render::objects::shadow_alpha::shadow_alpha_test;
import package::rider::character_normal::{
    params, normal_map, character_sampler, ps5_alpha, ps5_normal, holo_on, holo_nz, holo_kill,
};
@if(SSX_HOOK_SURFACE)
import super::hook;
@if(SSX_HOOK_SURFACE)
import package::rider::hook_types::SurfaceIn;
@if(SSX_HOOK_SURFACE)
import bevy_render::globals::Globals;
@if(SSX_HOOK_SURFACE)
import package::rider::character_normal::{look, part_mask, base_surface, look_slot};
@if(SSX_HOOK_SURFACE)
import package::render::hooks::guard;

@if(SSX_HOOK_SURFACE)
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var specular_map: texture_2d<f32>;
@if(SSX_HOOK_SURFACE)
@group(0) @binding(1) var<uniform> prepass_globals: Globals;

@if(NORMAL_PREPASS)
fn gbuffer(in: prepass_io::VertexOutput) -> vec3<f32> {
    let effect = u32(round(params.shading.x));
    let m = pbr_bindings::material;
    var base = m.base_color;
@if(VERTEX_COLORS)
    base = in.color * base;
    var tex_n = vec2(0.5);
@if(VERTEX_UVS_A) {
    tex_n = textureSampleBias(normal_map, character_sampler, in.uv, params.lod_bias.y).xy;
    base = gl::diffuse_texel(in.uv, params.lod_bias.x);
}
@if(SSX_HOOK_SURFACE) {
    var s = vec3(1.0);
    var hook_uv = vec2(0.0);
    var hook_uv_b = vec2(0.0);
@if(VERTEX_UVS_A) {
    s = textureSampleBias(specular_map, character_sampler, in.uv, params.lod_bias.z).rgb;
    hook_uv = in.uv;
}
@if(VERTEX_UVS_B)
    hook_uv_b = in.uv_b;
    let p = in.world_position.xyz;
    let hooked = hook::surface(
        SurfaceIn(
            hook_uv, hook_uv_b, p, normalize(in.world_normal), gl::to_eye(p), prepass_globals.time, look_slot(), effect,
        ),
        base_surface(effect, base, tex_n, s),
        look,
        pbr_bindings::base_color_texture,
        pbr_bindings::base_color_sampler,
        normal_map,
        specular_map,
        part_mask,
        character_sampler,
    );
    base = guard::texel4(base, hooked.base_color);
    tex_n = guard::texel2(tex_n, hooked.normal_xy);
}
    _ = ps5_alpha(effect, base, m.flags, m.alpha_cutoff);
    var tangent = vec4(0.0);
    var mapped = false;
@if(VERTEX_TANGENTS && VERTEX_UVS_A) {
    tangent = in.world_tangent;
    mapped = params.shading.w > 0.0;
}
    let n = ps5_normal(in.world_normal, tangent, mapped, tex_n);
    if holo_on(effect) {
        holo_kill(holo_nz(n));
    }
    return n;
}

@if(PREPASS_FRAGMENT)
@fragment
fn fragment(in: prepass_io::VertexOutput) -> prepass_io::FragmentOutput {
    var out: prepass_io::FragmentOutput;
@if(NORMAL_PREPASS)
    out.normal = vec4(gbuffer(in) * 0.5 + vec3(0.5), 1.0);
@else
    shadow_alpha_test(in);
    return out;
}
@else
@fragment
fn fragment(in: prepass_io::VertexOutput) {
    shadow_alpha_test(in);
}
