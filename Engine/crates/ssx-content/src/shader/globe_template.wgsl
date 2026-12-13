const CITY: vec3<f32> = vec3<f32>(1.0, 0.75, 0.35);

fn surface(
    input: SurfaceIn,
    base: Surface,
    diffuse: texture_2d<f32>,
    relief: texture_2d<f32>,
    globe_sampler: sampler,
) -> Surface {
    var out = base;
    if input.technique == 0u {
        let land = smoothstep(0.0, 0.05, textureSampleLevel(relief, globe_sampler, input.uv, 0.0).g);
        let grid = step(0.92, fract(input.uv.x * 180.0)) + step(0.92, fract(input.uv.y * 90.0));
        out.emission = CITY * land * min(grid, 1.0) * 0.08;
        out.albedo = base.albedo * mix(vec3<f32>(0.8, 0.9, 1.1), vec3<f32>(1.0), base.sea);
    }
    return out;
}
