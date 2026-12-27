use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use bevy::core_pipeline::upscaling::upscaling;
use bevy::core_pipeline::{Core3d, Core3dSystems};
use bevy::pbr::{PreparedMaterial, RenderMaterialInstances, SpecializedMaterialPipelineCache};
use bevy::prelude::*;
use bevy::render::erased_render_asset::ErasedRenderAssets;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::gpu_readback::Readback;
use bevy::render::mesh::RenderMesh;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{texture_2d, uniform_buffer_sized};
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::sync_world::MainEntity;
use bevy::render::texture::GpuImage;
use bevy::render::view::{ExtractedView, RenderVisibleEntities, ViewTarget};
use bevy::render::{Render, RenderApp, RenderSystems};
use bevy::shader::Shader;

use super::light::ViewTone;
use ssx_bevy_core::model_view::ModelViewCamera;

#[derive(Component, Clone, Debug, Default, ExtractComponent)]
#[extract_app(RenderApp)]
pub(super) struct ViewParts {
    pub meshes: Vec<AssetId<Mesh>>,
    pub images: Vec<AssetId<Image>>,
    pub serial: u64,
    pub hooks_pending: bool,
}

#[derive(Component, Clone, Debug, ExtractComponent)]
#[extract_app(RenderApp)]
pub(super) struct ReadbackOf {
    pub camera: Entity,
    pub serial: u64,
}

#[derive(Resource, Clone, Default)]
pub(super) struct ReadyBoard {
    views: Arc<Mutex<HashMap<Entity, u64>>>,
    copies: Arc<Mutex<HashMap<Entity, bool>>>,
}

impl ReadyBoard {
    pub fn ready(&self, camera: Entity, serial: u64) -> bool {
        self.views.lock().unwrap_or_else(PoisonError::into_inner).get(&camera) == Some(&serial)
    }

    pub fn copied(&self, readback: Entity) -> Option<bool> {
        self.copies.lock().unwrap_or_else(PoisonError::into_inner).remove(&readback)
    }
}

#[derive(Resource)]
struct ResolveShader(Handle<Shader>);

#[derive(Resource, Default)]
struct ResolveGpu {
    layout: Option<BindGroupLayoutDescriptor>,
    pipelines: HashMap<TextureFormat, CachedRenderPipelineId>,
    uniforms: HashMap<Entity, Buffer>,
}

pub fn added_shaders() -> [Shader; 1] {
    [Shader::from_wgsl(include_str!("view_resolve.wgsl"), "model_view/view_resolve.wgsl")]
}

pub(super) fn register(app: &mut App) {
    let [view_resolve] = added_shaders();
    let shader = app.world_mut().resource_mut::<Assets<Shader>>().add(view_resolve);
    let board = ReadyBoard::default();
    app.insert_resource(board.clone()).add_plugins((
        ExtractComponentPlugin::<ModelViewCamera>::default(),
        ExtractComponentPlugin::<ViewTone>::default(),
        ExtractComponentPlugin::<ViewParts>::default(),
        ExtractComponentPlugin::<ReadbackOf>::default(),
    ));
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
    render_app
        .insert_resource(board)
        .insert_resource(ResolveShader(shader))
        .init_resource::<ResolveGpu>()
        .add_systems(Render, prepare.in_set(RenderSystems::PrepareResources))
        .add_systems(Render, check_ready.in_set(RenderSystems::PhaseSort))
        .add_systems(Core3d, resolve.in_set(Core3dSystems::PostProcess).before(upscaling));
}

fn prepare(
    views: Query<(Entity, &ViewTarget, &ViewTone), With<ModelViewCamera>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    cache: Res<PipelineCache>,
    shader: Res<ResolveShader>,
    mut gpu: ResMut<ResolveGpu>,
) {
    let gpu = &mut *gpu;
    gpu.uniforms.retain(|e, _| views.contains(*e));
    for (entity, target, tone) in &views {
        let layout = gpu.layout.get_or_insert_with(|| {
            BindGroupLayoutDescriptor::new(
                "ssx_model_view_resolve",
                &BindGroupLayoutEntries::sequential(
                    ShaderStages::FRAGMENT,
                    (uniform_buffer_sized(false, None), texture_2d(TextureSampleType::Float { filterable: false })),
                ),
            )
        });
        let format = target.main_texture_format();
        gpu.pipelines.entry(format).or_insert_with(|| {
            cache.queue_render_pipeline(RenderPipelineDescriptor {
                label: Some("ssx_model_view_resolve".into()),
                layout: vec![layout.clone()],
                vertex: VertexState { shader: shader.0.clone(), entry_point: Some("vs_full".into()), ..default() },
                fragment: Some(FragmentState {
                    shader: shader.0.clone(),
                    entry_point: Some("fs_resolve".into()),
                    targets: vec![Some(ColorTargetState { format, blend: None, write_mask: ColorWrites::ALL })],
                    ..default()
                }),
                ..default()
            })
        });
        let bytes: Vec<u8> = [tone.hable_a, tone.hable_b, tone.exposure]
            .iter()
            .flat_map(|v| v.to_array())
            .flat_map(f32::to_le_bytes)
            .collect();
        let buffer = gpu.uniforms.entry(entity).or_insert_with(|| {
            device.create_buffer(&BufferDescriptor {
                label: Some("ssx_model_view_tone"),
                size: bytes.len() as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        queue.write_buffer(buffer, 0, &bytes);
    }
}

fn check_ready(
    views: Query<(&MainEntity, &ViewParts, &ExtractedView, Option<&RenderVisibleEntities>), With<ModelViewCamera>>,
    readbacks: Query<(&MainEntity, &ReadbackOf, Has<Readback>)>,
    meshes: Res<RenderAssets<RenderMesh>>,
    images: Res<RenderAssets<GpuImage>>,
    cache: Res<PipelineCache>,
    drawn: DrawnParts,
    board: Res<ReadyBoard>,
) {
    let mut b = board.views.lock().unwrap_or_else(PoisonError::into_inner);
    b.clear();
    let idle = cache.waiting_pipelines().next().is_none() && !ssx_bevy_render::hooks::runtime::composing();
    for (main, parts, view, visible) in &views {
        let up = !parts.meshes.is_empty()
            && parts.meshes.iter().all(|m| meshes.get(*m).is_some())
            && parts.images.iter().all(|i| images.get(*i).is_some());
        if idle && up && !parts.hooks_pending && visible.is_some_and(|v| drawn.all(view, v, &cache)) {
            b.insert(main.id(), parts.serial);
        }
    }
    let mut copies = board.copies.lock().unwrap_or_else(PoisonError::into_inner);
    copies.retain(|e, _| readbacks.iter().any(|(m, ..)| m.id() == *e));
    for (main, of, copying) in &readbacks {
        if copying {
            copies.entry(main.id()).or_insert_with(|| b.get(&of.camera) == Some(&of.serial));
        }
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct DrawnParts<'w> {
    pipelines: Res<'w, SpecializedMaterialPipelineCache>,
    instances: Res<'w, RenderMaterialInstances>,
    materials: Res<'w, ErasedRenderAssets<PreparedMaterial>>,
}

impl DrawnParts<'_> {
    fn all(&self, view: &ExtractedView, visible: &RenderVisibleEntities, cache: &PipelineCache) -> bool {
        let Some(seen) = visible.get::<Mesh3d>() else { return true };
        let pipelines = self.pipelines.get(&view.retained_view_entity);
        seen.iter_visible().all(|(_, entity)| {
            let material =
                self.instances.instances.get(entity).is_some_and(|i| self.materials.get(i.asset_id).is_some());
            let pipeline =
                pipelines.and_then(|p| p.get(entity)).is_some_and(|id| cache.get_render_pipeline(*id).is_some());
            material && pipeline
        })
    }
}

fn resolve(
    view: ViewQuery<(Entity, &ViewTarget), With<ModelViewCamera>>,
    gpu: Res<ResolveGpu>,
    cache: Res<PipelineCache>,
    mut ctx: RenderContext,
) {
    let (entity, target) = view.into_inner();
    let (Some(layout), Some(uniform)) = (gpu.layout.as_ref(), gpu.uniforms.get(&entity)) else { return };
    let pipeline = gpu.pipelines.get(&target.main_texture_format()).and_then(|id| cache.get_render_pipeline(*id));
    let Some(pipeline) = pipeline.cloned() else { return };
    let device = ctx.render_device().clone();
    let post = target.post_process_write();
    let group = device.create_bind_group(
        "ssx_model_view_resolve",
        &cache.get_bind_group_layout(layout),
        &BindGroupEntries::sequential((uniform.as_entire_binding(), post.source)),
    );
    let mut pass = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
        label: Some("ssx_model_view_resolve"),
        color_attachments: &[Some(RenderPassColorAttachment {
            view: post.destination,
            depth_slice: None,
            resolve_target: None,
            ops: Operations { load: LoadOp::Clear(default()), store: StoreOp::Store },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(&pipeline);
    pass.set_bind_group(0, &group, &[]);
    pass.draw(0..3, 0..1);
}
