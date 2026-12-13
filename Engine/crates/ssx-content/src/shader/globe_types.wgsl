struct SurfaceIn {
    uv: vec2<f32>,
    normal: vec3<f32>,
    to_eye: vec3<f32>,
    technique: u32,
    time: f32,
}

struct Surface {
    albedo: vec3<f32>,
    normal: vec3<f32>,
    sea: f32,
    emission: vec3<f32>,
}
