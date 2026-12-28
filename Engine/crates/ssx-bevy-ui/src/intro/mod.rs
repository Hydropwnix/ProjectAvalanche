// PORT(choice): the intro's picture is computed each frame from its author's renderer (`video.cpp`: atlases once,
// then the terrain, grid and fog, the logo's shapes by scanline, the powder, the wordmark, the gem's prism, the bloom,
// the grain and the tone curve) on the GPU at the window's resolution, on the sound's clock, instead of the 7.0 s
// movie it rendered (`Engine/assets/branding/project-avalanche-intro.webm` before): every window size gets it sharp
// and whole, and it holds past 7 s while the boot runs. The console has no intro of the port's.

mod render;
pub mod scene;
mod shapes;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_resource::{
    Extent3d, TextureDimension, TextureFormat, TextureUsages, TextureViewDescriptor, WgpuLimits,
};
use bevy::shader::Shader;

pub use scene::Fade;

pub fn added_shaders() -> [Shader; 1] {
    [Shader::from_wgsl(include_str!("intro.wgsl"), "ui/intro/intro.wgsl")]
}

#[derive(Resource, Clone, Default, ExtractResource)]
#[extract_app(RenderApp)]
pub struct IntroPicture {
    pub frame: Option<PictureFrame>,
    pub status: Arc<Status>,
}

#[derive(Clone, Debug)]
pub struct PictureFrame {
    pub image: Handle<Image>,
    pub size: UVec2,
    pub t: f64,
    pub exact: bool,
    pub fade: Fade,
}

#[derive(Debug, Default)]
pub struct Status {
    drawn: AtomicU64,
    last_t_bits: AtomicU64,
    failure: Mutex<Option<String>>,
}

impl Status {
    pub fn frames(&self) -> u64 {
        self.drawn.load(Ordering::Acquire)
    }

    pub fn last_t(&self) -> f64 {
        f64::from_bits(self.last_t_bits.load(Ordering::Acquire))
    }

    pub fn failure(&self) -> Option<String> {
        self.failure.lock().ok().and_then(|f| f.clone())
    }

    fn drawn(&self, t: f64) {
        self.last_t_bits.store(t.to_bits(), Ordering::Release);
        self.drawn.fetch_add(1, Ordering::AcqRel);
    }

    fn fail(&self, why: String) {
        if let Ok(mut f) = self.failure.lock()
            && f.is_none()
        {
            *f = Some(why);
        }
    }
}

pub fn picture_image(size: UVec2) -> Image {
    let extent = Extent3d { width: size.x.max(1), height: size.y.max(1), depth_or_array_layers: 1 };
    let mut image = Image::new_fill(
        extent,
        TextureDimension::D2,
        &[0, 0, 0, 255],
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.usage = TextureUsages::STORAGE_BINDING
        | TextureUsages::TEXTURE_BINDING
        | TextureUsages::COPY_DST
        | TextureUsages::COPY_SRC;
    image.texture_descriptor.view_formats = &[TextureFormat::Rgba8UnormSrgb];
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        format: Some(TextureFormat::Rgba8UnormSrgb),
        usage: Some(TextureUsages::TEXTURE_BINDING),
        ..default()
    });
    image.sampler = ImageSampler::nearest();
    image
}

// PORT(choice): a viewport whose picture would need a buffer beyond what the graphics device binds (or a texture beyond
// its largest) is drawn smaller at its aspect and scaled up by the intro's sprite. The console has no intro of the
// port's.
pub fn picture_size(pixels: UVec2, limits: &WgpuLimits) -> UVec2 {
    let pixels = pixels.max(UVec2::splat(16));
    let most = limits.max_storage_buffer_binding_size.min(limits.max_buffer_size);
    let largest = limits.max_texture_dimension_2d.max(16);
    let mut size = pixels.min(UVec2::splat(largest));
    for _ in 0..64 {
        let layout = scene::Layout::new(scene::Framing::new(size));
        if render::buffer_sizes(&layout).iter().all(|&n| n <= most) {
            break;
        }
        size = (size.as_vec2() * 0.9).floor().as_uvec2().max(UVec2::splat(16));
    }
    size
}

pub fn build(app: &mut App) {
    app.add_plugins(ExtractResourcePlugin::<IntroPicture>::default()).init_resource::<IntroPicture>();
    let [shader] = added_shaders();
    let shader = app.world_mut().resource_mut::<Assets<Shader>>().add(shader);
    render::build(app, shader);
}

#[cfg(test)]
mod tests;
