import bevy_pbr::render::{
    mesh_functions,
    forward_io::VertexOutput,
    view_transformations::position_world_to_clip,
};
import bevy_pbr::render::mesh_view_bindings::view;

struct RibbonParams {
    fade: vec4<f32>,
    racer: u32,
}

struct RibbonVertex {
    position: vec4<f32>,
    direction: vec4<f32>,
    colour: vec4<f32>,
}

struct RibbonFrame {
    colour: vec4<f32>,
    points: u32,
    vertices: array<RibbonVertex, 768>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: RibbonParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<storage, read> frames: array<RibbonFrame>;

struct RibbonVertexInput {
    @builtin(instance_index) instance_index: u32,
    @location(0) number: u32,
}

@vertex
fn vertex(in: RibbonVertexInput) -> VertexOutput {
    var out: VertexOutput;
    let frame = &frames[params.racer];
    let last = max((*frame).points, 1u) - 1u;
    let v = (*frame).vertices[min(in.number / 6u, last) * 6u + in.number % 6u];
    let world_from_local = mesh_functions::get_world_from_local(in.instance_index);
    let world = mesh_functions::mesh_position_local_to_world(world_from_local, vec4(v.position.xyz, 1.0));
    out.position = position_world_to_clip(world.xyz);
    out.world_position = world;
    out.world_normal = (world_from_local * vec4(v.direction.xyz, 0.0)).xyz;
@if(VERTEX_COLORS) {
    let to_eye = view.world_position - v.position.xyz;
    let d = sqrt(abs(dot(to_eye, to_eye)));
    let k = saturate((d - params.fade.x) * (1.0 / (params.fade.y - params.fade.x)));
    let colour = (*frame).colour;
    out.color = vec4(v.colour.rgb * colour.rgb, v.colour.a * colour.a * k);
}
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = in.instance_index;
    return out;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    var c = vec4(0.0);
@if(VERTEX_COLORS)
    c = in.color;
    return vec4(sqrt(abs(c.rgb)), c.a);
}
