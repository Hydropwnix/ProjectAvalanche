const EMBER: vec3<f32> = vec3<f32>(1.0, 0.45, 0.12);

fn surface(input: SurfaceIn, base: Surface, normal_map: texture_2d<f32>, map_sampler: sampler) -> Surface {
    var out = base;
    let scan = 0.5 + 0.5 * sin(input.world_position.y * 6.0 - input.time * 4.0);
    out.color = mix(base.color, EMBER, input.fresnel) * (0.75 + 0.25 * scan);
    out.alpha = base.alpha * (0.85 + 0.15 * scan);
    return out;
}
