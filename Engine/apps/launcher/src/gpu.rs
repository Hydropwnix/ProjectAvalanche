use std::sync::Arc;

use eframe::{egui, egui_wgpu, wgpu};

// PORT(choice): the project's own launcher icon, the maintainer's art of 2026-12-10, at 256 pixels: the largest a
// taskbar or a window switcher shows, a sixteenth of the 1024-pixel image's pixels to decode at every start.
// Wayland's compositors take the menu entry's icon instead (`menu_entry.rs`). The console showed the game's tile on
// its dashboard.
pub(crate) const ICON: &[u8] = include_bytes!("../../../assets/branding/launcher_icon_256.png");

pub fn native_options(viewport: egui::ViewportBuilder) -> eframe::NativeOptions {
    let viewport = match icon() {
        Some(icon) => viewport.with_icon(icon),
        None => viewport,
    };
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = backends(wgpu::Backends::from_env());
    eframe::NativeOptions {
        viewport,
        wgpu_options: egui_wgpu::WgpuConfiguration {
            wgpu_setup: egui_wgpu::WgpuSetup::CreateNew(setup),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn icon() -> Option<Arc<egui::IconData>> {
    eframe::icon_data::from_png_bytes(ICON).ok().map(Arc::new)
}

// PORT(choice): the launcher draws with Vulkan, DX12 or Metal, the backends Bevy 0.20.0 builds the game with
// (bevy_render's wgpu features dx12, metal, vulkan); wgpu's OpenGL backend is neither built (eframe's
// `wgpu_no_default_features`, wgpu without `gles`) nor asked for. Until round gl1 egui-wgpu 0.36 asked for
// `PRIMARY | GL`, and wgpu-hal 30's WGL instance (`Instance::init`) loads opengl32.dll and makes an OpenGL context at
// every start even when DX12 or Vulkan then draws, so the graphics vendor's OpenGL driver ran inside the launcher:
// players' reports of 2026-11-24..28 had AMD's (atio6axx.dll) crash there before the window opened, and a player got
// around it with `WGPU_BACKEND=dx12`. Windows always has DX12 (WARP without a GPU), and the game needs Vulkan, DX12 or
// Metal anyway. `WGPU_BACKEND` (vulkan, dx12, metal) still picks one. The console had one graphics API, Xenos through
// its Direct3D.
pub fn backends(from_env: Option<wgpu::Backends>) -> wgpu::Backends {
    from_env.unwrap_or(wgpu::Backends::VULKAN | wgpu::Backends::DX12 | wgpu::Backends::METAL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_icon_decodes_at_256_pixels() {
        let icon = icon().expect("the built-in icon decodes");
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
        assert!(native_options(egui::ViewportBuilder::default()).viewport.icon.is_some());
    }

    #[test]
    fn egui_draws_with_one_sample_and_no_depth() {
        let options = native_options(egui::ViewportBuilder::default());
        assert_eq!((options.multisampling, options.depth_buffer, options.stencil_buffer), (0, 0, 0));
    }

    #[test]
    fn the_launcher_asks_for_vulkan_dx12_and_metal_and_the_players_choice() {
        assert_eq!(backends(None), wgpu::Backends::VULKAN | wgpu::Backends::DX12 | wgpu::Backends::METAL);
        assert!(!backends(None).contains(wgpu::Backends::GL));
        assert_eq!(backends(Some(wgpu::Backends::DX12)), wgpu::Backends::DX12);
        let options = native_options(egui::ViewportBuilder::default());
        let egui_wgpu::WgpuSetup::CreateNew(setup) = &options.wgpu_options.wgpu_setup else {
            panic!("the launcher creates its own wgpu instance");
        };
        assert_eq!(setup.instance_descriptor.backends, backends(wgpu::Backends::from_env()));
    }

    #[test]
    fn no_opengl_backend_is_built() {
        let built = wgpu::Instance::enabled_backend_features();
        assert!(!built.contains(wgpu::Backends::GL), "wgpu's OpenGL backend is built: {built:?}");
        assert!(built.intersects(backends(None)), "no backend to draw with: {built:?}");
    }
}
