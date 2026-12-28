use std::sync::Arc;

use bevy::core_pipeline::schedule::camera_driver;
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{storage_buffer_sized, texture_storage_2d, uniform_buffer};
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderContext, RenderDevice, RenderGraph, RenderQueue};
use bevy::render::texture::GpuImage;
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use bevy::shader::Shader;

use super::scene::{self, Finish, FrameTimes, Layout, Params, SUBFRAMES};
use super::{IntroPicture, PictureFrame, Status};
use ssx_bevy_render::buffers::{QueuedUniform, filled_buffer};

const ENTRIES: [&str; 10] =
    ["relief", "weather", "create_ice", "particles", "spans", "scene", "downsample", "blur_h", "blur_v", "finish"];
const RELIEF: usize = 0;
const WEATHER: usize = 1;
const ICE: usize = 2;
const PARTICLES: usize = 3;
const SPANS: usize = 4;
const SCENE: usize = 5;
const DOWNSAMPLE: usize = 6;
const BLUR_H: usize = 7;
const BLUR_V: usize = 8;
const FINISH: usize = 9;

#[derive(Resource)]
struct IntroShader(Handle<Shader>);

#[derive(Resource)]
struct Pipelines {
    uniforms: BindGroupLayoutDescriptor,
    buffers: BindGroupLayoutDescriptor,
    ids: [CachedComputePipelineId; 10],
}

#[derive(Resource, Default)]
struct Gpu {
    sized: Option<Sized>,
    params: [QueuedUniform<Params>; SUBFRAMES],
    finish: QueuedUniform<Finish>,
    frame: Option<Work>,
    status: Option<Arc<Status>>,
}

struct Sized {
    layout: Layout,
    image: AssetId<Image>,
    texture: TextureId,
    powder: Buffer,
    inputs: Buffer,
    buffers: BindGroup,
    weights: [Vec4; 21],
    atlases: bool,
}

struct Work {
    uniforms: Vec<BindGroup>,
    buffers: BindGroup,
    powder: Buffer,
    atlases: bool,
    size: UVec2,
    atlas: UVec2,
    plume: UVec2,
    low: UVec2,
    t: f64,
}

pub(super) fn build(app: &mut App, shader: Handle<Shader>) {
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .insert_resource(IntroShader(shader))
        .init_resource::<Gpu>()
        .add_systems(RenderStartup, init)
        .add_systems(Render, prepare.in_set(RenderSystems::PrepareBindGroups))
        .add_systems(RenderGraph, draw.before(camera_driver));
}

fn init(mut commands: Commands, shader: Res<IntroShader>, cache: Res<PipelineCache>) {
    let uniforms = BindGroupLayoutDescriptor::new(
        "intro_uniforms",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (uniform_buffer::<Params>(false), uniform_buffer::<Finish>(false)),
        ),
    );
    let storage = || storage_buffer_sized(false, None);
    let buffers = BindGroupLayoutDescriptor::new(
        "intro_buffers",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                storage(),
                storage(),
                storage(),
                storage(),
                storage(),
                storage(),
                storage(),
                storage(),
                texture_storage_2d(TextureFormat::Rgba8Unorm, StorageTextureAccess::WriteOnly),
            ),
        ),
    );
    let ids = ENTRIES.map(|entry| {
        cache.queue_compute_pipeline(ComputePipelineDescriptor {
            label: Some(format!("intro_{entry}").into()),
            layout: vec![uniforms.clone(), buffers.clone()],
            shader: shader.0.clone(),
            entry_point: Some(entry.into()),
            ..default()
        })
    });
    commands.insert_resource(Pipelines { uniforms, buffers, ids });
}

fn pipelines_ready(cache: &PipelineCache, pipelines: &Pipelines) -> Result<bool, String> {
    let mut ready = true;
    for (id, entry) in pipelines.ids.iter().zip(ENTRIES) {
        match cache.get_compute_pipeline_state(*id) {
            CachedPipelineState::Ok(_) => {}
            CachedPipelineState::Err(e) => return Err(format!("its pass `{entry}` did not build: {e}")),
            _ => ready = false,
        }
    }
    Ok(ready)
}

fn prepare(
    picture: Option<Res<IntroPicture>>,
    pipelines: Res<Pipelines>,
    cache: Res<PipelineCache>,
    images: Res<RenderAssets<GpuImage>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut gpu: ResMut<Gpu>,
) {
    let Gpu { sized, params, finish, frame, status } = &mut *gpu;
    *frame = None;
    let Some(picture) = picture else { return };
    *status = Some(picture.status.clone());
    let Some(request) = picture.frame.as_ref() else { return };
    match pipelines_ready(&cache, &pipelines) {
        Ok(true) => {}
        Ok(false) => return,
        Err(why) => {
            picture.status.fail(why);
            return;
        }
    }
    let Some(image) = images.get(&request.image) else { return };
    let current = sized.as_ref().is_some_and(|s| {
        s.layout.framing.size == request.size && s.image == request.image.id() && s.texture == image.texture.id()
    });
    if !current {
        match make_sized(&device, &queue, &cache, &pipelines, image, request) {
            Ok(s) => *sized = Some(s),
            Err(why) => {
                *sized = None;
                picture.status.fail(why);
                return;
            }
        }
    }
    let Some(s) = sized.as_mut() else { return };
    let times = FrameTimes::at(request.t, request.exact);
    let subs = times.subs.len();
    let mut edges = Vec::with_capacity(subs * s.layout.edges as usize);
    for (k, &t) in times.subs.iter().enumerate() {
        let p = s.layout.params(scene::hold(t), t, k as u32, subs as u32, &mut edges);
        params[k].write(&device, &queue, "intro_params", &p);
    }
    let bytes: Vec<u8> = edges.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
    queue.write_buffer(&s.inputs, 16 * u64::from(s.layout.edges_at), &bytes);
    finish.write(&device, &queue, "intro_finish", &times.finish(&s.layout.framing, request.fade, s.weights));
    let layout = cache.get_bind_group_layout(&pipelines.uniforms);
    let mut uniforms = Vec::with_capacity(subs);
    for p in params.iter().take(subs) {
        let (Some(p), Some(f)) = (p.binding(), finish.binding()) else { return };
        uniforms.push(device.create_bind_group("intro_uniforms", &layout, &BindGroupEntries::sequential((p, f))));
    }
    let f = s.layout.framing;
    *frame = Some(Work {
        uniforms,
        buffers: s.buffers.clone(),
        powder: s.powder.clone(),
        atlases: s.atlases,
        size: f.size,
        atlas: f.atlas,
        plume: s.layout.plume.1,
        low: f.size / 8,
        t: request.t,
    });
}

pub(super) fn buffer_sizes(layout: &Layout) -> [u64; 8] {
    let f = &layout.framing;
    let (w, h) = (u64::from(f.size.x), u64::from(f.size.y));
    let low = u64::from(f.size.x / 8) * u64::from(f.size.y / 8);
    let plume = layout.plume.1;
    [
        4 * u64::from(f.atlas.x) * u64::from(f.atlas.y),
        4 * u64::from(plume.x) * u64::from(plume.y),
        4 * 3 * 3000 * 1200,
        4 * (3 * w * h + 6 * low),
        4 * w * h,
        4 * (8 * scene::GRAINS as u64 + 4 * SUBFRAMES as u64 * u64::from(layout.edges)),
        4 * layout.hit_floats(),
        4 * 32 * w.div_ceil(u64::from(FINISH_RUN)),
    ]
}

fn make_sized(
    device: &RenderDevice,
    queue: &RenderQueue,
    cache: &PipelineCache,
    pipelines: &Pipelines,
    image: &GpuImage,
    request: &PictureFrame,
) -> Result<Sized, String> {
    let layout = Layout::new(scene::Framing::new(request.size));
    let sizes = buffer_sizes(&layout);
    let limits = device.limits();
    let most = limits.max_storage_buffer_binding_size.min(limits.max_buffer_size);
    if let Some(over) = sizes.iter().find(|&&n| n > most) {
        let size = request.size;
        return Err(format!(
            "a picture of {} x {} needs a buffer of {over} bytes, the device binds {most}",
            size.x, size.y
        ));
    }
    let empty = |label: &'static str, size: u64| {
        device.create_buffer(&BufferDescriptor {
            label: Some(label),
            size: size.max(4),
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    };
    let [relief, plume, ice, work, powder, inputs, hits, _] = sizes;
    let mut grains: Vec<u8> = scene::grains().iter().flat_map(|v| v.to_le_bytes()).collect();
    grains.resize(inputs as usize, 0);
    let xorshift: Vec<u8> =
        scene::xorshift_columns(request.size.x, FINISH_RUN).iter().flat_map(|v| v.to_le_bytes()).collect();
    let (relief, plume, ice, work, powder, hits) = (
        empty("intro_relief", relief),
        empty("intro_plume", plume),
        empty("intro_ice", ice),
        empty("intro_work", work),
        empty("intro_powder", powder),
        empty("intro_hits", hits),
    );
    let inputs = filled_buffer(device, queue, "intro_inputs", &grains, BufferUsages::STORAGE);
    let xorshift = filled_buffer(device, queue, "intro_xorshift", &xorshift, BufferUsages::STORAGE);
    let view = image.texture.create_view(&TextureViewDescriptor {
        format: Some(TextureFormat::Rgba8Unorm),
        usage: Some(TextureUsages::STORAGE_BINDING),
        ..default()
    });
    let buffers = device.create_bind_group(
        "intro_buffers",
        &cache.get_bind_group_layout(&pipelines.buffers),
        &BindGroupEntries::sequential((
            relief.as_entire_binding(),
            plume.as_entire_binding(),
            ice.as_entire_binding(),
            work.as_entire_binding(),
            powder.as_entire_binding(),
            inputs.as_entire_binding(),
            hits.as_entire_binding(),
            xorshift.as_entire_binding(),
            &view,
        )),
    );
    let weights = scene::bloom_weights(layout.framing.r);
    Ok(Sized {
        layout,
        image: request.image.id(),
        texture: image.texture.id(),
        powder,
        inputs,
        buffers,
        weights,
        atlases: false,
    })
}

const FINISH_RUN: u32 = 8;

fn groups(n: u32, size: u32) -> u32 {
    n.div_ceil(size).max(1)
}

fn draw(mut ctx: RenderContext, mut gpu: ResMut<Gpu>, cache: Res<PipelineCache>, pipelines: Res<Pipelines>) {
    let Some(work) = gpu.frame.take() else { return };
    let mut passes = Vec::with_capacity(ENTRIES.len());
    for id in pipelines.ids {
        let Some(p) = cache.get_compute_pipeline(id) else { return };
        passes.push(p);
    }
    let encoder = ctx.command_encoder();
    let (w, h) = (work.size.x, work.size.y);
    if !work.atlases {
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor { label: Some("intro_atlases"), ..default() });
        pass.set_bind_group(0, &work.uniforms[0], &[]);
        pass.set_bind_group(1, &work.buffers, &[]);
        pass.set_pipeline(passes[RELIEF]);
        pass.dispatch_workgroups(groups(work.atlas.x, 8), groups(work.atlas.y, 8), 1);
        pass.set_pipeline(passes[WEATHER]);
        pass.dispatch_workgroups(groups(work.plume.x, 8), groups(work.plume.y, 8), 1);
        pass.set_pipeline(passes[ICE]);
        pass.dispatch_workgroups(groups(3000, 8), groups(1200, 8), 1);
    }
    for uniforms in &work.uniforms {
        encoder.clear_buffer(&work.powder, 0, None);
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor { label: Some("intro_scene"), ..default() });
        pass.set_bind_group(0, uniforms, &[]);
        pass.set_bind_group(1, &work.buffers, &[]);
        pass.set_pipeline(passes[PARTICLES]);
        pass.dispatch_workgroups(groups(scene::GRAINS as u32, 64), 1, 1);
        pass.set_pipeline(passes[SPANS]);
        pass.dispatch_workgroups(groups(h, 64), scene::DRAWN.len() as u32, 1);
        pass.set_pipeline(passes[SCENE]);
        pass.dispatch_workgroups(groups(w, 8), groups(h, 8), 1);
    }
    let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor { label: Some("intro_finish"), ..default() });
    pass.set_bind_group(0, &work.uniforms[0], &[]);
    pass.set_bind_group(1, &work.buffers, &[]);
    pass.set_pipeline(passes[DOWNSAMPLE]);
    pass.dispatch_workgroups(work.low.x.max(1), work.low.y.max(1), 1);
    for (entry, (x, y)) in [(BLUR_H, work.low), (BLUR_V, work.low), (FINISH, work.size)].map(|(e, s)| (e, (s.x, s.y))) {
        pass.set_pipeline(passes[entry]);
        pass.dispatch_workgroups(groups(x, 8), groups(y, 8), 1);
    }
    drop(pass);
    if let Some(s) = gpu.sized.as_mut() {
        s.atlases = true;
    }
    if let Some(status) = gpu.status.as_ref() {
        status.drawn(work.t);
    }
}
