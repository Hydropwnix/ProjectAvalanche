const ICE: vec3<f32> = vec3<f32>(0.80, 0.92, 1.0);

fn surface(
    input: SurfaceIn,
    base: Surface,
    base_diffuse_1: texture_2d<f32>,
    base_normal_1: texture_2d<f32>,
    base_diffuse_2: texture_2d<f32>,
    base_normal_2: texture_2d<f32>,
    snow_normal: texture_2d_array<f32>,
    scatter_normal: texture_2d<f32>,
    terrain_sampler: sampler,
) -> Surface {
    var out = base;
    let steep = 1.0 - smoothstep(0.55, 0.85, input.world_normal.y);
    let ice = steep * input.coverage;
    out.albedo = base.albedo * mix(vec3<f32>(1.0), ICE, ice);
    out.specular = base.specular + 0.5 * ice;
    return out;
}
