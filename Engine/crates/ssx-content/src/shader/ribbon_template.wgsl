fn surface(input: SurfaceIn, base: Surface) -> Surface {
    var out = base;
    let edge = abs(dot(input.radial, input.to_eye));
    let pulse = 0.6 + 0.4 * sin(input.along * 40.0 - input.time * 8.0);
    out.color = mix(base.color, vec3<f32>(1.0), edge * 0.5);
    out.alpha = input.along * pulse;
    return out;
}
