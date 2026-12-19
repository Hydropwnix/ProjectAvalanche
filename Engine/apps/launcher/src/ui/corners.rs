use eframe::egui::{self, Rect};
use eframe::egui_wgpu::{self, CallbackResources, CallbackTrait, ScreenDescriptor};
use eframe::wgpu;

// PORT(choice): the approved mockup's window corners, styles.css `.win { border-radius: 8px }`, its border's outer edge
// (the 1 px border drawn round with them: `shell::border`); none while the window fills the screen (maximized,
// fullscreen). The console had no launcher.
pub const RADIUS: f32 = 8.0;

pub const OURS: bool = !cfg!(windows);

const SHADER: &str = r"
struct Window { size: vec2<f32>, radius: f32, unused: f32 };
@group(0) @binding(0) var<uniform> window: Window;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    // one triangle over the whole viewport
    let x = f32((i << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(i & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    // the distance outside the rounded rectangle (negative inside), a pixel's centre
    let half = window.size * 0.5;
    let q = abs(p.xy - half) - (half - vec2<f32>(window.radius));
    let d = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - window.radius;
    // how much of the pixel lies outside: what is taken away of it (the blend multiplies by one minus it)
    return vec4<f32>(0.0, 0.0, 0.0, clamp(d + 0.5, 0.0, 1.0));
}
";

struct Mask {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

pub fn install(render_state: &egui_wgpu::RenderState) {
    let device = &render_state.device;
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("launcher corners"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let uniform = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("launcher corners"),
        size: 16,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("launcher corners"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: wgpu::BufferSize::new(16),
            },
            count: None,
        }],
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("launcher corners"),
        layout: &layout,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("launcher corners"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let away = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Zero,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    };
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("launcher corners"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: render_state.target_format,
                blend: Some(wgpu::BlendState { color: away, alpha: away }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });
    render_state.renderer.write().callback_resources.insert(Mask { pipeline, uniform, bind_group });
}

struct Corners;

impl CallbackTrait for Corners {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(mask) = resources.get::<Mask>() {
            let [w, h] = screen.size_in_pixels.map(|v| v as f32);
            let values = [w, h, RADIUS * screen.pixels_per_point, 0.0];
            let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
            queue.write_buffer(&mask.uniform, 0, &bytes);
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        if let Some(mask) = resources.get::<Mask>() {
            pass.set_pipeline(&mask.pipeline);
            pass.set_bind_group(0, &mask.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

pub fn round(painter: &egui::Painter, window: Rect, border: bool) {
    if OURS && border {
        painter.add(egui_wgpu::Callback::new_paint_callback(window, Corners));
    }
}
