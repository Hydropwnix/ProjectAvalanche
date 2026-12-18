struct SurfaceIn {
    // the pixel's centre over the picture, 0 to 1 (0, 0 the top left)
    uv: vec2<f32>,
    // the pixel (0, 0 the top left) and the picture's size in pixels
    pixel: vec2<f32>,
    size: vec2<f32>,
    // seconds of the shader clock
    time: f32,
}

struct Surface {
    color: vec3<f32>,
}
