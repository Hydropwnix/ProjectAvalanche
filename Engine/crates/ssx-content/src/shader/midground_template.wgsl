const DUSK: vec3<f32> = vec3<f32>(1.0, 0.55, 0.35);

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
    var out = base;
    let west = saturate(-base.normal.x);
    let high = smoothstep(500.0, 3000.0, input.world_position.y);
    out.albedo = mix(base.albedo, base.albedo * DUSK * 1.6, west * (0.4 + 0.6 * high));
    return out;
}
