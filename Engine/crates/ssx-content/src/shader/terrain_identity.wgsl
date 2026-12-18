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
    return base;
}
