struct GameLight {
    ramp_lit: vec4<f32>,
    ramp_shade: vec4<f32>,
    ramp_bounce: vec4<f32>,
    light_dir: vec4<f32>,
    bounce_dir: vec4<f32>,
    rim_shadow: vec4<f32>,
    specular: vec4<f32>,
    fog_color: vec4<f32>,
    fog_data: vec4<f32>,
    sparkle: vec4<f32>,
    misc: vec4<f32>,
}

struct Scattering {
    beta_r: vec4<f32>,
    beta_dash_r: vec4<f32>,
    beta_m: vec4<f32>,
    beta_dash_m: vec4<f32>,
    heights: vec4<f32>,
    multipliers: vec4<f32>,
    sun_dir: vec4<f32>,
    sun_colour: vec4<f32>,
}

struct Aerial {
    extinction: vec3<f32>,
    inscatter: vec3<f32>,
}

const LOG2E: f32 = 1.442695;

fn aerial_perspective(pw: vec3<f32>, camera: vec3<f32>, s: Scattering) -> Aerial {
    let d = pw * 0.001 - camera * 0.001;
    let dist = sqrt(dot(d, d));
    let vw = d * inverseSqrt(dot(d, d));
    let radius = s.beta_dash_r.w;
    let q = vec3(pw.x * 0.001, pw.y * 0.001 + radius, pw.z * 0.001);
    let h = sqrt(dot(q, q)) - radius;
    let rho_r = exp2((s.heights.y - h) * (s.heights.x * LOG2E));
    let rho_m = exp2((s.heights.w - h) * (s.heights.z * LOG2E));
    let sigma = rho_r * s.beta_r.xyz + rho_m * s.beta_m.xyz;
    let t = exp2(-sigma * (dist * LOG2E));
    let cw = saturate(dot(vw, s.sun_dir.xyz));
    let g = s.beta_r.w;
    let num = 1.0 - g * g;
    let den = exp2(1.5 * log2(abs(1.0 + g * g - 2.0 * g * cw)));
    let mie = select(num * (1.0 / den), 0.0, num == 0.0);
    let bd = s.beta_dash_r.xyz * (1.0 + cw * cw) + s.beta_dash_m.xyz * mie;
    let fr = bd * (1.0 / (s.beta_r.xyz + s.beta_m.xyz));
    return Aerial(t * s.multipliers.x, fr * (1.0 - t) * s.multipliers.y * s.sun_colour.rgb);
}
