import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::main_pass_post_lighting_processing,
};
import package::render::lighting::game_lighting as gl;

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<storage, read> light: gl::GameLight;
// x: a puff (1: powder in the air, lit right through, not by the side the flat sheet shows)
// y: a trail (1: light blue, a little bright by itself in the shade)
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> kind: vec4<f32>;

// The terrain's snow (terrain.wesl).
const SNOW_ALBEDO: f32 = 0.5;

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let pbr_input = pbr_input_from_standard_material(in, is_front);
    let p = in.world_position.xyz;
    let v = gl::to_eye(p);
    let n = normalize(mix(in.world_normal, light.light_dir.xyz + vec3(0.0, 0.3, 0.0) + 0.2 * v, kind.x));
    let shadow = mix(1.0, gl::shadow_query(p), light.rim_shadow.z);
    let lit = gl::lbuffer_roundtrip(vec4(gl::ramp_diffuse(light, n, v, shadow), 0.0)).rgb;
    // (loose powder catches more of the light than the packed snow behind it, or it wouldn't show)
    let white = vec3(SNOW_ALBEDO * (1.0 + 0.45 * kind.x));
    let glow = max(dot(lit, vec3(0.333)), 0.25);
    let shown = mix(white * lit, vec3(0.20, 0.52, 0.95) * glow, kind.y);
    let fogged = gl::apply_fog(light, shown, gl::fog_amount(light, p));
    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr_input, vec4(fogged, pbr_input.material.base_color.a));
    return out;
}
