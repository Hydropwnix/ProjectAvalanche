use bevy::asset::RenderAssetUsages;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, BlendComponent, BlendFactor, BlendOperation, BlendState, RenderPipelineDescriptor, ShaderType,
    SpecializedMeshPipelineError,
};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;

use crate::hooks::follow::{FollowedHooks, FollowedMaterial, follow_content};
use crate::hooks::runtime::{self, HookedMaterial, PipelineEntries};
use crate::objects::material::{LDR_FRAME_FORMAT, LDR_PIPELINE_LABEL};

const SHADER_PATH: &str = "embedded://ssx_bevy/rider/ghost/ghost.wesl";

pub struct GhostMaterialPlugin;

pub fn embed_shaders(app: &mut App) {
    crate::embed_asset(app, "ssx_bevy/rider/ghost/ghost.wesl", include_bytes!("ghost.wesl"));
}

impl Plugin for GhostMaterialPlugin {
    fn build(&self, app: &mut App) {
        embed_shaders(app);
        app.add_plugins(MaterialPlugin::<GhostMaterial>::default())
            .init_resource::<FollowedHooks<GhostMaterial>>()
            .add_systems(
                bevy::prelude::Update,
                (follow_content::<GhostMaterial>, runtime::follow_hooks::<GhostMaterial>).chain(),
            );
    }
}

#[derive(Clone, Copy, Debug, Default, Reflect, ShaderType)]
pub struct GhostParams {
    pub ghost_color: Vec4,
    pub ghost_base_color: Vec4,
    pub shading: Vec4,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[bind_group_data(GhostPipelineKey)]
pub struct GhostMaterial {
    #[uniform(0)]
    pub params: GhostParams,
    #[texture(1)]
    #[sampler(2)]
    pub normal: Handle<Image>,
    #[storage(3, read_only)]
    pub frame: Handle<ShaderBuffer>,
    pub ldr: bool,
    pub hook: Option<u64>,
    pub hook_wanted: Option<(u64, String)>,
    pub hook_epoch: u64,
}

impl HookedMaterial for GhostMaterial {
    fn hook_wanted(&self) -> Option<&(u64, String)> {
        self.hook_wanted.as_ref()
    }

    fn hook_drawn(&self) -> (Option<u64>, u64) {
        (self.hook, self.hook_epoch)
    }

    fn set_hook_drawn(&mut self, hook: Option<u64>, epoch: u64) {
        self.hook = hook;
        self.hook_epoch = epoch;
    }
}

impl FollowedMaterial for GhostMaterial {
    fn set_hook_wanted(&mut self, wanted: Option<(u64, String)>) {
        self.hook_wanted = wanted;
    }
}

const HOOK_ENTRIES: PipelineEntries = PipelineEntries {
    fragment: "rider/ghost/ghost.wesl",
    vertex: None,
    prepass_vertex: None,
    prepass_fragment: "rider/ghost/ghost.wesl",
};

// PORT(choice): the values that change while a racer of type 0 fades and glitches (up to once a simulation step:
// `Racers_UpdateFade` 0x82501BA0 hands `hologlitchCollisionBlend` to the racer's render object as an attribute, [r29+0xC]
// vt+0x8 with the key of "hologlitchCollisionBlend" 0x838C9C30 at 0x82502214…0x8250222C, and `Racer_SetTint`
// 0x824FD6A0 its `TintColour`) live in a 32-byte storage buffer written in place (Bevy 0.20's
// `GpuShaderBuffer::prepare_asset` writes a buffer of the same size into the GPU buffer it has), so the material and its
// bind group stay; as uniforms of the material each change made Bevy prepare it again (`AsBindGroup`: a new uniform
// buffer and bind group) and specialise its entities again.
pub struct GhostFrame {
    pub buffer: Handle<ShaderBuffer>,
    tint: Vec4,
    hologlitch: Vec4,
}

impl GhostFrame {
    pub fn new(tint: Vec4, buffers: &mut Assets<ShaderBuffer>) -> Self {
        let bytes = ghost_frame_bytes(tint, Vec4::ZERO);
        let buffer = buffers.add(ShaderBuffer::new(bytes.to_vec(), RenderAssetUsages::default()));
        GhostFrame { buffer, tint, hologlitch: Vec4::ZERO }
    }

    pub fn handle(&self) -> Handle<ShaderBuffer> {
        self.buffer.clone()
    }

    pub fn set_tint(&mut self, tint: Vec4, buffers: &mut Assets<ShaderBuffer>) {
        if self.tint != tint {
            self.write(tint, self.hologlitch, buffers);
        }
    }

    pub fn set_hologlitch(&mut self, hologlitch: Vec4, buffers: &mut Assets<ShaderBuffer>) {
        if self.hologlitch != hologlitch {
            self.write(self.tint, hologlitch, buffers);
        }
    }

    fn write(&mut self, tint: Vec4, hologlitch: Vec4, buffers: &mut Assets<ShaderBuffer>) {
        if let Some(mut buffer) = buffers.get_mut(&self.buffer) {
            (self.tint, self.hologlitch) = (tint, hologlitch);
            buffer.clear();
            buffer.extend_from_slice(&ghost_frame_bytes(tint, hologlitch));
        }
    }
}

fn ghost_frame_bytes(tint: Vec4, hologlitch: Vec4) -> [u8; 32] {
    let mut out = [0; 32];
    for (chunk, f) in
        out.as_chunks_mut::<4>().0.iter_mut().zip(tint.to_array().into_iter().chain(hologlitch.to_array()))
    {
        *chunk = f.to_le_bytes();
    }
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Reflect)]
pub struct GhostPipelineKey {
    pub ldr: bool,
    pub hook: Option<u64>,
    pub hook_epoch: u64,
}

impl From<&GhostMaterial> for GhostPipelineKey {
    fn from(m: &GhostMaterial) -> Self {
        GhostPipelineKey { ldr: m.ldr, hook: m.hook, hook_epoch: m.hook_epoch }
    }
}

impl Material for GhostMaterial {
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
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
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
        if key.bind_group_data.ldr {
            target.format = LDR_FRAME_FORMAT;
            descriptor.label = Some(LDR_PIPELINE_LABEL.into());
        }
        if let Some(hash) = key.bind_group_data.hook {
            runtime::specialize(descriptor, hash, &HOOK_ENTRIES);
        }
        Ok(())
    }
}
