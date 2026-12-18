const GOLD: vec3<f32> = vec3<f32>(1.0, 0.78, 0.25);

fn surface(input: SurfaceIn, base: Surface, diffuse: texture_2d<f32>, diffuse_sampler: sampler) -> Surface {
    var out = base;
    let rings = 0.5 + 0.5 * sin(input.world_position.y * 8.0 - input.time * 3.0);
    out.color = mix(base.color, GOLD, 0.7);
    out.alpha = base.alpha * (0.6 + 0.4 * rings);
    return out;
}
