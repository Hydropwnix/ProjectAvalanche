struct WaveSurface {
    light_view_offset: vec3<f32>,
    bounce_view: vec3<f32>,
    ramp0: vec3<f32>,
    ramp1: vec3<f32>,
    ramp2: vec3<f32>,
    ramp: vec4<f32>,
    misc: vec3<f32>,
    spec_colour: vec3<f32>,
    specular: vec2<f32>,
    diffuse_tile: vec2<f32>,
    normal_tile: vec2<f32>,
    specular_tile: vec2<f32>,
    hable_a: vec4<f32>,
    hable_b: vec3<f32>,
    exposure: f32,
}

struct WaveInterpolants {
    o1: vec4<f32>,
    o2: vec4<f32>,
    o3: vec3<f32>,
    o4: vec3<f32>,
    o5: vec3<f32>,
    o6: vec4<f32>,
}

fn xnormalize(v: vec3<f32>) -> vec3<f32> {
    let r = inverseSqrt(abs(dot(v, v)));
    return select(v * r, vec3<f32>(0.0), v == vec3<f32>(0.0));
}

fn wave_pixel(
    s: WaveSurface,
    view: mat4x4<f32>,
    v: WaveInterpolants,
    normal_tex: texture_2d<f32>,
    diffuse_tex: texture_2d<f32>,
    spec_tex: texture_2d<f32>,
    samp: sampler,
) -> vec4<f32> {
    let u = v.o1.w;
    let w = v.o2.w;
    let nt_raw = textureSample(normal_tex, samp, vec2<f32>(u * s.normal_tile.x, w * s.normal_tile.y)).xy;
    let dif = textureSample(diffuse_tex, samp, vec2<f32>(u * s.diffuse_tile.x, w * s.diffuse_tile.y));
    let spec = textureSample(spec_tex, samp, vec2<f32>(u * s.specular_tile.x, w * s.specular_tile.y)).y;
    let nt = normalize(vec3<f32>(nt_raw * 2.0 - 1.0, 1.0));
    let nn = v.o1.xyz;
    let tt = v.o2.xyz;
    let bb = cross(nn, tt);
    let np = nt.x * tt + nt.y * bb + nt.z * nn;
    let nw = xnormalize(np);
    let nv = (view * vec4<f32>(nw, 0.0)).xyz;
    let pv = (view * vec4<f32>(v.o3, 1.0)).xyz;
    let vdir = xnormalize(-pv);
    let l = xnormalize(s.light_view_offset);
    let nl = dot(l, nv);
    let ndl = saturate(dot(nv, l));
    let wr = ndl * (s.ramp.z - s.ramp.w) + s.ramp.w;
    let rim = saturate(exp2(s.ramp.y * log2(abs(1.0 - abs(dot(vdir, nv))))));
    let dd = nl + (rim - ndl) * wr;
    let bx = saturate((dot(nv, s.bounce_view) - s.misc.y) / (1.0 - s.misc.y));
    let light = mix(s.ramp1, s.ramp0, dd) * s.ramp.x + s.misc.x * bx * bx * (3.0 - 2.0 * bx) * s.ramp2;
    let r = l - (nl + ndl) * nv;
    let ph = saturate(dot(-vdir, r));
    let sp = exp2(log2(ph) * s.specular.y) * s.spec_colour;
    let si = s.specular.x * spec;
    let c = dif.rgb * dif.rgb * light + sp * (si * si);
    let col = v.o6.rgb * s.misc.z * c * v.o4 + v.o5;
    let x = col * s.exposure;
    let tm = ((x * (x * s.hable_a.x + s.hable_a.z) + s.hable_a.w) / (x * (x * s.hable_a.x + s.hable_a.y) + s.hable_b.x)
        - s.hable_b.y) * s.hable_b.z;
    return vec4<f32>(sqrt(abs(tm)), dif.a * v.o6.a);
}
