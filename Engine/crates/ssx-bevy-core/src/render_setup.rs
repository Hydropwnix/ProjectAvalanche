use bevy::prelude::default;
use bevy::render::RenderPlugin;
use bevy::render::render_resource::WgpuFeatures;
use bevy::render::settings::{Backends, WgpuSettings};

pub fn render_plugin() -> RenderPlugin {
    RenderPlugin {
        render_creation: WgpuSettings {
            backends: Some(render_backends(Backends::from_env())),
            features: WgpuFeatures::ADDRESS_MODE_CLAMP_TO_BORDER,
            ..default()
        }
        .into(),
        ..default()
    }
}

// PORT(choice): the game draws with Vulkan, DX12 or Metal; Bevy 0.20's default is every backend built
// (`Backends::all`). bevy_render builds wgpu with dx12, metal and vulkan only, but the downloads build the game
// together with the launcher, whose eframe turned wgpu's OpenGL backend (`gles`) on for both until round gl1; the
// game's wgpu instance then opened OpenGL at every start too (wgpu-hal 30's WGL `Instance::init` loads opengl32.dll
// and makes a context) although DX12 or Vulkan drew, so the graphics vendor's OpenGL driver ran inside the game.
// Players' reports of 2026-11-24..28: AMD's OpenGL driver (atio6axx.dll) crashed in the launcher before its window
// opened, and the game on a Radeon RX 9070 crashed going fullscreen or borderless; a player got around it with
// `WGPU_BACKEND=dx12` (no OpenGL). `WGPU_BACKEND` (vulkan, dx12, metal) still picks one. The console had one graphics
// API, Xenos through its Direct3D.
pub fn render_backends(from_env: Option<Backends>) -> Backends {
    from_env.unwrap_or(Backends::VULKAN | Backends::DX12 | Backends::METAL)
}
