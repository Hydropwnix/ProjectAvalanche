import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::main_pass_post_lighting_processing,
    mesh_view_bindings as view_bindings,
    mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT,
};
import package::render::lighting::game_lighting as gl;
import package::render::terrain::terrain_gbuffer::{Surface, inputs, gbuffer, material_pass};
@if(SSX_HOOK_SURFACE)
import super::hook;
@if(SSX_HOOK_SURFACE)
import package::render::terrain::terrain_gbuffer::{
    terrain_hook_input, rock_diffuse_1, rock_normal_1, rock_diffuse_2, rock_normal_2, snow_normal, scatter_normal,
    terrain_sampler,
};
@if(SSX_HOOK_SURFACE)
import package::render::terrain::hook_types;
@if(SSX_HOOK_SURFACE)
import bevy_pbr::render::mesh_view_bindings::globals;
@if(SSX_HOOK_SURFACE)
import package::render::hooks::guard;
import package::render::terrain::terrain_gbuffer::terrain;

@if(SSX_LOCAL_LIGHTS)
var<private> light: gl::GameLight;
@else
@group(constants::MATERIAL_BIND_GROUP) @binding(106) var<uniform> light: gl::GameLight;
@group(constants::MATERIAL_BIND_GROUP) @binding(107) var reflect_cube: texture_cube<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(108) var cube_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(109) var sparkle_normal: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(110) var sparkle_sampler: sampler;

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
@if(SSX_LOCAL_LIGHTS)
    light = gl::frame_light();
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    let ti = inputs(in.world_position.xyz, in.color, in.uv, in.uv_b);
    let s: Surface = ti.s;
    let group = ti.group;
    let view_z = ti.view_z;
    let fade_snow = ti.fade_snow;
    let wp = vec4(in.world_position.xyz, 1.0);
    let n = normalize(in.world_normal);
    let g = gbuffer(ti, in.world_normal);
    var normal = g.normal;
    var ecc = g.ecc;

    let mp = material_pass(ti, g, in.world_normal);
    let cvg = mp.cvg;
    var albedo = mp.albedo;
    var specular = mp.specular;

@if(SSX_HOOK_SURFACE)
    var emission = vec3(0.0);
@if(SSX_HOOK_SURFACE) {
    let hooked = hook::surface(
        terrain_hook_input(ti, in.world_normal, cvg, globals.time),
        hook_types::Surface(albedo, specular, normal, ecc, vec3(0.0)),
        rock_diffuse_1,
        rock_normal_1,
        rock_diffuse_2,
        rock_normal_2,
        snow_normal,
        scatter_normal,
        terrain_sampler,
    );
    albedo = guard::texel3(albedo, hooked.albedo);
    specular = guard::texel(specular, hooked.specular);
    normal = guard::normal(normal, hooked.normal);
    ecc = guard::eccentricity(ecc, hooked.eccentricity);
    emission = guard::emission(emission, hooked.emission, light.misc.y);
}

    let v = gl::to_eye(in.world_position.xyz);
    let receiver = (pbr_input.flags & MESH_FLAGS_SHADOW_RECEIVER_BIT) != 0u;
    let shadow = gl::sun_shadow(wp, n, view_z, in.position.xy, receiver);
    let lit = gl::key_light(light, normal, v, ecc, shadow, gl::contact_shadow(in.world_position.xyz), 1.0);
    let diffuse_light = lit.rgb;
    let specular_light = lit.a;

    let ao = 1.0 + light.specular.w * (in.uv_b.x - 1.0);
    let ao_tint = mix(light.ramp_shade.rgb, vec3(1.0), ao);
    let r_view = (view_bindings::view.view_from_world * vec4(reflect(-v, normal), 0.0)).xyz;
    let cube = textureSampleGrad(reflect_cube, cube_sampler, r_view, dpdx(r_view), dpdy(r_view)).rgb;
    let f0 = terrain.reflect.y;
    let fresnel = f0 + (1.0 - f0) * (1.0 - abs(dot(normal, v)));
@if(SSX_TERRAIN_SIMPLE)
    let env = vec3(0.0);
@else
    let env = pow(max(fresnel * cube, vec3(1e-6)), vec3(terrain.reflect.x)) * (1.0 - cvg) * fade_snow;
    var glint = 0.0;
    if group != 2u && group != 3u {
        let tile = light.sparkle.x;
        let sp = textureSampleGrad(sparkle_normal, sparkle_sampler, s.p.xz * tile, s.dx.xz * tile, s.dy.xz * tile);
        glint = cvg * gl::snow_glint(light, sp.xyz * 2.0 - 1.0, normal, v, diffuse_light);
    }
    var col = diffuse_light * ao_tint * albedo
        + specular * (light.specular.rgb * specular_light * ao + env)
        + glint;
@if(SSX_HOOK_SURFACE)
    col += emission;

    let fogged = gl::apply_fog(light, col, in.world_position.w);
    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr_input, vec4(fogged, 1.0));
    return out;
}
