struct SurfaceIn {
    // unit world-space direction from the eye through the pixel
    direction: vec3<f32>,
    // the dome mesh's UV 0
    uv: vec2<f32>,
    // unit world-space direction towards the lighting preset's sun (dirLight_Direction)
    sun_direction: vec3<f32>,
    // seconds of the shader clock
    time: f32,
}

struct Surface {
    color: vec3<f32>,
}

struct VertexIn {
    position: vec3<f32>,
    normal: vec3<f32>,
    uv: vec2<f32>,
    time: f32,
}
