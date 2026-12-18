struct SurfaceIn {
    // the pixel (0, 0 the top left) and the UI target's size in pixels
    pixel: vec2<f32>,
    size: vec2<f32>,
    // where the paint is evaluated, in the paint's own space (a bitmap's texels, a gradient's units)
    paint_position: vec2<f32>,
    // the paint: 0 solid, 1 linear gradient, 2 radial, 3 focal, 4 bitmap clamped, 5 bitmap repeating, 6 a model
    // view, 7 a glyph
    paint: u32,
    // seconds of the shader clock
    time: f32,
}

struct Surface {
    color: vec4<f32>,
}
