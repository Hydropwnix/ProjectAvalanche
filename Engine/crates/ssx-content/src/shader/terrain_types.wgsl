struct SurfaceIn {
    world_position: vec3<f32>,
    world_normal: vec3<f32>,
    to_eye: vec3<f32>,
    snow_weights: vec4<f32>,
    snow_layers: vec4<u32>,
    coverage: f32,
    base_blend: f32,
    fade_snow: f32,
    fade_base: f32,
    technique_set: u32,
    time: f32,
}

struct Surface {
    albedo: vec3<f32>,
    specular: f32,
    normal: vec3<f32>,
    eccentricity: f32,
    emission: vec3<f32>,
}
