struct SurfaceIn {
    uv: vec2<f32>,
    world_position: vec3<f32>,
    world_normal: vec3<f32>,
    to_eye: vec3<f32>,
    fresnel: f32,
    stripe: f32,
    tint: vec4<f32>,
    time: f32,
}

struct Surface {
    color: vec3<f32>,
    alpha: f32,
}
