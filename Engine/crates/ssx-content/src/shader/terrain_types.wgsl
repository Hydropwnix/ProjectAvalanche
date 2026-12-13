struct SurfaceIn {
    // world space; the normal is the interpolated vertex normal, unit length
    world_position: vec3<f32>,
    world_normal: vec3<f32>,
    // unit vector from the surface to the eye
    to_eye: vec3<f32>,
    // the four snow lanes' weights (the vertex colour) and their layers: 0 Windswept, 1 Crusty, 2 Wet, 3 Groomed,
    // 4 Crud, 5 Powder, 7 none
    snow_weights: vec4<f32>,
    snow_layers: vec4<u32>,
    // the material pass's snow coverage (0 the base surfaces, 1 snow) and the base surface 1 -> 2 blend
    coverage: f32,
    base_blend: f32,
    // the game's distance fades: the snow detail (1 to 75 m, 0 past 125 m), the base surfaces (440 m, 480 m)
    fade_snow: f32,
    fade_base: f32,
    // the face group's technique set: 0 the full one, 1 no base surfaces, 2 no snow types, 3 the simple one
    technique_set: u32,
    // seconds of the shader clock
    time: f32,
}

struct Surface {
    // linear: the base surfaces' diffuse squared, blended towards the snow's 0.5 by the coverage
    albedo: vec3<f32>,
    // the specular intensity: the base surfaces' mask squared times their intensity, blended towards the snow's
    specular: f32,
    // the gbuffer normal: world space, unit length (the family uses it as given)
    normal: vec3<f32>,
    // the Phong exponent as the gbuffer stores it (the light pass raises R.V to 127 times it)
    eccentricity: f32,
    // added to the lit colour before the fog (0 from the family)
    emission: vec3<f32>,
}
