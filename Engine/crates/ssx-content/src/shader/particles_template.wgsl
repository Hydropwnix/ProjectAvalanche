const WARM: vec3<f32> = vec3<f32>(1.25, 0.95, 0.7);

fn surface(input: SurfaceIn, base: Surface, particle_texture: texture_2d<f32>, particle_sampler: sampler) -> Surface {
    var out = base;
    let pulse = 0.75 + 0.25 * sin(input.age * 12.0 + input.time * 3.0);
    out.color = vec4<f32>(base.color.rgb * WARM * pulse, base.color.a);
    return out;
}
