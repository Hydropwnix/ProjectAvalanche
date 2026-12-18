struct Tone {
    hable_a: vec4<f32>,
    hable_b: vec4<f32>,
    exposure: vec4<f32>,
}

@group(0) @binding(0) var<uniform> tone: Tone;
@group(0) @binding(1) var scene: texture_2d<f32>;

struct FullOut {
    @builtin(position) position: vec4<f32>,
};

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> FullOut {
    let uv = vec2(f32(i >> 1u), f32(i & 1u)) * 2.0;
    var out: FullOut;
    out.position = vec4(uv * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0);
    return out;
}

fn hable(x: vec3<f32>, a: vec4<f32>, b: vec4<f32>) -> vec3<f32> {
    return (x * (a.x * x + a.z) + a.w) / (x * (a.x * x + a.y) + b.x) - b.y;
}

@fragment
fn fs_resolve(in: FullOut) -> @location(0) vec4<f32> {
    let c = textureLoad(scene, vec2<i32>(floor(in.position.xy)), 0);
    let a = clamp(c.a, 0.0, 1.0);
    if a <= 0.0 {
        return vec4<f32>(0.0);
    }
    let lin = max(c.rgb / a, vec3<f32>(0.0)) * tone.exposure.x;
    let t = hable(lin * tone.exposure.y, tone.hable_a, tone.hable_b) * tone.hable_b.z;
    return vec4<f32>(sqrt(clamp(t, vec3<f32>(0.0), vec3<f32>(1.0))), a);
}
