use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use bevy::prelude::{Assets, Handle, Image, Mat4, Quat, Vec3, Vec4};
use bevy::render::render_resource::{CompareFunction, Face, ShaderType};

use ssx_assets::content::resolve::MaterialUse;
use ssx_content::material::{Family, TextureRef};
use ssx_content::shader::HookFamily;

use crate::render::hooks::runtime::{self, HookRequest};
use crate::render::lighting::GameLighting;
use crate::render::lighting::game::GameLightUniform;

pub mod waves;

pub const VIEW_SCALE: f32 = 25.0;

pub const EFFECT: &str = ssx_assets::texture_slots::MIDGROUND_EFFECT;
pub const TECHNIQUE: &str = "forward";

pub use ssx_assets::texture_slots::MIDGROUND_TEXTURES as TEXTURES;

#[derive(Debug, Default)]
pub struct MeshData {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub tangents: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct MidgroundPartUniform {
    pub world: Mat4,
    pub light: GameLightUniform,
    pub beta_r: Vec4,
    pub beta_dash_r: Vec4,
    pub beta_m: Vec4,
    pub beta_dash_m: Vec4,
    pub heights: Vec4,
    pub multipliers: Vec4,
    pub sun_dir: Vec4,
    pub sun_colour: Vec4,
    pub tiles: Vec4,
    pub ao_tile: Vec4,
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct MidgroundViewUniform {
    pub view_from_world: Mat4,
    pub clip_from_view: Mat4,
    pub camera: Vec4,
    pub clock: Vec4,
}

pub struct PartLoad {
    pub mesh: Arc<MeshData>,
    pub images: Vec<crate::render::uploads::LevelImage>,
    pub uniform: MidgroundPartUniform,
    pub hook: Option<(u64, String)>,
}

pub struct MidgroundLoad {
    pub parts: Vec<PartLoad>,
    pub cull: Option<Face>,
    pub depth: (CompareFunction, bool),
    pub waves: Vec<waves::WaveLoad>,
    pub wave_states: Option<waves::WaveStates>,
    pub status: String,
}

#[derive(Clone)]
pub struct MidgroundSettings {
    pub parts: Vec<PartSettings>,
    pub cull: Option<Face>,
    pub depth: (CompareFunction, bool),
    pub waves: Vec<waves::WaveSettings>,
    pub wave_states: Option<waves::WaveStates>,
}

#[derive(Clone)]
pub struct PartSettings {
    pub mesh: Arc<MeshData>,
    pub textures: Vec<Handle<Image>>,
    pub uniform: MidgroundPartUniform,
    pub hook: Option<(u64, String)>,
}

impl MidgroundLoad {
    pub fn queue_images(&mut self, uploads: &mut crate::render::uploads::LevelUploads, images: &mut Assets<Image>) {
        for i in self.parts.iter_mut().flat_map(|p| &mut p.images) {
            i.queue(uploads, images);
        }
        for i in self.waves.iter_mut().flat_map(|w| &mut w.images) {
            i.queue(uploads, images);
        }
    }

    pub fn into_settings(self, images: &mut Assets<Image>) -> MidgroundSettings {
        let parts = self
            .parts
            .into_iter()
            .map(|p| PartSettings {
                mesh: p.mesh,
                textures: p.images.into_iter().map(|i| i.into_handle(images)).collect(),
                uniform: p.uniform,
                hook: p.hook,
            })
            .collect();
        let waves = self
            .waves
            .into_iter()
            .map(|w| waves::WaveSettings {
                mesh: w.mesh,
                textures: w.images.into_iter().map(|i| i.into_handle(images)).collect(),
                uniform: w.uniform,
            })
            .collect();
        MidgroundSettings { parts, cull: self.cull, depth: self.depth, waves, wave_states: self.wave_states }
    }
}

pub fn load(l: &GameLighting, root: &Path) -> Result<Option<MidgroundLoad>> {
    let Some(track) = l.midground.as_deref() else { return Ok(None) };
    let Some(mg) = ssx_assets::track_objects::load_track_midground(root, track)? else { return Ok(None) };
    let world = Mat4::from_scale_rotation_translation(
        Vec3::from_array(mg.scale),
        Quat::from_array(mg.rotation),
        Vec3::from_array(mg.position),
    );
    let lod0 = mg.object.lods.first().map(Vec::as_slice).unwrap_or_default();
    let content = ssx_assets::content::GameContent::of(root);
    let mut parts = Vec::new();
    let mut wave_parts = Vec::new();
    let mut skipped = Vec::new();
    let mut packaged = Vec::new();
    let mut unhooked = Vec::new();
    for m in lod0 {
        let effect = m.material.effect.as_deref().unwrap_or("-");
        let technique = m.material.technique.as_deref().unwrap_or("-");
        if effect == waves::EFFECT && technique == waves::TECHNIQUE {
            match waves::load(root, l, world, &m.geometry, &m.material) {
                Ok(w) => wave_parts.push((m.material.name.clone(), w)),
                Err(e) => skipped.push(format!("{} ({e:#})", m.material.name)),
            }
            continue;
        }
        if effect != EFFECT {
            skipped.push(format!("{} ({effect} {technique}: no pass of the mid-ground draws it)", m.material.name));
            continue;
        }
        let o = static_mesh(root, &m.geometry)?;
        let n = o.positions.len();
        let mesh = MeshData {
            normals: o.normals.clone().unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; n]),
            tangents: o.tangents.clone().unwrap_or_else(|| vec![[1.0, 0.0, 0.0]; n]),
            uvs: o.uv0.clone().unwrap_or_else(|| vec![[0.0, 0.0]; n]),
            positions: o.positions,
            indices: o.indices,
        };
        let over = content.material_override_for(&m.material, MaterialUse::Midground);
        let (images, vectors, floats) = match &over {
            Some(def) => {
                let images = TEXTURES
                    .iter()
                    .map(|p| match def.textures.get(*p) {
                        Some(TextureRef::Id(id)) => super::load_texture_id(root, id, l),
                        Some(TextureRef::Path(rel)) => super::load_texture(root, rel, l),
                        Some(other) => anyhow::bail!("{}: {p} is {other:?}, not a texture id", def.name),
                        None => anyhow::bail!("{}: no {p}", def.name),
                    })
                    .collect::<Result<Vec<_>>>()?;
                (images, &def.vectors, &def.floats)
            }
            None => {
                let images = TEXTURES
                    .iter()
                    .map(|p| {
                        let rel =
                            m.material.textures.get(*p).with_context(|| format!("{}: no {p}", m.material.name))?;
                        super::load_texture(root, rel, l)
                    })
                    .collect::<Result<Vec<_>>>()?;
                (images, &m.material.vectors, &m.material.floats)
            }
        };
        let hook = match &over {
            Some(def) => {
                packaged.push(def.name.clone());
                let request = |file: &str, text| HookRequest::own(HookFamily::Midground, file, text, hook_sets());
                match runtime::material_hook(def, Family::Midground, "the mid-ground's materials", request) {
                    Ok(h) => h.map(|h| (h, format!("midground:{}", m.material.name))),
                    Err(why) => {
                        unhooked.push(why);
                        None
                    }
                }
            }
            None => None,
        };
        let mv = |name: &str, i: usize| vectors.get(name).and_then(|v| v.get(i).copied()).unwrap_or(0.0);
        let mut uniform = part_uniform(l, world);
        uniform.tiles = Vec4::new(
            mv("baseChannelTile", 0),
            mv("redChannelTile", 0),
            mv("greenChannelTile", 0),
            floats.get("snowBias").copied().unwrap_or(0.0),
        );
        uniform.ao_tile = Vec4::new(mv("aoTile", 0), mv("aoTile", 1), 0.0, 0.0);
        let images = images.into_iter().map(|(i, r)| crate::render::uploads::LevelImage::built(i, r)).collect();
        parts.push(PartLoad { mesh: Arc::new(mesh), images, uniform, hook });
    }
    let cull = crate::render::fx_states::cull(EFFECT, TECHNIQUE)?;
    let depth = crate::render::fx_states::depth_test(EFFECT, TECHNIQUE)?;
    let wave_states = if wave_parts.is_empty() { None } else { Some(waves::WaveStates::load()?) };
    let triangles: usize = parts.iter().map(|p| p.mesh.indices.len() / 3).sum();
    let wave_status = if wave_parts.is_empty() {
        String::new()
    } else {
        let names: Vec<String> = wave_parts
            .iter()
            .map(|(name, w)| format!("{name} ({} triangles)", w.mesh.streams.indices.len() / 3))
            .collect();
        format!("; waves: {}, terrain_oceanwave.fxo translucent (into the 8-bit frame)", names.join(", "))
    };
    let waves = wave_parts.into_iter().map(|(_, w)| w).collect();
    let status = format!(
        "mid-ground: {} ({} part(s), {triangles} triangles) at {:?} rot {:?} scale {:?}, terrain_midground.fxo forward \
         (aerial perspective per vertex, gViewScale {VIEW_SCALE}){wave_status}{}{}{}",
        mg.object.name,
        parts.len(),
        mg.position,
        mg.rotation,
        mg.scale,
        if packaged.is_empty() { String::new() } else { format!("; packages' materials: {}", packaged.join(", ")) },
        if unhooked.is_empty() { String::new() } else { format!("; {}", unhooked.join("; ")) },
        if skipped.is_empty() { String::new() } else { format!("; not drawn: {}", skipped.join(", ")) },
    );
    Ok(Some(MidgroundLoad { parts, cull, depth, waves, wave_states, status }))
}

pub const HOOK_ENTRY: &str = "render/sky/midground/midground.wesl";

fn hook_sets() -> Vec<(&'static str, Vec<bevy::shader::ShaderDefVal>)> {
    vec![(HOOK_ENTRY, Vec::new())]
}

fn part_uniform(l: &GameLighting, world: Mat4) -> MidgroundPartUniform {
    let [beta_r, beta_dash_r, beta_m, beta_dash_m] = super::scattering(l);
    let glm = l.f("globalLightingMult");
    MidgroundPartUniform {
        world,
        light: GameLightUniform::from_preset(l),
        beta_r: beta_r.extend(super::henyey_greenstein(l)),
        beta_dash_r: beta_dash_r.extend(l.f("atmosPlanetRadius")),
        beta_m: beta_m.extend(glm),
        beta_dash_m: beta_dash_m.extend(VIEW_SCALE),
        heights: Vec4::new(
            super::recip(l.f("atmosRayleighHeightFalloff")),
            l.f("atmosRayleighHeightOffset"),
            super::recip(l.f("atmosMieHeightFalloff")),
            l.f("atmosMieHeightOffset"),
        ),
        multipliers: Vec4::new(
            l.f("atmosExtinctionMultiplier"),
            l.f("atmosInScatteringMultiplier"),
            super::recip(glm),
            0.0,
        ),
        sun_dir: l.v("dirLight_Direction").truncate().extend(0.0),
        sun_colour: l.v("dirLight_Colour"),
        tiles: Vec4::ZERO,
        ao_tile: Vec4::ZERO,
    }
}

pub fn relit(l: &GameLighting, part: &MidgroundPartUniform) -> MidgroundPartUniform {
    MidgroundPartUniform { tiles: part.tiles, ao_tile: part.ao_tile, ..part_uniform(l, part.world) }
}

pub(crate) mod gpu {
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use bevy::core_pipeline::FullscreenShader;
    use bevy::core_pipeline::core_3d::CORE_3D_DEPTH_FORMAT;
    use bevy::mesh::VertexBufferLayout;
    use bevy::prelude::*;
    use bevy::render::render_asset::RenderAssets;
    use bevy::render::render_resource::binding_types::{sampler, texture_2d, texture_depth_2d, uniform_buffer};
    use bevy::render::render_resource::*;
    use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue};
    use bevy::render::texture::{CachedTexture, GpuImage, TextureCache};
    use bevy::render::view::{ExtractedView, Msaa, ViewDepthStencilTexture, ViewTarget};
    use bevy::shader::{Shader, ShaderDefVal};

    use super::super::SkySettings;
    use super::{EFFECT, MeshData, MidgroundPartUniform, MidgroundViewUniform, TECHNIQUE};
    use crate::render::anisotropy::SurfaceSampler;
    use crate::render::buffers::{QueuedUniform, filled_buffer};
    use crate::ride::sim_clock::GameTime;

    const SHADER: &str = "embedded://ssx_bevy/render/sky/midground/midground.wesl";
    const SCENE_DEPTH_SHADER: &str = "embedded://ssx_bevy/render/sky/midground/scene_depth.wesl";

    #[derive(Resource)]
    pub struct MidgroundPipeline {
        layout: BindGroupLayoutDescriptor,
        shader: Handle<Shader>,
        sampler: SurfaceSampler,
    }

    #[derive(Clone, PartialEq, Eq, Hash)]
    pub struct MidgroundKey {
        format: TextureFormat,
        depth_only: bool,
        cull: Option<Face>,
        compare: CompareFunction,
        write: bool,
        hook: Option<(Handle<Shader>, Vec<ShaderDefVal>)>,
    }

    impl SpecializedRenderPipeline for MidgroundPipeline {
        type Key = MidgroundKey;

        fn specialize(&self, key: MidgroundKey) -> RenderPipelineDescriptor {
            let attribute = |format: VertexFormat, location: u32| VertexBufferLayout {
                array_stride: format.size(),
                step_mode: VertexStepMode::Vertex,
                attributes: vec![VertexAttribute { format, offset: 0, shader_location: location }],
            };
            let (shader, shader_defs) = match &key.hook {
                Some((variant, defs)) => (variant.clone(), defs.clone()),
                None => (self.shader.clone(), Vec::new()),
            };
            RenderPipelineDescriptor {
                label: Some("ssx_midground".into()),
                layout: vec![self.layout.clone()],
                vertex: VertexState {
                    shader: shader.clone(),
                    shader_defs: shader_defs.clone(),
                    entry_point: Some("vertex".into()),
                    buffers: vec![
                        attribute(VertexFormat::Float32x3, 0),
                        attribute(VertexFormat::Float32x3, 1),
                        attribute(VertexFormat::Float32x3, 2),
                        attribute(VertexFormat::Float32x2, 3),
                    ],
                    ..default()
                },
                primitive: PrimitiveState { cull_mode: key.cull, ..default() },
                depth_stencil: Some(DepthStencilState {
                    format: TextureFormat::Depth32Float,
                    depth_write_enabled: Some(key.write && key.depth_only),
                    depth_compare: Some(if key.write && !key.depth_only {
                        CompareFunction::Equal
                    } else {
                        key.compare
                    }),
                    stencil: StencilState::default(),
                    bias: DepthBiasState::default(),
                }),
                fragment: Some(if key.depth_only {
                    FragmentState {
                        shader,
                        shader_defs,
                        entry_point: Some("depth_fragment".into()),
                        targets: Vec::new(),
                        ..default()
                    }
                } else {
                    FragmentState {
                        shader,
                        shader_defs,
                        entry_point: Some("fragment".into()),
                        targets: vec![Some(ColorTargetState {
                            format: key.format,
                            blend: None,
                            write_mask: ColorWrites::ALL,
                        })],
                        ..default()
                    }
                }),
                ..default()
            }
        }
    }

    pub fn init_pipeline(mut commands: Commands, device: Res<RenderDevice>, assets: Res<AssetServer>) {
        let float = TextureSampleType::Float { filterable: true };
        let layout = BindGroupLayoutDescriptor::new(
            "ssx_midground",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::VERTEX_FRAGMENT,
                (
                    uniform_buffer::<MidgroundViewUniform>(false),
                    uniform_buffer::<MidgroundPartUniform>(false),
                    texture_2d(float),
                    texture_2d(float),
                    texture_2d(float),
                    texture_2d(float),
                    texture_2d(float),
                    texture_2d(float),
                    sampler(SamplerBindingType::Filtering),
                    texture_depth_2d(),
                ),
            ),
        );
        let states = crate::render::fx_states::sampler(EFFECT, TECHNIQUE, "baseChannelTextureSampler")
            .and_then(|s| s.descriptor());
        let sampler = match states {
            Ok(d) => SurfaceSampler::new(&device, "ssx_midground", d),
            Err(e) => {
                warn!("mid-ground off: {e:#}");
                return;
            }
        };
        commands.insert_resource(MidgroundPipeline { layout, shader: assets.load(SHADER), sampler });
    }

    #[derive(Resource)]
    pub struct SceneDepthPipelines {
        layout: BindGroupLayoutDescriptor,
        copy: CachedRenderPipelineId,
        clear: CachedRenderPipelineId,
    }

    pub fn init_scene_depth(
        mut commands: Commands,
        assets: Res<AssetServer>,
        fullscreen: Res<FullscreenShader>,
        cache: Res<PipelineCache>,
    ) {
        let layout = BindGroupLayoutDescriptor::new(
            "ssx_midground_scene_depth",
            &BindGroupLayoutEntries::single(ShaderStages::FRAGMENT, texture_depth_2d()),
        );
        let shader: Handle<Shader> = assets.load(SCENE_DEPTH_SHADER);
        let pipeline = |label: &'static str, entry: &'static str| {
            cache.queue_render_pipeline(RenderPipelineDescriptor {
                label: Some(label.into()),
                layout: vec![layout.clone()],
                vertex: fullscreen.to_vertex_state(),
                depth_stencil: Some(DepthStencilState {
                    format: CORE_3D_DEPTH_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(CompareFunction::Always),
                    stencil: StencilState::default(),
                    bias: DepthBiasState::default(),
                }),
                fragment: Some(FragmentState {
                    shader: shader.clone(),
                    entry_point: Some(entry.into()),
                    targets: Vec::new(),
                    ..default()
                }),
                ..default()
            })
        };
        let copy = pipeline("ssx_midground_depth_copy", "copy_depth");
        let clear = pipeline("ssx_midground_depth_clear", "clear_depth");
        commands.insert_resource(SceneDepthPipelines { layout, copy, clear });
    }

    struct MeshBuffers {
        streams: [Buffer; 4],
        pub(super) indices: Buffer,
        pub(super) count: u32,
    }

    // PORT(choice): the views' and the parts' uniforms live across frames (one buffer each, written when their bytes
    // change: `QueuedUniform`) instead of two buffers made, filled and freed every frame (Mount Eddie: 2 buffers, 2
    // staging buffers of wgpu's a frame). The pass reads the same values. GPU buffers are the port's renderer; the
    // console's mid-ground set its constants on the device.
    #[derive(Resource, Default)]
    pub struct MidgroundBuffers {
        meshes: HashMap<usize, (Arc<MeshData>, MeshBuffers)>,
        views: HashMap<Entity, QueuedUniform<MidgroundViewUniform>>,
        parts: Vec<QueuedUniform<MidgroundPartUniform>>,
    }

    #[derive(Component)]
    pub struct ViewMidground {
        depth: CachedTexture,
        draws: Vec<PartDraw>,
        scene_depth: Option<BindGroup>,
        depth_drawn: AtomicBool,
    }

    struct PartDraw {
        bind_group: BindGroup,
        mesh: usize,
        pipeline: CachedRenderPipelineId,
        prepass: Option<CachedRenderPipelineId>,
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        mut commands: Commands,
        settings: Option<Res<SkySettings>>,
        pipeline: Option<ResMut<MidgroundPipeline>>,
        mut pipelines: ResMut<SpecializedRenderPipelines<MidgroundPipeline>>,
        cache: Res<PipelineCache>,
        mut textures: ResMut<TextureCache>,
        mut buffers: ResMut<MidgroundBuffers>,
        images: Res<RenderAssets<GpuImage>>,
        device: Res<RenderDevice>,
        queue: Res<RenderQueue>,
        views: Query<
            (Entity, &ExtractedView, &ViewTarget, &ViewDepthStencilTexture, &Msaa),
            Without<crate::model_view::ModelViewCamera>,
        >,
        (time, game_time, depth_passes): (Res<Time>, Option<Res<GameTime>>, Option<Res<SceneDepthPipelines>>),
        mut waves: super::waves::gpu::WaveParams,
    ) {
        waves.keep(settings.as_deref(), &device, &queue);
        let mg = settings.as_ref().and_then(|s| s.midground.as_ref());
        let (Some(mg), Some(mut pipeline)) = (mg, pipeline) else {
            buffers.meshes.clear();
            buffers.views.clear();
            buffers.parts.clear();
            for (entity, ..) in &views {
                commands.entity(entity).remove::<(ViewMidground, super::waves::gpu::ViewWaves)>();
            }
            return;
        };
        buffers.meshes.retain(|k, _| mg.parts.iter().any(|p| Arc::as_ptr(&p.mesh) as usize == *k));
        for p in &mg.parts {
            let key = Arc::as_ptr(&p.mesh) as usize;
            buffers.meshes.entry(key).or_insert_with(|| {
                let m = &p.mesh;
                let vertex = |label: &'static str, floats: &[f32]| {
                    filled_buffer(&device, &queue, label, &float_bytes(floats), BufferUsages::VERTEX)
                };
                let streams = [
                    vertex("ssx_midground_positions", m.positions.as_flattened()),
                    vertex("ssx_midground_normals", m.normals.as_flattened()),
                    vertex("ssx_midground_tangents", m.tangents.as_flattened()),
                    vertex("ssx_midground_uvs", m.uvs.as_flattened()),
                ];
                let index_bytes: Vec<u8> = m.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
                let indices =
                    filled_buffer(&device, &queue, "ssx_midground_indices", &index_bytes, BufferUsages::INDEX);
                (p.mesh.clone(), MeshBuffers { streams, indices, count: m.indices.len() as u32 })
            });
        }
        buffers.views.retain(|e, _| views.contains(*e));
        buffers.parts.resize_with(mg.parts.len(), QueuedUniform::default);
        for (uniform, p) in buffers.parts.iter_mut().zip(&mg.parts) {
            uniform.write(&device, &queue, "ssx_midground_part", &p.uniform);
        }
        let MidgroundBuffers { views: view_uniforms, parts: part_uniforms, .. } = &mut *buffers;
        let layout = cache.get_bind_group_layout(&pipeline.layout);
        let sampler = pipeline.sampler.now(&device);
        for (entity, view, target, scene_depth, msaa) in &views {
            let sampled = scene_depth.attachment.depth_stencil_views().depth_only_view();
            let Some(scene_depth_view) = sampled.filter(|_| {
                msaa.samples() == 1 && scene_depth.texture().usage().contains(TextureUsages::TEXTURE_BINDING)
            }) else {
                commands.entity(entity).remove::<(ViewMidground, super::waves::gpu::ViewWaves)>();
                continue;
            };
            let size = target.main_texture().size();
            let depth = textures.get(
                &device,
                TextureDescriptor {
                    label: Some("ssx_midground_depth"),
                    size: Extent3d { width: size.width, height: size.height, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format: TextureFormat::Depth32Float,
                    usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
            );
            let view_uniform = view_uniforms.entry(entity).or_default();
            view_uniform.write(
                &device,
                &queue,
                "ssx_midground_view",
                &MidgroundViewUniform {
                    view_from_world: view.world_from_view.to_matrix().inverse(),
                    clip_from_view: view.clip_from_view,
                    camera: view.world_from_view.translation().extend(1.0),
                    clock: Vec4::new(
                        time.elapsed_secs_wrapped(),
                        game_time.as_ref().map_or(0.0, |g| g.seconds()),
                        0.0,
                        0.0,
                    ),
                },
            );
            let mut draws = Vec::new();
            for (p, part_uniform) in mg.parts.iter().zip(part_uniforms.iter()) {
                let tex: Option<Vec<&GpuImage>> = p.textures.iter().map(|h| images.get(h)).collect();
                let Some(tex) = tex else { continue };
                let bind_group = device.create_bind_group(
                    "ssx_midground",
                    &layout,
                    &BindGroupEntries::sequential((
                        &*view_uniform,
                        part_uniform,
                        &tex[0].texture_view,
                        &tex[1].texture_view,
                        &tex[2].texture_view,
                        &tex[3].texture_view,
                        &tex[4].texture_view,
                        &tex[5].texture_view,
                        &sampler,
                        scene_depth_view,
                    )),
                );
                let hook = crate::render::hooks::runtime::own_variant(p.hook.as_ref(), super::HOOK_ENTRY, &[]);
                let key = MidgroundKey {
                    format: view.target_format,
                    depth_only: false,
                    cull: mg.cull,
                    compare: mg.depth.0,
                    write: mg.depth.1,
                    hook,
                };
                let prepass = key
                    .write
                    .then(|| pipelines.specialize(&cache, &pipeline, MidgroundKey { depth_only: true, ..key.clone() }));
                let id = pipelines.specialize(&cache, &pipeline, key);
                let mesh = Arc::as_ptr(&p.mesh) as usize;
                draws.push(PartDraw { bind_group, mesh, pipeline: id, prepass });
            }
            match waves.view(mg, view_uniform, &images, &device, &cache) {
                Some(w) => commands.entity(entity).insert(w),
                None => commands.entity(entity).remove::<super::waves::gpu::ViewWaves>(),
            };
            let depth_bind = depth_passes.as_ref().map(|p| {
                device.create_bind_group(
                    "ssx_midground_scene_depth",
                    &cache.get_bind_group_layout(&p.layout),
                    &BindGroupEntries::single(&depth.default_view),
                )
            });
            commands.entity(entity).insert(ViewMidground {
                depth,
                draws,
                scene_depth: depth_bind,
                depth_drawn: AtomicBool::new(false),
            });
        }
    }

    fn float_bytes(v: &[f32]) -> Vec<u8> {
        v.iter().flat_map(|f| f.to_le_bytes()).collect()
    }

    pub fn record(
        ctx: &mut RenderContext,
        target: &ViewTarget,
        mg: &ViewMidground,
        buffers: &MidgroundBuffers,
        cache: &PipelineCache,
    ) {
        let mut ready = Vec::with_capacity(mg.draws.len());
        for d in &mg.draws {
            let Some(pipeline) = cache.get_render_pipeline(d.pipeline) else { return };
            let prepass = match d.prepass {
                Some(id) => match cache.get_render_pipeline(id) {
                    Some(p) => Some(p),
                    None => return,
                },
                None => None,
            };
            ready.push((d, pipeline, prepass));
        }
        if ready.is_empty() {
            return;
        }
        let depth_pass = ready.iter().any(|(_, _, p)| p.is_some());
        if depth_pass {
            let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
                label: Some("ssx_midground_depth"),
                color_attachments: &[],
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: &mg.depth.default_view,
                    depth_ops: Some(Operations { load: LoadOp::Clear(0.0), store: StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            for (d, _, prepass) in &ready {
                if let Some(prepass) = prepass {
                    draw_part(&mut pass, prepass, d, buffers);
                }
            }
            mg.depth_drawn.store(true, Ordering::Relaxed);
        }
        let color = [Some(target.get_color_attachment())];
        let load = if depth_pass { LoadOp::Load } else { LoadOp::Clear(0.0) };
        let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
            label: Some("ssx_midground"),
            color_attachments: &color,
            depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                view: &mg.depth.default_view,
                depth_ops: Some(Operations { load, store: StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        for (d, pipeline, _) in &ready {
            draw_part(&mut pass, pipeline, d, buffers);
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum SceneDepthPass {
        Copy,
        Clear,
    }

    // PORT(choice): the console's mountains (terrain_midground.fxo forward: ZFUNC GREATEREQUAL, ZWRITE, STENCILFUNC
    // EQUAL ref 4 mask 3, STENCILPASS REPLACE) write their depth (Pv / gViewScale) into the scene's DepthBuffer where
    // no geometry is and mark those pixels stencil 4; TranslucentPass_PreParticles (bins TerrainMidGroundTranslucent,
    // the waves, and InstancesTranslucent) tests against that depth, and ClearBackgroundDepth (hizmanip.fxo
    // clear_background_depth: ZFUNC ALWAYS, ZWRITE, STENCILFUNC EQUAL ref 4, its quad at the far plane) clears it
    // before the particles. Bevy's depth target (CORE_3D_DEPTH_FORMAT, Depth32Float) has no stencil aspect, so the
    // mountains draw into a depth buffer of their own whose depth-only pass discards where the scene has geometry: its
    // value (0 where they did not draw) is the stencil 4 and the depth at once. The post chain copies it into the
    // scene's depth after the tone map (`Copy`; the port draws nothing in between that tests depth there: the console's
    // bins after TerrainMidGround are Sky, STENCILFUNC EQUAL 0, and the front end's Globe) and writes the far plane (0)
    // there after the pre-particle translucents (`Clear`). The console had one D24S8 buffer, its stencil marking the
    // pixels.
    pub fn scene_depth(
        ctx: &mut RenderContext,
        pass: SceneDepthPass,
        mg: &ViewMidground,
        depth: &ViewDepthStencilTexture,
        pipelines: &SceneDepthPipelines,
        cache: &PipelineCache,
    ) -> bool {
        if !mg.depth_drawn.load(Ordering::Relaxed) {
            return false;
        }
        let id = match pass {
            SceneDepthPass::Copy => pipelines.copy,
            SceneDepthPass::Clear => pipelines.clear,
        };
        let (Some(pipeline), Some(bind_group)) = (cache.get_render_pipeline(id), mg.scene_depth.as_ref()) else {
            return false;
        };
        let mut render_pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
            label: Some(match pass {
                SceneDepthPass::Copy => "ssx_midground_depth_copy",
                SceneDepthPass::Clear => "ssx_midground_depth_clear",
            }),
            color_attachments: &[],
            depth_stencil_attachment: Some(depth.get_attachment(StoreOp::Store)),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        render_pass.set_render_pipeline(pipeline);
        render_pass.set_bind_group(0, bind_group, &[]);
        render_pass.draw(0..3, 0..1);
        true
    }

    fn draw_part<'a>(
        pass: &mut bevy::render::render_phase::TrackedRenderPass<'a>,
        pipeline: &'a RenderPipeline,
        d: &'a PartDraw,
        buffers: &'a MidgroundBuffers,
    ) {
        let Some((_, b)) = buffers.meshes.get(&d.mesh) else { return };
        pass.set_render_pipeline(pipeline);
        pass.set_bind_group(0, &d.bind_group, &[]);
        for (slot, stream) in b.streams.iter().enumerate() {
            pass.set_vertex_buffer(slot, stream.slice(..));
        }
        pass.set_index_buffer(b.indices.slice(..), IndexFormat::Uint32);
        pass.draw_indexed(0..b.count, 0, 0..1);
    }
}

pub(crate) fn static_mesh(root: &Path, geometry: &str) -> Result<ssx_assets::object_mesh::ObjectMesh> {
    let content = ssx_assets::content::GameContent::of(root);
    let rel = geometry.replace('\\', "/");
    let id = ssx_assets::content::models::model_id(&rel)
        .filter(|id| content.has(id))
        .with_context(|| format!("{rel} not found"))?;
    let found = content.model(&id, ssx_assets::content::resolve::ModelUse::Static)?;
    let (mesh, notes) = found.value.lod0_mesh().map_err(|e| anyhow::anyhow!("{id}: {e}"))?;
    for n in notes {
        bevy::log::warn!("{id} from {}: {n}", found.source);
    }
    Ok(mesh)
}
