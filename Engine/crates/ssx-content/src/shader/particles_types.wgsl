struct SurfaceIn {
    // the texture coordinate (the animated sheet's cell included)
    uv: vec2<f32>,
    // the particle's age over its life, 0 to 1 (the glare's: its pulse phase)
    age: f32,
    // the technique (`content.md` §15.6 lists them): 0 spray, 1 additive, 2 alpha, 3 snow ramp, 4 snow alpha,
    // 5 instance ramp, 6 snowfall, 7 ribbon, 8 avalanche, 9 spray ramp, 10 ribbon alpha, 11 glare,
    // 12 z-feather additive, 13 z-feather alpha
    technique: u32,
    // seconds of the shader clock
    time: f32,
}

struct Surface {
    texel: vec4<f32>,
    color: vec4<f32>,
}
