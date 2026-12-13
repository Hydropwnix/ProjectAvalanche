struct SurfaceIn {
    // the texture coordinate: the earth's longitude and latitude (0 to 1, after the relief mapping), the halo's UV 0
    uv: vec2<f32>,
    // view space: the earth's sphere normal (unit length; the halo's 0, 0, 1)
    normal: vec3<f32>,
    // view space: unit vector from the surface to the eye (the halo's 0, 0, 1)
    to_eye: vec3<f32>,
    // 0 the earth (`forward`), 1 the halo (`forwardHalo`)
    technique: u32,
    // seconds of the globe's clock (gameTime)
    time: f32,
}

struct Surface {
    // linear: the earth's diffuse texel squared plus its clouds; the halo's frost texel squared (a value the hook
    // changes is clamped to 0 to 1 there)
    albedo: vec3<f32>,
    // view space: the earth's relief normal (any length: the family normalises it)
    normal: vec3<f32>,
    // 0 open sea to 1 land or cloud (no sea specular); a value the hook changes is clamped to 0 to 1
    sea: f32,
    // added to the lit earth before the scattering (0 from the effect)
    emission: vec3<f32>,
}
