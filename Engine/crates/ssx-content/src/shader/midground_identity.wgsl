fn surface(
    input: SurfaceIn,
    base: Surface,
    mask_texture: texture_2d<f32>,
    base_channel: texture_2d<f32>,
    red_channel: texture_2d<f32>,
    green_channel: texture_2d<f32>,
    ao_texture: texture_2d<f32>,
    normal_texture: texture_2d<f32>,
    mg_sampler: sampler,
) -> Surface {
    return base;
}

fn vertex_offset(input: VertexIn) -> vec3<f32> {
    return vec3<f32>(0.0);
}
