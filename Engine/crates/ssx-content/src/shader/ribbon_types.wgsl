struct SurfaceIn {
    along: f32,
    radial: vec3<f32>,
    world_position: vec3<f32>,
    to_eye: vec3<f32>,
    time: f32,
}

struct Surface {
    color: vec3<f32>,
    alpha: f32,
}
