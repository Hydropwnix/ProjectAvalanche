import bevy_pbr::prepass::io as prepass_io;
import package::render::terrain::terrain_gbuffer::{inputs, gbuffer};
@if(SSX_HOOK_SURFACE)
import super::hook;
@if(SSX_HOOK_SURFACE)
import package::render::terrain::hook_types;
@if(SSX_HOOK_SURFACE)
import package::render::terrain::terrain_gbuffer::{
    material_pass, terrain_hook_input, rock_diffuse_1, rock_normal_1, rock_diffuse_2, rock_normal_2, snow_normal,
    scatter_normal, terrain_sampler,
};
@if(SSX_HOOK_SURFACE)
import bevy_render::globals::Globals;
@if(SSX_HOOK_SURFACE)
import package::render::hooks::guard;

@if(SSX_HOOK_SURFACE)
@group(0) @binding(1) var<uniform> prepass_globals: Globals;

@if(PREPASS_FRAGMENT)
@fragment
fn fragment(in: prepass_io::VertexOutput) -> prepass_io::FragmentOutput {
    var out: prepass_io::FragmentOutput;
@if(NORMAL_PREPASS) {
    let ti = inputs(in.world_position.xyz, in.color, in.uv, in.uv_b);
    let g = gbuffer(ti, in.world_normal);
    var n = g.normal;
@if(SSX_HOOK_SURFACE) {
    let mp = material_pass(ti, g, in.world_normal);
    let hooked = hook::surface(
        terrain_hook_input(ti, in.world_normal, mp.cvg, prepass_globals.time),
        hook_types::Surface(mp.albedo, mp.specular, g.normal, g.ecc, vec3(0.0)),
        rock_diffuse_1,
        rock_normal_1,
        rock_diffuse_2,
        rock_normal_2,
        snow_normal,
        scatter_normal,
        terrain_sampler,
    );
    n = guard::normal(n, hooked.normal);
}
    out.normal = vec4(n * 0.5 + vec3(0.5), 1.0);
}
    return out;
}
@else
@fragment
fn fragment(in: prepass_io::VertexOutput) {}
