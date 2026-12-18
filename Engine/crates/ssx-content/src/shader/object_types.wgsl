struct SurfaceIn {
    // UV 0 and UV 1 (0 when the mesh has none)
    uv: vec2<f32>,
    uv_b: vec2<f32>,
    // world space; the normal is the interpolated vertex normal, unit length
    world_position: vec3<f32>,
    world_normal: vec3<f32>,
    // unit vector from the surface to the eye
    to_eye: vec3<f32>,
    // seconds of the shader clock
    time: f32,
}

struct Surface {
    // the diffuse texel as the family reads it: rgb raw (the family squares it), a = the alpha test's value and the
    // glow mask
    base_color: vec4<f32>,
    // the normal map's x, y (0.5, 0.5 = the vertex normal)
    normal_xy: vec2<f32>,
    // the specular map's g (the family multiplies it by specularIntensity and squares it)
    specular: f32,
    // added to the lit colour before the fog (0 from the family)
    emission: vec3<f32>,
}

struct VertexIn {
    position: vec3<f32>,
    normal: vec3<f32>,
    uv: vec2<f32>,
    time: f32,
}
