use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, CompareFunction, RenderPipelineDescriptor, SpecializedMeshPipelineError,
};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;

const SHADER_PATH: &str = "embedded://ssx_bevy/particles/shadow_query.wesl";

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
pub struct ShadowQueryMaterial {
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

pub fn embed_shaders(app: &mut App) {
    crate::embed_asset(app, "ssx_bevy/particles/shadow_query.wesl", include_bytes!("shadow_query.wesl"));
}

pub fn register(app: &mut App) {
    embed_shaders(app);
    app.add_plugins(MaterialPlugin::<ShadowQueryMaterial>::default());
}
