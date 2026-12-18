use std::collections::HashMap;
use std::num::NonZeroU64;

use bevy::mesh::VertexBufferLayout;
use bevy::prelude::*;
use bevy::render::render_resource::binding_types::{
    sampler, storage_buffer_read_only_sized, texture_2d, uniform_buffer_sized,
};
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderAdapter, RenderDevice};
use bevy::shader::{Shader, ShaderDefVal};
use ssx_assets::port_options::{UiAntiAliasing, UiLevels};

use super::super::{UiBlend, UiEdges};
use super::{STENCIL_FORMAT, UI_FORMAT, UiShaders, samples};

#[derive(Resource)]
pub(super) struct UiPipelines {
    pub(super) shared: Shared,
    offered: UiLevels,
    sets: Vec<SampleSet>,
    samples: u32,
    pub(super) result_out: HashMap<TextureFormat, CachedRenderPipelineId>,
    pub(super) linear: Sampler,
    pub(super) nearest: Sampler,
}

pub(super) struct Shared {
    pub(super) fill_layout: BindGroupLayoutDescriptor,
    pub(super) paint_layout: BindGroupLayoutDescriptor,
    pub(super) full_layout: BindGroupLayoutDescriptor,
    pub(super) post_shader: Handle<Shader>,
    vertex: VertexState,
}

pub(super) struct SampleSet {
    samples: u32,
    pub(super) content: HashMap<UiBlend, CachedRenderPipelineId>,
    pub(super) mask_incr: CachedRenderPipelineId,
    pub(super) mask_decr: CachedRenderPipelineId,
    pub(super) scene_in: CachedRenderPipelineId,
    pub(super) hooked: Option<HookedFills>,
}

pub(super) struct HookedFills {
    variant: (Handle<Shader>, Vec<ShaderDefVal>),
    pub(super) pipelines: HashMap<UiBlend, CachedRenderPipelineId>,
}

impl UiPipelines {
    pub(super) fn new(
        device: &RenderDevice,
        cache: &PipelineCache,
        shaders: &UiShaders,
        offered: UiLevels,
        level: UiAntiAliasing,
    ) -> Self {
        let frag = ShaderStages::FRAGMENT;
        let both = ShaderStages::VERTEX_FRAGMENT;
        let float = TextureSampleType::Float { filterable: true };
        let fill_layout = BindGroupLayoutDescriptor::new(
            "ssx_ui_draws",
            &BindGroupLayoutEntries::sequential(
                both,
                (storage_buffer_read_only_sized(false, None), uniform_buffer_sized(false, NonZeroU64::new(16))),
            ),
        );
        let paint_layout = BindGroupLayoutDescriptor::new(
            "ssx_ui_paint",
            &BindGroupLayoutEntries::sequential(frag, (texture_2d(float), sampler(SamplerBindingType::Filtering))),
        );
        let full_layout = paint_layout.clone();
        let vertex = VertexState {
            shader: shaders.fill.clone(),
            shader_defs: Vec::new(),
            entry_point: Some("vs".into()),
            buffers: [(0, VertexFormat::Float32x2, 8), (1, VertexFormat::Float32x2, 8), (2, VertexFormat::Uint32, 4)]
                .map(|(location, format, array_stride)| VertexBufferLayout {
                    array_stride,
                    step_mode: VertexStepMode::Vertex,
                    attributes: vec![VertexAttribute { format, offset: 0, shader_location: location }],
                })
                .to_vec(),
            constants: Vec::new(),
        };
        let shared = Shared { fill_layout, paint_layout, full_layout, post_shader: shaders.post.clone(), vertex };
        let samples = offered.drawn(level).samples();
        let first = SampleSet::queue(&shared, cache, samples);
        let sampler_desc = |filter: FilterMode| SamplerDescriptor {
            label: Some("ssx_ui_sampler"),
            address_mode_u: AddressMode::ClampToEdge,
            address_mode_v: AddressMode::ClampToEdge,
            mag_filter: filter,
            min_filter: filter,
            ..default()
        };
        let result_out = [TextureFormat::Rgba8UnormSrgb, TextureFormat::Rgba16Float]
            .into_iter()
            .map(|f| (f, result_out_pipeline(cache, &shared.full_layout, &shaders.post, f)))
            .collect();
        UiPipelines {
            shared,
            offered,
            sets: vec![first],
            samples,
            result_out,
            linear: device.create_sampler(&sampler_desc(FilterMode::Linear)),
            nearest: device.create_sampler(&sampler_desc(FilterMode::Nearest)),
        }
    }

    pub(super) fn samples(&self) -> u32 {
        self.samples
    }

    pub(super) fn set(&self, samples: u32) -> Option<&SampleSet> {
        self.sets.iter().find(|s| s.samples == samples)
    }

    // PORT(choice): a level's pipelines are queued when it is first picked (at the start only the start's level has
    // any), and the UI goes on at the level it has until all of the new one's are compiled, so a change in the Options
    // neither costs the other starts anything nor leaves a frame without the UI. The console had one set of states.
    pub(super) fn follow(
        &mut self,
        cache: &PipelineCache,
        level: UiAntiAliasing,
        variant: Option<(Handle<Shader>, Vec<ShaderDefVal>)>,
    ) {
        let wanted = self.offered.drawn(level).samples();
        if self.set(wanted).is_none() {
            self.sets.push(SampleSet::queue(&self.shared, cache, wanted));
        }
        for set in self.sets.iter_mut().filter(|s| s.samples == wanted || s.samples == self.samples) {
            set.follow_hook(&self.shared, cache, variant.as_ref());
        }
        if wanted != self.samples && self.set(wanted).is_some_and(|s| s.compiled(cache)) {
            info!("ui: samples a pixel of the menus and the HUD: {wanted} ({} before)", self.samples);
            self.samples = wanted;
        }
    }
}

impl SampleSet {
    fn queue(shared: &Shared, cache: &PipelineCache, samples: u32) -> Self {
        let name = |name: &str| if samples == 1 { name.to_string() } else { format!("{name}_{samples}x") };
        let shader = &shared.vertex.shader;
        let fill = |label: String, entry: &'static str, blend: Option<BlendState>, writes, depth| {
            cache.queue_render_pipeline(fill_descriptor(
                label,
                (&shared.fill_layout, &shared.paint_layout),
                samples,
                shared.vertex.clone(),
                FragmentState {
                    shader: shader.clone(),
                    entry_point: Some(entry.into()),
                    targets: vec![Some(ColorTargetState { format: UI_FORMAT, blend, write_mask: writes })],
                    ..default()
                },
                depth,
            ))
        };
        let content = UiBlend::ALL
            .iter()
            .map(|&b| {
                let depth = Some(stencil(CompareFunction::Equal, StencilOperation::Keep, false));
                let label = name(&format!("ssx_ui_fill_{b:?}"));
                (b, fill(label, "fs", Some(blend_state(b)), ColorWrites::ALL, depth))
            })
            .collect();
        let mask = |label: &str, op| {
            let depth = Some(stencil(CompareFunction::Equal, op, true));
            fill(name(label), "fs_mask", None, ColorWrites::empty(), depth)
        };
        let mask_incr = mask("ssx_ui_mask_incr", StencilOperation::IncrementClamp);
        let mask_decr = mask("ssx_ui_mask_decr", StencilOperation::DecrementClamp);
        let scene_in = cache.queue_render_pipeline(RenderPipelineDescriptor {
            label: Some(name("ssx_ui_scene_in").into()),
            layout: vec![shared.full_layout.clone()],
            vertex: VertexState {
                shader: shared.post_shader.clone(),
                shader_defs: Vec::new(),
                entry_point: Some("vs_full".into()),
                buffers: Vec::new(),
                constants: Vec::new(),
            },
            fragment: Some(FragmentState {
                shader: shared.post_shader.clone(),
                entry_point: Some("fs_scene_in".into()),
                targets: vec![Some(ColorTargetState { format: UI_FORMAT, blend: None, write_mask: ColorWrites::ALL })],
                ..default()
            }),
            multisample: multisample(samples),
            ..default()
        });
        SampleSet { samples, content, mask_incr, mask_decr, scene_in, hooked: None }
    }

    fn follow_hook(
        &mut self,
        shared: &Shared,
        cache: &PipelineCache,
        variant: Option<&(Handle<Shader>, Vec<ShaderDefVal>)>,
    ) {
        if self.hooked.as_ref().map(|h| &h.variant) == variant {
            return;
        }
        self.hooked = variant.cloned().map(|(shader, defs)| {
            let vertex = VertexState { shader: shader.clone(), shader_defs: defs.clone(), ..shared.vertex.clone() };
            let ids = UiBlend::ALL
                .iter()
                .map(|&b| {
                    let depth = Some(stencil(CompareFunction::Equal, StencilOperation::Keep, false));
                    let id = cache.queue_render_pipeline(fill_descriptor(
                        format!("ssx_ui_fill_hooked_{b:?}"),
                        (&shared.fill_layout, &shared.paint_layout),
                        self.samples,
                        vertex.clone(),
                        FragmentState {
                            shader: shader.clone(),
                            shader_defs: defs.clone(),
                            entry_point: Some("fs".into()),
                            targets: vec![Some(ColorTargetState {
                                format: UI_FORMAT,
                                blend: Some(blend_state(b)),
                                write_mask: ColorWrites::ALL,
                            })],
                            ..default()
                        },
                        depth,
                    ));
                    (b, id)
                })
                .collect();
            HookedFills { variant: (shader, defs), pipelines: ids }
        });
    }

    fn compiled(&self, cache: &PipelineCache) -> bool {
        let own = self.content.values().chain([&self.mask_incr, &self.mask_decr, &self.scene_in]);
        own.copied().all(|id| cache.get_render_pipeline(id).is_some())
            && self.hooked.iter().flat_map(|h| h.pipelines.values()).all(|&id| {
                matches!(cache.get_render_pipeline_state(id), CachedPipelineState::Ok(_) | CachedPipelineState::Err(_))
            })
    }
}

fn multisample(samples: u32) -> MultisampleState {
    MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false }
}

fn fill_descriptor(
    label: String,
    (fill_layout, paint_layout): (&BindGroupLayoutDescriptor, &BindGroupLayoutDescriptor),
    samples: u32,
    vertex: VertexState,
    fragment: FragmentState,
    depth: Option<DepthStencilState>,
) -> RenderPipelineDescriptor {
    RenderPipelineDescriptor {
        label: Some(label.into()),
        layout: vec![fill_layout.clone(), paint_layout.clone()],
        vertex,
        fragment: Some(fragment),
        primitive: PrimitiveState { cull_mode: None, ..default() },
        depth_stencil: depth,
        multisample: multisample(samples),
        ..default()
    }
}

fn component(src: BlendFactor, dst: BlendFactor, operation: BlendOperation) -> BlendComponent {
    BlendComponent { src_factor: src, dst_factor: dst, operation }
}

fn blend_state(b: UiBlend) -> BlendState {
    use BlendFactor::*;
    use BlendOperation::*;
    let keep_alpha = component(Zero, One, Add);
    match b {
        UiBlend::Normal => BlendState::PREMULTIPLIED_ALPHA_BLENDING,
        UiBlend::Add => BlendState { color: component(One, One, Add), alpha: keep_alpha },
        UiBlend::Multiply => BlendState { color: component(Dst, Zero, Add), alpha: keep_alpha },
        UiBlend::Subtract => BlendState { color: component(One, One, ReverseSubtract), alpha: keep_alpha },
        UiBlend::Lighten => BlendState { color: component(One, One, Max), alpha: keep_alpha },
        UiBlend::Darken => BlendState { color: component(One, One, Min), alpha: keep_alpha },
    }
}

fn stencil(compare: CompareFunction, pass_op: StencilOperation, write: bool) -> DepthStencilState {
    let face =
        StencilFaceState { compare, fail_op: StencilOperation::Keep, depth_fail_op: StencilOperation::Keep, pass_op };
    DepthStencilState {
        format: STENCIL_FORMAT,
        depth_write_enabled: Some(false),
        depth_compare: Some(CompareFunction::Always),
        stencil: StencilState { front: face, back: face, read_mask: 0xFF, write_mask: if write { 0xFF } else { 0 } },
        bias: DepthBiasState::default(),
    }
}

pub(super) fn init_pipelines(
    mut commands: Commands,
    (adapter, device): (Res<RenderAdapter>, Res<RenderDevice>),
    shaders: Res<UiShaders>,
    cache: Res<PipelineCache>,
    edges: Res<UiEdges>,
) {
    let offered = samples::offered(&adapter, &device);
    if edges.0 != UiAntiAliasing::Off {
        info!("ui: menu and HUD anti-aliasing {}: drawn at {} on this graphics card", edges.0, offered.drawn(edges.0));
    }
    commands.insert_resource(UiPipelines::new(&device, &cache, &shaders, offered, edges.0));
}

pub(super) fn result_out_pipeline(
    cache: &PipelineCache,
    layout: &BindGroupLayoutDescriptor,
    shader: &Handle<Shader>,
    format: TextureFormat,
) -> CachedRenderPipelineId {
    cache.queue_render_pipeline(RenderPipelineDescriptor {
        label: Some("ssx_ui_result_out".into()),
        layout: vec![layout.clone()],
        vertex: VertexState {
            shader: shader.clone(),
            shader_defs: Vec::new(),
            entry_point: Some("vs_full".into()),
            buffers: Vec::new(),
            constants: Vec::new(),
        },
        fragment: Some(FragmentState {
            shader: shader.clone(),
            entry_point: Some("fs_result_out".into()),
            targets: vec![Some(ColorTargetState { format, blend: None, write_mask: ColorWrites::ALL })],
            ..default()
        }),
        ..default()
    })
}
