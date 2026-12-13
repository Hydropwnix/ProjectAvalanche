fn surface(input: SurfaceIn, base: Surface) -> Surface {
    var out = base;
    let d = input.uv - vec2<f32>(0.5);
    let vignette = 1.0 - 0.6 * dot(d, d);
    let c = base.color;
    out.color = (c + 0.15 * (c - vec3<f32>(0.5))) * vignette;
    return out;
}
