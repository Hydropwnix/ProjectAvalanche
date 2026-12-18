struct SurfaceIn {
    // UV 0 as the mesh has it (before the spin and diffuseTile; 0 when the mesh has none)
    uv: vec2<f32>,
    // world space; the normal is the interpolated vertex normal, unit length
    world_position: vec3<f32>,
    world_normal: vec3<f32>,
    // unit vector from the surface to the eye
    to_eye: vec3<f32>,
    // the spun, tiled texel the effect reads
    texel: vec4<f32>,
    // the vertex colour: x weighs the core, y the texture, z the exterior and the specular
    vertex_colour: vec4<f32>,
    // the pulse (1 − pulseAmount / 2 to 1)
    pulse: f32,
    // seconds of the effect's clock (Time)
    time: f32,
}

struct Surface {
    color: vec3<f32>,
    alpha: f32,
}
