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

use super::super::UiBlend;
use super::{STENCIL_FORMAT, UI_FORMAT, UiShaders};

pub(super) struct FillSet {
    pub(super) content: HashMap<UiBlend, CachedRenderPipelineId>,
    pub(super) mask_incr: CachedRenderPipelineId,
    pub(super) mask_decr: CachedRenderPipelineId,
    pub(super) scene_in: CachedRenderPipelineId,
}

#[derive(Resource)]
pub(super) struct UiPipelines {
    pub(super) fill_layout: BindGroupLayoutDescriptor,
    pub(super) paint_layout: BindGroupLayoutDescriptor,
    pub(super) full_layout: BindGroupLayoutDescriptor,
    sets: Vec<(u32, FillSet)>,
    pub(super) result_out: HashMap<TextureFormat, CachedRenderPipelineId>,
    pub(super) linear: Sampler,
    pub(super) nearest: Sampler,
    pub(super) post_shader: Handle<Shader>,
    vertex: VertexState,
    pub(super) hooked: Option<HookedFills>,
}

pub(super) struct HookedFills {
    variant: (Handle<Shader>, Vec<ShaderDefVal>),
    pub(super) samples: u32,
    pub(super) pipelines: HashMap<UiBlend, CachedRenderPipelineId>,
}

impl UiPipelines {
    pub(super) fn set(&self, samples: u32) -> Option<&FillSet> {
        self.sets.iter().find(|(n, _)| *n == samples).map(|(_, set)| set)
    }

    pub(super) fn effective_samples(&self, requested: u32) -> u32 {
        self.sets.iter().map(|(n, _)| *n).filter(|&n| n <= requested).max().unwrap_or(1)
    }

    pub(super) fn follow_hook(
        &mut self,
        cache: &PipelineCache,
        variant: Option<(Handle<Shader>, Vec<ShaderDefVal>)>,
        samples: u32,
    ) {
        if self.hooked.as_ref().map(|h| (&h.variant, h.samples)) == variant.as_ref().map(|v| (v, samples)) {
            return;
        }
        self.hooked = variant.map(|(shader, defs)| {
            let vertex = VertexState { shader: shader.clone(), shader_defs: defs.clone(), ..self.vertex.clone() };
            let ids = UiBlend::ALL
                .iter()
                .map(|&b| {
                    let depth = Some(stencil(CompareFunction::Equal, StencilOperation::Keep, false));
                    let id = cache.queue_render_pipeline(fill_descriptor(
                        format!("ssx_ui_fill_hooked_{b:?}"),
                        (&self.fill_layout, &self.paint_layout),
                        samples,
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
            HookedFills { variant: (shader, defs), samples, pipelines: ids }
        });
    }
}

fn fill_descriptor(
    label: String,
    (fill_layout, paint_layout): (&BindGroupLayoutDescriptor, &BindGroupLayoutDescriptor),
    samples: u32,
    vertex: VertexState,
    fragment: FragmentState,
    depth: Option<DepthStencilState>,
) -> RenderPipelineDescriptor {
    let multisample = MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false };
    RenderPipelineDescriptor {
        label: Some(label.into()),
        layout: vec![fill_layout.clone(), paint_layout.clone()],
        vertex,
        fragment: Some(fragment),
        primitive: PrimitiveState { cull_mode: None, ..default() },
        depth_stencil: depth,
        multisample,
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
    device: Res<RenderDevice>,
    adapter: Res<RenderAdapter>,
    shaders: Res<UiShaders>,
    cache: Res<PipelineCache>,
) {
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
    let supported = |n: u32| {
        n == 1
            || [UI_FORMAT, STENCIL_FORMAT]
                .into_iter()
                .all(|f| adapter.get_texture_format_features(f).flags.sample_count_supported(n))
    };
    let sets: Vec<(u32, FillSet)> = [1, 2, 4]
        .into_iter()
        .filter(|&n| supported(n))
        .map(|samples| {
            let multisample = MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false };
            let fill = |label: String,
                        entry: &'static str,
                        blend: Option<BlendState>,
                        writes: ColorWrites,
                        depth: Option<DepthStencilState>| {
                cache.queue_render_pipeline(fill_descriptor(
                    label,
                    (&fill_layout, &paint_layout),
                    samples,
                    vertex.clone(),
                    FragmentState {
                        shader: shaders.fill.clone(),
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
                    (
                        b,
                        fill(
                            format!("ssx_ui_fill_{b:?}_{samples}"),
                            "fs",
                            Some(blend_state(b)),
                            ColorWrites::ALL,
                            depth,
                        ),
                    )
                })
                .collect();
            let mask = |label: &str, op| {
                let depth = Some(stencil(CompareFunction::Equal, op, true));
                fill(format!("{label}_{samples}"), "fs_mask", None, ColorWrites::empty(), depth)
            };
            let mask_incr = mask("ssx_ui_mask_incr", StencilOperation::IncrementClamp);
            let mask_decr = mask("ssx_ui_mask_decr", StencilOperation::DecrementClamp);
            let scene_in = cache.queue_render_pipeline(RenderPipelineDescriptor {
                label: Some(format!("ssx_ui_scene_in_{samples}").into()),
                layout: vec![full_layout.clone()],
                vertex: VertexState {
                    shader: shaders.post.clone(),
                    shader_defs: Vec::new(),
                    entry_point: Some("vs_full".into()),
                    buffers: Vec::new(),
                    constants: Vec::new(),
                },
                fragment: Some(FragmentState {
                    shader: shaders.post.clone(),
                    entry_point: Some("fs_scene_in".into()),
                    targets: vec![Some(ColorTargetState {
                        format: UI_FORMAT,
                        blend: None,
                        write_mask: ColorWrites::ALL,
                    })],
                    ..default()
                }),
                multisample,
                ..default()
            });
            (samples, FillSet { content, mask_incr, mask_decr, scene_in })
        })
        .collect();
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
        .map(|f| (f, result_out_pipeline(&cache, &full_layout, &shaders.post, f)))
        .collect();
    commands.insert_resource(UiPipelines {
        fill_layout,
        paint_layout,
        full_layout,
        sets,
        result_out,
        linear: device.create_sampler(&sampler_desc(FilterMode::Linear)),
        nearest: device.create_sampler(&sampler_desc(FilterMode::Nearest)),
        post_shader: shaders.post.clone(),
        vertex,
        hooked: None,
    });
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
