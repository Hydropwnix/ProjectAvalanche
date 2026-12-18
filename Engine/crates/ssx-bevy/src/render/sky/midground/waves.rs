use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use bevy::prelude::{Handle, Image, Mat4, Vec4};
use bevy::render::render_resource::{BlendState, ColorWrites, CompareFunction, Face, ShaderType};
use ssx_assets::vault_db::Material;

use super::MeshData;
use crate::render::lighting::GameLighting;
use crate::render::lighting::game::GameLightUniform;

pub const EFFECT: &str = ssx_assets::texture_slots::WAVE_EFFECT;
pub const TECHNIQUE: &str = "translucent";

pub use ssx_assets::texture_slots::WAVE_TEXTURES as TEXTURES;

#[derive(Debug, Default)]
pub struct WaveMesh {
    pub streams: MeshData,
    pub colours: Vec<[u8; 4]>,
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct ScatteringUniform {
    pub beta_r: Vec4,
    pub beta_dash_r: Vec4,
    pub beta_m: Vec4,
    pub beta_dash_m: Vec4,
    pub heights: Vec4,
    pub multipliers: Vec4,
    pub sun_dir: Vec4,
    pub sun_colour: Vec4,
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct WavePartUniform {
    pub world: Mat4,
    pub light: GameLightUniform,
    pub scattering: ScatteringUniform,
    pub uv: Vec4,
    pub tiles: Vec4,
    pub specular: Vec4,
}

pub struct WaveLoad {
    pub mesh: Arc<WaveMesh>,
    pub images: Vec<crate::render::uploads::LevelImage>,
    pub uniform: WavePartUniform,
}

#[derive(Clone)]
pub struct WaveSettings {
    pub mesh: Arc<WaveMesh>,
    pub textures: Vec<Handle<Image>>,
    pub uniform: WavePartUniform,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WaveStates {
    pub cull: Option<Face>,
    pub depth: (CompareFunction, bool),
    pub blend: Option<BlendState>,
    pub writes: ColorWrites,
}

impl WaveStates {
    pub fn load() -> Result<Self> {
        Ok(Self {
            cull: crate::render::fx_states::cull(EFFECT, TECHNIQUE)?,
            depth: crate::render::fx_states::depth_test(EFFECT, TECHNIQUE)?,
            blend: crate::render::fx_states::blend(EFFECT, TECHNIQUE)?,
            writes: crate::render::fx_states::color_writes(EFFECT, TECHNIQUE)?,
        })
    }
}

pub fn sampler_descriptor() -> Result<bevy::image::ImageSamplerDescriptor> {
    let states = TEXTURES
        .iter()
        .map(|t| {
            let name = format!("{}Sampler", t);
            crate::render::fx_states::sampler(EFFECT, TECHNIQUE, &name)
        })
        .collect::<Result<Vec<_>>>()?;
    let first = states.first().context("no sampler")?;
    for (t, s) in TEXTURES.iter().zip(&states) {
        anyhow::ensure!(
            s.key() == first.key() && s.lod_bias == 0.0,
            "{EFFECT} {TECHNIQUE}: {t}Sampler's states differ from {}Sampler's or carry a LOD bias",
            TEXTURES[0]
        );
    }
    first.descriptor()
}

pub fn shader_lanes(colours: &[[u8; 4]]) -> Vec<[u8; 4]> {
    colours.iter().map(|&[b0, b1, b2, b3]| [b3, b2, b1, b0]).collect()
}

pub fn load(root: &Path, l: &GameLighting, world: Mat4, geometry: &str, material: &Material) -> Result<WaveLoad> {
    let o = super::static_mesh(root, geometry)?;
    let missing = |what: &str| format!("{geometry}: no {what} (terrain_oceanwave.fxo translucent fetches it)");
    let colours = shader_lanes(o.colours.as_ref().context(missing("colour c0"))?);
    let streams = MeshData {
        normals: o.normals.clone().with_context(|| missing("normal n0"))?,
        tangents: o.tangents.clone().with_context(|| missing("tangent g0"))?,
        uvs: o.uv0.clone().with_context(|| missing("uv t0"))?,
        positions: o.positions,
        indices: o.indices,
    };
    let images = TEXTURES
        .iter()
        .map(|p| {
            let rel = material.textures.get(*p).with_context(|| format!("{}: no {p}", material.name))?;
            let (image, recipe) = super::super::load_texture(root, rel, l)?;
            Ok(crate::render::uploads::LevelImage::built(image, recipe))
        })
        .collect::<Result<Vec<_>>>()?;
    let uniform = part_uniform(l, world, &material_params(material)?);
    Ok(WaveLoad { mesh: Arc::new(WaveMesh { streams, colours }), images, uniform })
}

fn material_params(m: &Material) -> Result<[Vec4; 3]> {
    let vector = |name: &str| -> Result<[f32; 4]> {
        match m.vectors.get(name) {
            Some(v) => Ok(std::array::from_fn(|i| v.get(i).copied().unwrap_or(0.0))),
            None => crate::render::fx_states::param_default(EFFECT, name),
        }
    };
    let float = |name: &str| -> Result<f32> {
        match m.floats.get(name) {
            Some(v) => Ok(*v),
            None => Ok(crate::render::fx_states::param_default(EFFECT, name)?[0]),
        }
    };
    let (speed, diffuse) = (vector("UVspeed")?, vector("diffuseTile")?);
    let (normal, specular) = (vector("normalTile")?, vector("specularTile")?);
    Ok([
        Vec4::new(speed[0], speed[1], diffuse[0], diffuse[1]),
        Vec4::new(normal[0], normal[1], specular[0], specular[1]),
        Vec4::new(float("specularIntensity")?, float("specularEccentricity")?, 0.0, 0.0),
    ])
}

fn part_uniform(l: &GameLighting, world: Mat4, [uv, tiles, specular]: &[Vec4; 3]) -> WavePartUniform {
    let p = super::part_uniform(l, world);
    WavePartUniform {
        world,
        light: p.light,
        scattering: ScatteringUniform {
            beta_r: p.beta_r,
            beta_dash_r: p.beta_dash_r,
            beta_m: p.beta_m,
            beta_dash_m: p.beta_dash_m,
            heights: p.heights,
            multipliers: p.multipliers,
            sun_dir: p.sun_dir,
            sun_colour: p.sun_colour,
        },
        uv: *uv,
        tiles: *tiles,
        specular: *specular,
    }
}

pub fn relit(l: &GameLighting, part: &WavePartUniform) -> WavePartUniform {
    part_uniform(l, part.world, &[part.uv, part.tiles, part.specular])
}

pub(crate) mod gpu {
    use std::collections::HashMap;
    use std::sync::Arc;

    use bevy::core_pipeline::core_3d::CORE_3D_DEPTH_FORMAT;
    use bevy::mesh::VertexBufferLayout;
    use bevy::prelude::*;
    use bevy::render::render_asset::RenderAssets;
    use bevy::render::render_resource::binding_types::{
        sampler, storage_buffer_read_only_sized, texture_2d, uniform_buffer,
    };
    use bevy::render::render_resource::*;
    use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue};
    use bevy::render::storage::GpuShaderBuffer;
    use bevy::render::texture::GpuImage;
    use bevy::render::view::ViewDepthStencilTexture;
    use bevy::shader::Shader;

    use super::{WaveMesh, WavePartUniform, WaveStates};
    use crate::render::anisotropy::SurfaceSampler;
    use crate::render::buffers::{QueuedUniform, filled_buffer};
    use crate::render::objects::material::{LDR_FRAME_FORMAT, LDR_TONEMAP_BUFFER};
    use crate::render::sky::SkySettings;
    use crate::render::sky::midground::MidgroundViewUniform;

    const SHADER: &str = "embedded://ssx_bevy/render/sky/midground/oceanwave.wesl";

    #[derive(Resource)]
    pub struct WavePipeline {
        layout: BindGroupLayoutDescriptor,
        shader: Handle<Shader>,
        sampler: SurfaceSampler,
    }

    impl SpecializedRenderPipeline for WavePipeline {
        type Key = WaveStates;

        fn specialize(&self, key: WaveStates) -> RenderPipelineDescriptor {
            let attribute = |format: VertexFormat, location: u32| VertexBufferLayout {
                array_stride: format.size(),
                step_mode: VertexStepMode::Vertex,
                attributes: vec![VertexAttribute { format, offset: 0, shader_location: location }],
            };
            RenderPipelineDescriptor {
                label: Some("ssx_midground_waves".into()),
                layout: vec![self.layout.clone()],
                vertex: VertexState {
                    shader: self.shader.clone(),
                    entry_point: Some("vertex".into()),
                    buffers: vec![
                        attribute(VertexFormat::Float32x3, 0),
                        attribute(VertexFormat::Float32x3, 1),
                        attribute(VertexFormat::Float32x3, 2),
                        attribute(VertexFormat::Float32x2, 3),
                        attribute(VertexFormat::Unorm8x4, 4),
                    ],
                    ..default()
                },
                primitive: PrimitiveState { cull_mode: key.cull, ..default() },
                depth_stencil: Some(DepthStencilState {
                    format: CORE_3D_DEPTH_FORMAT,
                    depth_write_enabled: Some(key.depth.1),
                    depth_compare: Some(key.depth.0),
                    stencil: StencilState::default(),
                    bias: DepthBiasState::default(),
                }),
                fragment: Some(FragmentState {
                    shader: self.shader.clone(),
                    entry_point: Some("fragment".into()),
                    targets: vec![Some(ColorTargetState {
                        format: LDR_FRAME_FORMAT,
                        blend: key.blend,
                        write_mask: key.writes,
                    })],
                    ..default()
                }),
                ..default()
            }
        }
    }

    pub fn init_pipeline(mut commands: Commands, device: Res<RenderDevice>, assets: Res<AssetServer>) {
        let float = TextureSampleType::Float { filterable: true };
        let layout = BindGroupLayoutDescriptor::new(
            "ssx_midground_waves",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::VERTEX_FRAGMENT,
                (
                    uniform_buffer::<MidgroundViewUniform>(false),
                    uniform_buffer::<WavePartUniform>(false),
                    texture_2d(float),
                    texture_2d(float),
                    texture_2d(float),
                    sampler(SamplerBindingType::Filtering),
                    storage_buffer_read_only_sized(false, None),
                ),
            ),
        );
        let sampler = match super::sampler_descriptor() {
            Ok(d) => SurfaceSampler::new(&device, "ssx_midground_waves", d),
            Err(e) => {
                warn!("ocean waves off: {e:#}");
                return;
            }
        };
        commands.insert_resource(WavePipeline { layout, shader: assets.load(SHADER), sampler });
    }

    #[derive(Resource, Default)]
    pub struct WaveBuffers {
        meshes: HashMap<usize, (Arc<WaveMesh>, MeshBuffers)>,
        parts: Vec<QueuedUniform<WavePartUniform>>,
    }

    struct MeshBuffers {
        streams: [Buffer; 5],
        indices: Buffer,
        count: u32,
    }

    #[derive(Component)]
    pub struct ViewWaves {
        draws: Vec<WaveDraw>,
        pipeline: CachedRenderPipelineId,
    }

    struct WaveDraw {
        bind_group: BindGroup,
        mesh: usize,
    }

    #[derive(bevy::ecs::system::SystemParam)]
    pub struct WaveParams<'w> {
        pipeline: Option<ResMut<'w, WavePipeline>>,
        pipelines: ResMut<'w, SpecializedRenderPipelines<WavePipeline>>,
        buffers: ResMut<'w, WaveBuffers>,
        shader_buffers: Res<'w, RenderAssets<GpuShaderBuffer>>,
    }

    impl WaveParams<'_> {
        pub fn keep(&mut self, settings: Option<&SkySettings>, device: &RenderDevice, queue: &RenderQueue) {
            let waves = settings.and_then(|s| s.midground.as_ref()).map_or(&[][..], |m| &m.waves);
            let buffers = &mut *self.buffers;
            buffers.meshes.retain(|k, _| waves.iter().any(|w| Arc::as_ptr(&w.mesh) as usize == *k));
            for w in waves {
                let key = Arc::as_ptr(&w.mesh) as usize;
                buffers.meshes.entry(key).or_insert_with(|| (w.mesh.clone(), upload(&w.mesh, device, queue)));
            }
            buffers.parts.resize_with(waves.len(), QueuedUniform::default);
            for (uniform, w) in buffers.parts.iter_mut().zip(waves) {
                uniform.write(device, queue, "ssx_midground_wave", &w.uniform);
            }
        }

        pub fn view(
            &mut self,
            settings: &super::super::MidgroundSettings,
            view_uniform: &QueuedUniform<MidgroundViewUniform>,
            images: &RenderAssets<GpuImage>,
            device: &RenderDevice,
            cache: &PipelineCache,
        ) -> Option<ViewWaves> {
            let (Some(pipeline), Some(states)) = (self.pipeline.as_mut(), settings.wave_states) else {
                return None;
            };
            let tonemap = self.shader_buffers.get(&LDR_TONEMAP_BUFFER)?;
            let layout = cache.get_bind_group_layout(&pipeline.layout);
            let sampler = pipeline.sampler.now(device);
            let mut draws = Vec::with_capacity(settings.waves.len());
            for (w, part) in settings.waves.iter().zip(&self.buffers.parts) {
                let tex: Option<Vec<&GpuImage>> = w.textures.iter().map(|h| images.get(h)).collect();
                let tex = tex?;
                let bind_group = device.create_bind_group(
                    "ssx_midground_waves",
                    &layout,
                    &BindGroupEntries::sequential((
                        view_uniform,
                        part,
                        &tex[0].texture_view,
                        &tex[1].texture_view,
                        &tex[2].texture_view,
                        &sampler,
                        tonemap.buffer.as_entire_binding(),
                    )),
                );
                draws.push(WaveDraw { bind_group, mesh: Arc::as_ptr(&w.mesh) as usize });
            }
            if draws.is_empty() {
                return None;
            }
            let pipeline = self.pipelines.specialize(cache, pipeline, states);
            Some(ViewWaves { draws, pipeline })
        }
    }

    fn upload(m: &WaveMesh, device: &RenderDevice, queue: &RenderQueue) -> MeshBuffers {
        let vertex =
            |label: &'static str, bytes: &[u8]| filled_buffer(device, queue, label, bytes, BufferUsages::VERTEX);
        let floats = |v: &[f32]| -> Vec<u8> { v.iter().flat_map(|f| f.to_le_bytes()).collect() };
        let s = &m.streams;
        let streams = [
            vertex("ssx_midground_wave_positions", &floats(s.positions.as_flattened())),
            vertex("ssx_midground_wave_normals", &floats(s.normals.as_flattened())),
            vertex("ssx_midground_wave_tangents", &floats(s.tangents.as_flattened())),
            vertex("ssx_midground_wave_uvs", &floats(s.uvs.as_flattened())),
            vertex("ssx_midground_wave_colours", m.colours.as_flattened()),
        ];
        let index_bytes: Vec<u8> = s.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let indices = filled_buffer(device, queue, "ssx_midground_wave_indices", &index_bytes, BufferUsages::INDEX);
        MeshBuffers { streams, indices, count: s.indices.len() as u32 }
    }

    pub fn draw(
        ctx: &mut RenderContext,
        waves: &ViewWaves,
        buffers: &WaveBuffers,
        cache: &PipelineCache,
        frame: &TextureView,
        depth: &ViewDepthStencilTexture,
    ) -> bool {
        let Some(pipeline) = cache.get_render_pipeline(waves.pipeline) else { return false };
        let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
            label: Some("ssx_midground_waves"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: frame,
                depth_slice: None,
                resolve_target: None,
                ops: Operations { load: LoadOp::Load, store: StoreOp::Store },
            })],
            depth_stencil_attachment: Some(depth.get_attachment(StoreOp::Store)),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_render_pipeline(pipeline);
        for d in &waves.draws {
            let Some((_, b)) = buffers.meshes.get(&d.mesh) else { continue };
            pass.set_bind_group(0, &d.bind_group, &[]);
            for (slot, stream) in b.streams.iter().enumerate() {
                pass.set_vertex_buffer(slot, stream.slice(..));
            }
            pass.set_index_buffer(b.indices.slice(..), IndexFormat::Uint32);
            pass.draw_indexed(0..b.count, 0, 0..1);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_shader_lanes_are_the_bytes_reversed() {
        assert_eq!(super::shader_lanes(&[[64, 255, 255, 255], [1, 2, 3, 4]]), vec![[255, 255, 255, 64], [4, 3, 2, 1]]);
    }
}
