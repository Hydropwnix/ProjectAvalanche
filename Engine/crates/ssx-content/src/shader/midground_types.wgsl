struct SurfaceIn {
    uv: vec2<f32>,
    world_position: vec3<f32>,
    world_normal: vec3<f32>,
    to_eye: vec3<f32>,
    time: f32,
}

struct Surface {
    albedo: vec3<f32>,
    normal: vec3<f32>,
    ao: f32,
    emission: vec3<f32>,
}

struct VertexIn {
    position: vec3<f32>,
    normal: vec3<f32>,
    uv: vec2<f32>,
    time: f32,
}
