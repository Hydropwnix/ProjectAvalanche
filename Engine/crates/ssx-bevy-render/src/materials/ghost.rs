//! The rival ghosts' hologram material (`ghost_character_mat`, `ghost.wesl`; pull request #185: out of the world's
//! `rider::ghosts`, which spawns the holograms) and its per-frame values ([`GhostFrame`]).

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

/// The shaders of this module, registered as the game embeds them: at its build (below), and through the shell's
/// `hooks::shaders::embed` for the shader hooks' check (`ssx-shader-check`), which composes them without a game.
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

/// `ghost_character_mat` with one racer's `TintColour` / `hologlitchCollisionBlend` ([`GhostFrame`]).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[bind_group_data(GhostPipelineKey)]
pub struct GhostMaterial {
    #[uniform(0)]
    pub params: GhostParams,
    /// `normalTexture` = `ghost_normal` (DXN X, Y); the effect's sampler (CLAMP, trilinear).
    #[texture(1)]
    #[sampler(2)]
    pub normal: Handle<Image>,
    /// The hologram's frame buffer ([`GhostFrame`]).
    #[storage(3, read_only)]
    pub frame: Handle<ShaderBuffer>,
    /// Drawn into the tone-mapped 8-bit frame (the game's post chain runs), else into Bevy's HDR target.
    pub ldr: bool,
    /// A package's hook of the ghost family drawn (its variant's hash once composed and validated: `render::hooks`;
    /// `content.md` §15.14); `None` the family's own shader.
    pub hook: Option<u64>,
    /// The hook a package's `ghost_character_mat` names and the key it is kept under, followed while it composes.
    pub hook_wanted: Option<(u64, String)>,
    /// The rounds of def sets the drawn hook has had admitted (`hooks::runtime::epoch`).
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

/// The ghost family's entry module in a hook variant: the fragment shader (the vertex shader is Bevy's skinned mesh
/// shader, and the hologram has no prepass).
const HOOK_ENTRIES: PipelineEntries = PipelineEntries {
    fragment: "rider/ghost/ghost.wesl",
    vertex: None,
    prepass_vertex: None,
    prepass_fragment: "rider/ghost/ghost.wesl",
};

/// A hologram's per-frame values (`GhostFrame` in `ghost.wesl`): its `TintColour` (rgb, alpha = the racer's fade) and
/// `hologlitchCollisionBlend`, in a storage buffer its material binds.
// PORT(choice): the values that change while a racer of type 0 fades and glitches (up to once a simulation step:
// `Racers_UpdateFade` 0x82501BA0 hands `hologlitchCollisionBlend` to the racer's render object as an attribute, [r29+0xC]
// vt+0x8 with the key of "hologlitchCollisionBlend" 0x838C9C30 at 0x82502214…0x8250222C, and `Racer_SetTint`
// 0x824FD6A0 its `TintColour`) live in a 32-byte storage buffer written in place (Bevy 0.20's
// `GpuShaderBuffer::prepare_asset` writes a buffer of the same size into the GPU buffer it has), so the material and its
// bind group stay; as uniforms of the material each change made Bevy prepare it again (`AsBindGroup`: a new uniform
// buffer and bind group) and specialise its entities again.
pub struct GhostFrame {
    buffer: Handle<ShaderBuffer>,
    tint: Vec4,
    hologlitch: Vec4,
}

impl GhostFrame {
    /// A hologram's buffer with its `TintColour` (rgba) and no glitch.
    pub fn new(tint: Vec4, buffers: &mut Assets<ShaderBuffer>) -> Self {
        let bytes = ghost_frame_bytes(tint, Vec4::ZERO);
        let buffer = buffers.add(ShaderBuffer::new(bytes.to_vec(), RenderAssetUsages::default()));
        GhostFrame { buffer, tint, hologlitch: Vec4::ZERO }
    }

    /// The buffer its material binds.
    pub fn handle(&self) -> Handle<ShaderBuffer> {
        self.buffer.clone()
    }

    /// This frame's `TintColour`, written when it changed.
    pub fn set_tint(&mut self, tint: Vec4, buffers: &mut Assets<ShaderBuffer>) {
        if self.tint != tint {
            self.write(tint, self.hologlitch, buffers);
        }
    }

    /// This frame's `hologlitchCollisionBlend`, written when it changed.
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

/// A [`GhostFrame`]'s 32 bytes (two `vec4<f32>`, little-endian).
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

    /// The `translucent*` passes' states (`fxo_dump player_ghost.fxo
    /// --states`), into the 8-bit frame with the post chain.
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The buffer's floats (little-endian bytes).
    fn floats(buffers: &Assets<ShaderBuffer>, frame: &GhostFrame) -> Vec<f32> {
        let buffer = buffers.get(&frame.buffer).expect("the hologram's buffer");
        assert_eq!(buffer.buffer_size(), 32, "the GPU buffer is written in place only at the same size");
        let bytes: &[u8] = buffer.cast_slice().expect("initialised");
        bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect()
    }

    /// A hologram's `TintColour` and `hologlitchCollisionBlend` go into its frame buffer at the same size (so Bevy
    /// writes the GPU buffer it has and the material stays), where `GhostFrame` in `ghost.wesl` reads them. (Out of
    /// the world's `rider::ghosts` tests with pull request #185: the frame is this crate's.)
    #[test]
    fn a_holograms_tint_and_glitch_are_written_into_its_frame_buffer_in_place() {
        let mut buffers = Assets::<ShaderBuffer>::default();
        let tint = Vec4::new(0.95, 0.72, 0.02, 1.0);
        let mut frame = GhostFrame::new(tint, &mut buffers);
        assert_eq!(floats(&buffers, &frame), [0.95, 0.72, 0.02, 1.0, 0.0, 0.0, 0.0, 0.0]);
        frame.set_hologlitch(Vec4::new(0.5, 0.25, 0.0, 0.0), &mut buffers);
        frame.set_tint(tint.with_w(0.5), &mut buffers);
        assert_eq!(floats(&buffers, &frame), [0.95, 0.72, 0.02, 0.5, 0.5, 0.25, 0.0, 0.0]);
    }
}
