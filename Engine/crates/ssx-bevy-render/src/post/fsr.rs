use bevy::core_pipeline::{Core2d, Core2dSystems, FullscreenShader};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{sampler, texture_2d, uniform_buffer};
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::texture::GpuImage;
use bevy::render::view::ViewTarget;
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use bevy::shader::Shader;

use crate::bind_cache::BindGroupCache;
use crate::buffers::QueuedUniform;

const SHADER: &str = "embedded://ssx_bevy/render/post/post_fsr.wesl";
const EASU_FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;
const HDR_FORMAT: TextureFormat = TextureFormat::Rgba16Float;
pub const SCENE_FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

// PORT(choice): 0.2 stops, the default Xenia's FSR presenter keeps beside its reference to AMD's
// FidelityFX-FSR-Overview-Integration.pdf (`xenia/ui/presenter.h`, kFsrSharpnessReductionDefault; ffx_fsr1.h itself
// names only the scale: 0 the maximum, each stop half as sharp); the console's scaler had no sharpening setting.
pub const RCAS_SHARPNESS_STOPS: f32 = 0.2;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, ExtractComponent)]
#[extract_app(RenderApp)]
pub struct ScaledScene {
    pub screen: UVec2,
}

// PORT(choice): a supersampled scene (Resolution Scale 200 % or 133 %) is brought to the screen by a box filter in FSR
// 1's place (FSR 1 only scales up): each screen pixel the mean in linear light of the scene pixels under its area,
// each weighted by the area it covers (integer overlaps: at 200 % the 2 × 2 pixels at a quarter each, at 133 % up to
// 3 × 3 with weights of 1, 1/3 or 2/3 per axis), the display code values decoded with the sRGB curve the composite
// encodes them with. The console had no supersampling.
pub fn box_filter(input: UVec2, output: UVec2) -> bool {
    input != output && input.cmpge(output).all() && input.cmple(output * 2).all()
}

#[derive(Component, Clone, Debug, ExtractComponent)]
#[extract_app(RenderApp)]
pub struct FsrUpscale {
    pub input: Handle<Image>,
    pub sharpness: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct FsrUniform {
    pub con0: Vec4,
    pub con1: Vec4,
    pub con2: Vec4,
    pub con3: Vec4,
    pub rcas: Vec4,
    pub sizes: UVec4,
}

impl FsrUniform {
    pub fn new(input: UVec2, output: UVec2, sharpness: f32) -> FsrUniform {
        let (vp, size, out) = (input.as_vec2(), input.as_vec2(), output.as_vec2());
        let rcp = Vec2::ONE / size;
        FsrUniform {
            con0: Vec4::new(vp.x / out.x, vp.y / out.y, 0.5 * vp.x / out.x - 0.5, 0.5 * vp.y / out.y - 0.5),
            con1: Vec4::new(rcp.x, rcp.y, rcp.x, -rcp.y),
            con2: Vec4::new(-rcp.x, 2.0 * rcp.y, rcp.x, 2.0 * rcp.y),
            con3: Vec4::new(0.0, 4.0 * rcp.y, 0.0, 0.0),
            rcas: Vec4::new((-sharpness).exp2(), 0.0, 0.0, 0.0),
            sizes: UVec4::new(input.x, input.y, output.x, output.y),
        }
    }
}

pub fn embed_shaders(app: &mut App) {
    crate::embed_asset(app, "ssx_bevy/render/post/post_fsr.wesl", include_bytes!("post_fsr.wesl"));
}

pub(super) fn build(app: &mut App) {
    embed_shaders(app);
    app.add_plugins((
        ExtractComponentPlugin::<ScaledScene>::default(),
        ExtractComponentPlugin::<FsrUpscale>::default(),
    ));
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .init_resource::<FsrTargets>()
        .add_systems(RenderStartup, init_pipelines)
        .add_systems(Render, prepare.in_set(RenderSystems::PrepareResources))
        .add_systems(Core2d, upscale.in_set(Core2dSystems::Prepass));
}

#[derive(Resource)]
struct FsrPipelines {
    layout: BindGroupLayoutDescriptor,
    sampler: Sampler,
    easu: CachedRenderPipelineId,
    rcas: CachedRenderPipelineId,
    box_filter: CachedRenderPipelineId,
}

fn init_pipelines(
    mut commands: Commands,
    device: Res<RenderDevice>,
    assets: Res<AssetServer>,
    fullscreen: Res<FullscreenShader>,
    cache: Res<PipelineCache>,
) {
    let shader = assets.load::<Shader>(SHADER);
    let layout = BindGroupLayoutDescriptor::new(
        "ssx_fsr",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                uniform_buffer::<FsrUniform>(false),
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
            ),
        ),
    );
    let pipeline = |label: &'static str, entry: &'static str, format| {
        cache.queue_render_pipeline(RenderPipelineDescriptor {
            label: Some(label.into()),
            layout: vec![layout.clone()],
            vertex: fullscreen.to_vertex_state(),
            fragment: Some(FragmentState {
                shader: shader.clone(),
                entry_point: Some(entry.into()),
                targets: vec![Some(ColorTargetState { format, blend: None, write_mask: ColorWrites::ALL })],
                ..default()
            }),
            ..default()
        })
    };
    let pipelines = FsrPipelines {
        sampler: device.create_sampler(&SamplerDescriptor {
            label: Some("ssx_fsr_clamp"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..default()
        }),
        easu: pipeline("ssx_fsr_easu", "easu_pass", EASU_FORMAT),
        rcas: pipeline("ssx_fsr_rcas", "rcas_pass", HDR_FORMAT),
        box_filter: pipeline("ssx_supersample_box", "box_pass", HDR_FORMAT),
        layout,
    };
    commands.insert_resource(pipelines);
}

struct FsrView {
    size: UVec2,
    easu: Option<TextureView>,
    uniform: QueuedUniform<FsrUniform>,
}

#[derive(Resource, Default)]
struct FsrTargets(HashMap<Entity, FsrView>);

fn prepare(
    views: Query<(Entity, &ViewTarget, &FsrUpscale)>,
    images: Res<RenderAssets<GpuImage>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut targets: ResMut<FsrTargets>,
) {
    targets.0.retain(|e, _| views.contains(*e));
    for (entity, view, fsr) in &views {
        let Some(input) = images.get(&fsr.input) else { continue };
        let s = view.main_texture().size();
        let size = UVec2::new(s.width, s.height);
        let up = !box_filter(input.size_2d(), size);
        if targets.0.get(&entity).is_none_or(|t| t.size != size || t.easu.is_some() != up) {
            let easu = up.then(|| {
                device
                    .create_texture(&TextureDescriptor {
                        label: Some("ssx_fsr_easu"),
                        size: Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: TextureDimension::D2,
                        format: EASU_FORMAT,
                        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT,
                        view_formats: &[],
                    })
                    .create_view(&TextureViewDescriptor::default())
            });
            targets.0.insert(entity, FsrView { size, easu, uniform: QueuedUniform::default() });
        }
        let Some(t) = targets.0.get_mut(&entity) else { continue };
        let value = FsrUniform::new(input.size_2d(), size, fsr.sharpness);
        t.uniform.write(&device, &queue, "ssx_fsr_uniform", &value);
    }
}

fn upscale(
    view: ViewQuery<(&ViewTarget, &FsrUpscale)>,
    pipelines: Option<Res<FsrPipelines>>,
    targets: Res<FsrTargets>,
    images: Res<RenderAssets<GpuImage>>,
    cache: Res<PipelineCache>,
    mut binds: Local<BindGroupCache>,
    mut ctx: RenderContext,
) {
    let Some(p) = pipelines else { return };
    let Some(t) = targets.0.get(&view.entity()) else { return };
    let (target, fsr) = view.into_inner();
    if target.main_texture_format() != HDR_FORMAT {
        return;
    }
    let Some(input) = images.get(&fsr.input) else { return };
    let device = ctx.render_device().clone();
    let layout = cache.get_bind_group_layout(&p.layout);
    binds.next_frame();
    let Some(easu_target) = t.easu.as_ref() else {
        let Some(down) = cache.get_render_pipeline(p.box_filter) else { return };
        let entries = BindGroupEntries::sequential((&t.uniform, &input.texture_view, &p.sampler));
        let bind = binds.get(&device, "ssx_supersample_box", &layout, &entries);
        super::render::fullscreen_pass(&mut ctx, "ssx_supersample_box", target.main_texture_view(), down, &bind);
        return;
    };
    let (Some(easu), Some(rcas)) = (cache.get_render_pipeline(p.easu), cache.get_render_pipeline(p.rcas)) else {
        return;
    };
    let easu_bg = binds.get(
        &device,
        "ssx_fsr_easu",
        &layout,
        &BindGroupEntries::sequential((&t.uniform, &input.texture_view, &p.sampler)),
    );
    let rcas_bg = binds.get(
        &device,
        "ssx_fsr_rcas",
        &layout,
        &BindGroupEntries::sequential((&t.uniform, easu_target, &p.sampler)),
    );
    super::render::fullscreen_pass(&mut ctx, "ssx_fsr_easu", easu_target, easu, &easu_bg);
    super::render::fullscreen_pass(&mut ctx, "ssx_fsr_rcas", target.main_texture_view(), rcas, &rcas_bg);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_constants_are_amds() {
        let u = FsrUniform::new(UVec2::new(1477, 831), UVec2::new(2560, 1440), 0.2);
        let (sx, sy) = (1477.0 / 2560.0, 831.0 / 1440.0);
        assert!(u.con0.abs_diff_eq(Vec4::new(sx, sy, 0.5 * sx - 0.5, 0.5 * sy - 0.5), 1e-7));
        let (rx, ry) = (1.0 / 1477.0, 1.0 / 831.0);
        assert!(u.con1.abs_diff_eq(Vec4::new(rx, ry, rx, -ry), 1e-9));
        assert!(u.con2.abs_diff_eq(Vec4::new(-rx, 2.0 * ry, rx, 2.0 * ry), 1e-9));
        assert!(u.con3.abs_diff_eq(Vec4::new(0.0, 4.0 * ry, 0.0, 0.0), 1e-9));
        assert!((u.rcas.x - 0.870_550_6).abs() < 1e-6);
        let p0 = 0.0 * u.con0.x + u.con0.z;
        assert!((p0 - (0.5 * sx - 0.5)).abs() < 1e-7);
    }

    #[test]
    fn a_larger_scene_is_brought_down_by_the_box_and_a_smaller_one_up() {
        use ssx_config::port_options::ResolutionScale;
        for screen in [UVec2::new(1920, 1080), UVec2::new(2560, 1440), UVec2::new(3840, 2160), UVec2::new(1366, 768)] {
            for r in ResolutionScale::ALL {
                let scene = UVec2::from(r.render_size(screen.into()));
                assert_eq!(box_filter(scene, screen), r.supersampled(), "{r:?} at {screen}");
            }
        }
        assert!(!box_filter(UVec2::new(5121, 2880), UVec2::new(2560, 1440)), "more than twice");
        let u = FsrUniform::new(UVec2::new(3413, 1920), UVec2::new(2560, 1440), RCAS_SHARPNESS_STOPS);
        assert_eq!(u.sizes, UVec4::new(3413, 1920, 2560, 1440));
    }
}
