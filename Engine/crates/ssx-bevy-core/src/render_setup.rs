//! The `RenderPlugin` every program draws with (pull request #185: out of the shell's `level` module; the viewer's
//! debug views build theirs on it, `ssx_bevy_render::debug_views::render_plugin`).

use bevy::prelude::default;

/// The `RenderPlugin` the game draws a level with: the feature `ClampToBorder` (the sky's samplers, `fx_states`), the
/// backends of [`render_backends`]. The viewer's adds `PolygonMode::Line` for its wireframe
/// (`render::debug_views::render_plugin`).
pub fn render_plugin() -> bevy::render::RenderPlugin {
    use bevy::render::{
        render_resource::WgpuFeatures,
        settings::{Backends, WgpuSettings},
    };
    bevy::render::RenderPlugin {
        render_creation: WgpuSettings {
            backends: Some(render_backends(Backends::from_env())),
            features: WgpuFeatures::ADDRESS_MODE_CLAMP_TO_BORDER,
            ..default()
        }
        .into(),
        ..default()
    }
}

/// The backends the renderer may open: `WGPU_BACKEND`'s (`from_env`) when it is set, else Vulkan, DX12 and Metal.
// Docs/architecture/game-shell.md §9.8
// PORT(choice): the game draws with Vulkan, DX12 or Metal; Bevy 0.20's default is every backend built
// (`Backends::all`). bevy_render builds wgpu with dx12, metal and vulkan only, but the downloads build the game
// together with the launcher, whose eframe turned wgpu's OpenGL backend (`gles`) on for both until round gl1; the
// game's wgpu instance then opened OpenGL at every start too (wgpu-hal 30's WGL `Instance::init` loads opengl32.dll
// and makes a context) although DX12 or Vulkan drew, so the graphics vendor's OpenGL driver ran inside the game.
// Players' reports of 2026-11-24..28: AMD's OpenGL driver (atio6axx.dll) crashed in the launcher before its window
// opened, and the game on a Radeon RX 9070 crashed going fullscreen or borderless; a player got around it with
// `WGPU_BACKEND=dx12` (no OpenGL). `WGPU_BACKEND` (vulkan, dx12, metal) still picks one. The console had one graphics
// API, Xenos through its Direct3D.
pub fn render_backends(from_env: Option<bevy::render::settings::Backends>) -> bevy::render::settings::Backends {
    use bevy::render::settings::Backends;
    from_env.unwrap_or(Backends::VULKAN | Backends::DX12 | Backends::METAL)
}
