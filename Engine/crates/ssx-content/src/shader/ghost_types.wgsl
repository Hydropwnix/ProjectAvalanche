struct SurfaceIn {
    // UV 0 (0 when the mesh has none)
    uv: vec2<f32>,
    // world space; the normal is the normal map's, unit length
    world_position: vec3<f32>,
    world_normal: vec3<f32>,
    // unit vector from the surface to the eye
    to_eye: vec3<f32>,
    // the fresnel term (0 facing the eye, 1 at the silhouette) and the stripes' brightness (0.5 to 1)
    fresnel: f32,
    stripe: f32,
    // the racer's tint: rgb, and its fade as alpha (TintColour)
    tint: vec4<f32>,
    // seconds of the shader clock
    time: f32,
}

struct Surface {
    color: vec3<f32>,
    alpha: f32,
}
