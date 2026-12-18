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
    // the part's slot: 0 head, 1 hair, 2 eyes, 3 headgear, 4 jackets, 5 pants, 6 gloves, 7 boots, 8 goggles,
    // 9 headlamp, 10 protection, 11 thermal, 12 oxygentank, 13 iceaxe, 14 wingsuit, 15 snowboard; 16 none (a racer's,
    // a model view's subject that is no worn item)
    slot: u32,
    // the effect: 0 player_body, 1 player_hair, 2 player_eye, 3 player_apparel, 4 player_board, 5 player_wingsuit,
    // 6 player_secondary
    effect: u32,
}

struct Surface {
    // the diffuse texel as the effect reads it: rgb raw (the effect squares it), a = the alpha kill's value and the
    // glow's mask
    base_color: vec4<f32>,
    // the normal map's x, y (0.5, 0.5: the vertex normal)
    normal_xy: vec2<f32>,
    // the specular map's rgb (player_hair reads rgb, the other effects g)
    specular: vec3<f32>,
    // specularIntensity and specularEccentricity (the Phong exponent)
    specular_intensity: f32,
    eccentricity: f32,
    // the rim light's multiplier: player_board's rimMult, 1 for the other effects (player_eye draws no rim)
    rim: f32,
    // the glow before its mask (base_color.a) and glow_mult: rgb = colour × strength (player_apparel: glowColour ×
    // glowEnable × glowIntensity; player_board: glowEnable × glowIntensity; the other effects 0), a = 1: multiplied by
    // the albedo (player_board's), 0: as given
    glow: vec4<f32>,
    // dynamicGlowMult.y: 0 while the worn gear does not glow (GlowOff), 1 while it does (GlowOn)
    glow_mult: f32,
    // added to the lit colour before the fog (0 from the effect)
    emission: vec3<f32>,
}

struct Look {
    // x = the parts the look sets (0 to 8), y = 1 when the material has a part mask (else part_mask is a 1 × 1 black
    // texture), z = the part's slot (as SurfaceIn.slot), w = 0
    info: vec4<f32>,
    // the colour as a diffuse texel (rgb raw, the effect squares it), a = 1 when set
    colour: array<vec4<f32>, 9>,
    // specular intensity, eccentricity, rim multiplier, w = 1 when set
    finish: array<vec4<f32>, 9>,
    // the glow's colour × intensity, w = its flags: 1 set, 2 shown also while the worn gear does not glow (else only
    // while it does, as the effects' glow), 4 multiplied by the albedo (a glow without a colour, as player_board's)
    glow: array<vec4<f32>, 9>,
}

struct VertexIn {
    position: vec3<f32>,
    normal: vec3<f32>,
    uv: vec2<f32>,
    time: f32,
}
