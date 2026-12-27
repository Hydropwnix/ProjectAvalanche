//! The player shadow query's material (`shadow_query.wesl`; pull request #185: out of the world's
//! `particles::shadow_query`, which places the query and reads its result back).

use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, CompareFunction, RenderPipelineDescriptor, SpecializedMeshPipelineError,
};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;

const SHADER_PATH: &str = "embedded://ssx_bevy/particles/shadow_query.wesl";

/// The query's material: the point's buffer and the result buffer.
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
pub struct ShadowQueryMaterial {
    /// One `vec4<f32>`: the world's query writes it (`particles::shadow_query`, the rider's point at the render time).
    #[storage(0, read_only, visibility(fragment))]
    pub point: Handle<ShaderBuffer>,
    #[storage(1, visibility(fragment))]
    pub result: Handle<ShaderBuffer>,
}

impl Material for ShadowQueryMaterial {
    fn fragment_shader() -> ShaderRef {
        SHADER_PATH.into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    /// Drawn whatever is in front of it (the query must run every frame), writing no depth.
    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(false);
            depth.depth_compare = Some(CompareFunction::Always);
        }
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// The shaders of this module, registered as the game embeds them: at its build ([`register`]), and through the
/// shell's `hooks::shaders::embed` for the shader hooks' check (`ssx-shader-check`), which composes them without a
/// game.
pub fn embed_shaders(app: &mut App) {
    crate::embed_asset(app, "ssx_bevy/particles/shadow_query.wesl", include_bytes!("shadow_query.wesl"));
}

/// Registers the material and its shader (the world's query adds its entity and the read-back).
pub fn register(app: &mut App) {
    embed_shaders(app);
    app.add_plugins(MaterialPlugin::<ShadowQueryMaterial>::default());
}
