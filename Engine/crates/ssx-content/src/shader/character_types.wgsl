struct SurfaceIn {
    uv: vec2<f32>,
    uv_b: vec2<f32>,
    world_position: vec3<f32>,
    world_normal: vec3<f32>,
    to_eye: vec3<f32>,
    time: f32,
    slot: u32,
    effect: u32,
}

struct Surface {
    base_color: vec4<f32>,
    normal_xy: vec2<f32>,
    specular: vec3<f32>,
    specular_intensity: f32,
    eccentricity: f32,
    rim: f32,
    glow: vec4<f32>,
    glow_mult: f32,
    emission: vec3<f32>,
}

struct Look {
    info: vec4<f32>,
    colour: array<vec4<f32>, 9>,
    finish: array<vec4<f32>, 9>,
    glow: array<vec4<f32>, 9>,
}

struct VertexIn {
    position: vec3<f32>,
    normal: vec3<f32>,
    uv: vec2<f32>,
    time: f32,
}
