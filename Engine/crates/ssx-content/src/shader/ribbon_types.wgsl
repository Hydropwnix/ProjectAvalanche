struct SurfaceIn {
    // where along the trail: 0 at its oldest point, 1 at the racer
    along: f32,
    // the tube's outward direction at the pixel (world space, unit length)
    radial: vec3<f32>,
    // world space
    world_position: vec3<f32>,
    // unit vector from the surface to the eye
    to_eye: vec3<f32>,
    // seconds of the shader clock
    time: f32,
}

struct Surface {
    color: vec3<f32>,
    alpha: f32,
}
