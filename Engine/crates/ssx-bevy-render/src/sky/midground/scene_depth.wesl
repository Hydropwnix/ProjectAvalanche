import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

@group(0) @binding(0) var midground_depth: texture_depth_2d;

@fragment
fn copy_depth(in: FullscreenVertexOutput) -> @builtin(frag_depth) f32 {
    let d = textureLoad(midground_depth, vec2<i32>(in.position.xy), 0);
    if d == 0.0 {
        discard;
    }
    return d;
}

@fragment
fn clear_depth(in: FullscreenVertexOutput) -> @builtin(frag_depth) f32 {
    if textureLoad(midground_depth, vec2<i32>(in.position.xy), 0) == 0.0 {
        discard;
    }
    return 0.0;
}
