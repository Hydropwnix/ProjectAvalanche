const ICE: vec3<f32> = vec3<f32>(0.75, 0.9, 1.0);

fn surface(input: SurfaceIn, base: Surface, paint_texture: texture_2d<f32>, paint_sampler: sampler) -> Surface {
    var out = base;
    let shimmer = 0.9 + 0.1 * sin(input.pixel.x * 0.02 - input.time * 2.0);
    out.color = vec4<f32>(base.color.rgb * ICE * shimmer, base.color.a);
    return out;
}
