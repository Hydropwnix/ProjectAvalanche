// PORT(choice): a family keeps the bits of a value its hook returns unchanged (the identity hook draws as no hook)
// and its own value where the hook's is NaN or ±Inf (all exponent bits set); a changed finite value is clamped to the
// range the game's effect gives it: a texel 0 to 1, a unit normal (renormalised; the family's when the hook's has no
// length), an eccentricity 0 to 127 (the gbuffer's A8R8G8B8 alpha times 127: main.scrape DL_GBufferPass writes
// FrameBuffer, format A8R8G8B8, the light pass reads `127 * G.a`), an emission 0 to 31.875² / globalLightingMult
// (the console's HDR target HDR_FrameBufferSurface is A2B10G10R10F_EDRAM, its 7e3 channels 0 to 31.875 holding
// sqrt(colour × globalLightingMult)); a vertex offset that is NaN or ±Inf is no offset, a finite one at most the far
// plane's 8 000 m long (FLT_CameraFarPlanePreset: the game draws nothing farther). The console had no package code.

const EXPONENT: u32 = 0x7f800000u;
const HDR_TARGET_MAX: f32 = 1016.015625;
const HALF_MAX: f32 = 65504.0;
const OFFSET_REACH: f32 = 8000.0;
const ECCENTRICITY_MAX: f32 = 127.0;
const SPECULAR_INTENSITY_MAX: f32 = 8.0;
const RIM_MAX: f32 = 8.0;
const GLOW_MAX: f32 = 100.0;

fn finite(x: f32) -> bool {
    return (bitcast<u32>(x) & EXPONENT) != EXPONENT;
}

fn finite2(v: vec2<f32>) -> vec2<bool> {
    return (bitcast<vec2<u32>>(v) & vec2(EXPONENT)) != vec2(EXPONENT);
}

fn finite3(v: vec3<f32>) -> vec3<bool> {
    return (bitcast<vec3<u32>>(v) & vec3(EXPONENT)) != vec3(EXPONENT);
}

fn finite4(v: vec4<f32>) -> vec4<bool> {
    return (bitcast<vec4<u32>>(v) & vec4(EXPONENT)) != vec4(EXPONENT);
}

fn kept(game: f32, hook: f32, lo: f32, hi: f32) -> f32 {
    return select(game, clamp(hook, lo, hi), bitcast<u32>(hook) != bitcast<u32>(game) && finite(hook));
}

fn kept2(game: vec2<f32>, hook: vec2<f32>, lo: f32, hi: f32) -> vec2<f32> {
    let take = (bitcast<vec2<u32>>(hook) != bitcast<vec2<u32>>(game)) & finite2(hook);
    return select(game, clamp(hook, vec2(lo), vec2(hi)), take);
}

fn kept3(game: vec3<f32>, hook: vec3<f32>, lo: f32, hi: f32) -> vec3<f32> {
    let take = (bitcast<vec3<u32>>(hook) != bitcast<vec3<u32>>(game)) & finite3(hook);
    return select(game, clamp(hook, vec3(lo), vec3(hi)), take);
}

fn kept4(game: vec4<f32>, hook: vec4<f32>, lo: f32, hi: f32) -> vec4<f32> {
    let take = (bitcast<vec4<u32>>(hook) != bitcast<vec4<u32>>(game)) & finite4(hook);
    return select(game, clamp(hook, vec4(lo), vec4(hi)), take);
}

fn kept_finite4(game: vec4<f32>, hook: vec4<f32>) -> vec4<f32> {
    return select(game, hook, finite4(hook));
}

fn texel(game: f32, hook: f32) -> f32 {
    return kept(game, hook, 0.0, 1.0);
}

fn texel2(game: vec2<f32>, hook: vec2<f32>) -> vec2<f32> {
    return kept2(game, hook, 0.0, 1.0);
}

fn texel3(game: vec3<f32>, hook: vec3<f32>) -> vec3<f32> {
    return kept3(game, hook, 0.0, 1.0);
}

fn texel4(game: vec4<f32>, hook: vec4<f32>) -> vec4<f32> {
    return kept4(game, hook, 0.0, 1.0);
}

fn eccentricity(game: f32, hook: f32) -> f32 {
    return kept(game, hook, 0.0, ECCENTRICITY_MAX);
}

fn emission_max(glm: f32) -> f32 {
    let lowest = HDR_TARGET_MAX / HALF_MAX;
    return HDR_TARGET_MAX / select(lowest, glm, finite(glm) && glm > lowest);
}

fn emission(game: vec3<f32>, hook: vec3<f32>, glm: f32) -> vec3<f32> {
    return kept3(game, hook, 0.0, emission_max(glm));
}

fn normal(game: vec3<f32>, hook: vec3<f32>) -> vec3<f32> {
    let m = max(max(abs(hook.x), abs(hook.y)), abs(hook.z));
    let s = hook / m;
    let n = s * inverseSqrt(dot(s, s));
    let changed = any(bitcast<vec3<u32>>(hook) != bitcast<vec3<u32>>(game));
    return select(game, n, changed && all(finite3(hook)) && m > 0.0 && all(finite3(n)));
}

fn offset(hook: vec3<f32>, reach: f32) -> vec3<f32> {
    let m = max(max(abs(hook.x), abs(hook.y)), abs(hook.z));
    let s = hook / m;
    let l = length(s);
    let capped = select(hook, s * (reach / l), m > reach / l);
    return select(vec3(0.0), capped, all(finite3(hook)) && m > 0.0 && all(finite3(capped)));
}

fn offset_in(hook: vec3<f32>, frame: mat3x3<f32>, reach: f32) -> vec3<f32> {
    let m = max(max(abs(hook.x), abs(hook.y)), abs(hook.z));
    let w = frame * (hook / m);
    let l = length(w);
    let carried = select(w * m, w * (reach / l), m > reach / l);
    return select(vec3(0.0), carried, all(finite3(hook)) && m > 0.0 && l > 0.0 && all(finite3(carried)));
}
