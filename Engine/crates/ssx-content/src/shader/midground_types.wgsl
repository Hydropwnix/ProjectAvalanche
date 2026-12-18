struct SurfaceIn {
    // the mesh's UV 0
    uv: vec2<f32>,
    // world space; the normal is the interpolated vertex normal, unit length
    world_position: vec3<f32>,
    world_normal: vec3<f32>,
    // unit vector from the surface to the eye
    to_eye: vec3<f32>,
    // seconds of the shader clock
    time: f32,
}

struct Surface {
    // linear: the base, green and red channels squared and blended by the mask, the snow's 0.5 by mask.b + snowBias
    albedo: vec3<f32>,
    // the normal map through the tangent frame: world space, unit length
    normal: vec3<f32>,
    // the AO texel's y squared (1 = unoccluded)
    ao: f32,
    // added to the lit colour before the aerial perspective (0 from the family)
    emission: vec3<f32>,
}

struct VertexIn {
    position: vec3<f32>,
    normal: vec3<f32>,
    uv: vec2<f32>,
    time: f32,
}
