//! The drop helicopter's `translucent` technique (`heli_translucent.wesl`; pull request #185: out of the world's
//! `ride::helicopter`, which draws the helicopter).

use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline, MaterialPlugin};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, BlendComponent, BlendFactor, BlendOperation, BlendState, RenderPipelineDescriptor, ShaderType,
    SpecializedMeshPipelineError,
};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;

use crate::objects::material::{LDR_FRAME_FORMAT, LDR_POST_PARTICLES_LABEL};

const TRANSLUCENT_SHADER: &str = "embedded://ssx_bevy/ride/heli_translucent.wesl";

pub type HeliTranslucentMaterial = ExtendedMaterial<StandardMaterial, HeliTranslucentExtension>;

pub struct HeliTranslucentPlugin;

/// The shaders of this module, registered as the game embeds them: at its build (below), and through the shell's
/// `hooks::shaders::embed` for the shader hooks' check (`ssx-shader-check`), which composes them without a game.
pub fn embed_shaders(app: &mut App) {
    crate::embed_asset(app, "ssx_bevy/ride/heli_translucent.wesl", include_bytes!("heli.wesl"));
}

impl Plugin for HeliTranslucentPlugin {
    fn build(&self, app: &mut App) {
        embed_shaders(app);
        app.add_plugins(MaterialPlugin::<HeliTranslucentMaterial>::default());
    }
}

#[derive(Clone, Copy, Debug, Default, Reflect, ShaderType)]
pub struct HeliTranslucentParams {
    pub shading: Vec4,
    pub tiles: Vec4,
}

/// `object_default_skinned.fx`'s `translucent` pass on the base material's diffuse texture.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[bind_group_data(HeliTranslucentKey)]
pub struct HeliTranslucentExtension {
    /// The level's light constants ([`LEVEL_LIGHT`]).
    #[storage(100, read_only)]
    pub light: Handle<ShaderBuffer>,
    #[uniform(101)]
    pub params: HeliTranslucentParams,
    #[texture(102)]
    #[sampler(103)]
    pub normal: Handle<Image>,
    #[texture(104)]
    pub specular: Handle<Image>,
    #[storage(122, read_only)]
    pub ldr_tonemap: Handle<ShaderBuffer>,
    /// Drawn into the tone-mapped 8-bit frame (the game's post chain runs).
    pub ldr: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Reflect)]
pub struct HeliTranslucentKey {
    pub ldr: bool,
}

impl From<&HeliTranslucentExtension> for HeliTranslucentKey {
    fn from(e: &HeliTranslucentExtension) -> Self {
        HeliTranslucentKey { ldr: e.ldr }
    }
}

impl MaterialExtension for HeliTranslucentExtension {
    fn vertex_shader() -> ShaderRef {
        crate::lighting::game::GAME_VERTEX_PATH.into()
    }

    fn fragment_shader() -> ShaderRef {
        TRANSLUCENT_SHADER.into()
    }

    /// The `translucent*` states (`fxo_dump object_default_skinned.fxo --states`).
    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        crate::lighting::game::specialize_game_vertex(descriptor, 100);
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(true);
        }
        let Some(fragment) = descriptor.fragment.as_mut() else { return Ok(()) };
        let Some(Some(target)) = fragment.targets.first_mut() else { return Ok(()) };
        target.blend = Some(BlendState {
            color: BlendComponent {
                src_factor: BlendFactor::SrcAlpha,
                dst_factor: BlendFactor::OneMinusSrcAlpha,
                operation: BlendOperation::Add,
            },
            alpha: BlendComponent {
                src_factor: BlendFactor::One,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
        });
        // the technique `translucent` has the TRAN pass only (0x829A8C68); 'TRAN' is the render type `transparency`
        // (0x83782E28), and a `GameObjectRenderObj`'s `transparency` is the render bin `Translucent`
        // (`renderbins.xml`), which main.scrape draws in `TranslucentPass_PostParticles`, after the particles
        // Docs/research/object-shaders.md "The helicopter"
        if key.bind_group_data.ldr {
            target.format = LDR_FRAME_FORMAT;
            fragment.shader_defs.push("SSX_LDR_TRANSLUCENT".into());
            descriptor.label = Some(LDR_POST_PARTICLES_LABEL.into());
        }
        Ok(())
    }
}
