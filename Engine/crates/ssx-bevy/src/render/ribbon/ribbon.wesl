import bevy_pbr::render::{
    mesh_functions,
    forward_io::VertexOutput,
    view_transformations::position_world_to_clip,
};
import bevy_pbr::render::mesh_view_bindings::view;
@if(SSX_HOOK_SURFACE)
import super::hook;
@if(SSX_HOOK_SURFACE)
import package::render::ribbon::hook_types;
@if(SSX_HOOK_SURFACE)
import bevy_pbr::render::mesh_view_bindings::globals;
@if(SSX_HOOK_SURFACE)
import package::render::hooks::guard;

struct RibbonParams {
    fade: vec4<f32>,
    racer: u32,
    capacity: u32,
}

struct RibbonVertex {
    position: vec4<f32>,
    direction: vec4<f32>,
    colour: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: RibbonParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<storage, read> frames: array<vec4<u32>>;

fn frame_floats(at: u32) -> vec4<f32> {
    return bitcast<vec4<f32>>(frames[at]);
}

struct RibbonVertexInput {
    @builtin(instance_index) instance_index: u32,
    @location(0) number: u32,
}

@vertex
fn vertex(in: RibbonVertexInput) -> VertexOutput {
    var out: VertexOutput;
    let frame = params.racer * (2u + 18u * params.capacity);
    let last = max(frames[frame + 1u].x, 1u) - 1u;
    let at = frame + 2u + 3u * (min(in.number / 6u, last) * 6u + in.number % 6u);
    let v = RibbonVertex(frame_floats(at), frame_floats(at + 1u), frame_floats(at + 2u));
    let world_from_local = mesh_functions::get_world_from_local(in.instance_index);
    let world = mesh_functions::mesh_position_local_to_world(world_from_local, vec4(v.position.xyz, 1.0));
    out.position = position_world_to_clip(world.xyz);
    out.world_position = world;
    out.world_normal = (world_from_local * vec4(v.direction.xyz, 0.0)).xyz;
@if(VERTEX_COLORS) {
    let to_eye = view.world_position - v.position.xyz;
    let d = sqrt(abs(dot(to_eye, to_eye)));
    let k = saturate((d - params.fade.x) * (1.0 / (params.fade.y - params.fade.x)));
    let colour = frame_floats(frame);
    out.color = vec4(v.colour.rgb * colour.rgb, v.colour.a * colour.a * k);
}
@if(VERTEX_UVS_A)
    out.uv = vec2(f32(min(in.number / 6u, last)) / f32(max(last, 1u)), 0.0);
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = in.instance_index;
    return out;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    var c = vec4(0.0);
@if(VERTEX_COLORS)
    c = in.color;
@if(SSX_HOOK_SURFACE) {
    var along = 0.0;
@if(VERTEX_UVS_A)
    along = in.uv.x;
    let hooked = hook::surface(
        hook_types::SurfaceIn(
            along,
            safe_normalize(in.world_normal),
            in.world_position.xyz,
            safe_normalize(view.world_position - in.world_position.xyz),
            globals.time,
        ),
        hook_types::Surface(c.rgb, 1.0),
    );
    c = vec4(guard::texel3(c.rgb, hooked.color), c.a * guard::texel(1.0, hooked.alpha));
}
    return vec4(sqrt(abs(c.rgb)), c.a);
}

@if(SSX_HOOK_SURFACE)
fn safe_normalize(v: vec3<f32>) -> vec3<f32> {
    let l = length(v);
    return select(vec3(0.0), v / l, l > 0.0);
}
