use bevy::prelude::*;
use bevy::render::renderer::RenderDevice;
use bevy::render::view::{ExtractedWindow, SurfaceData, create_surfaces};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp};
use bevy::window::{PrimaryWindow, RawHandleWrapper, WindowMode as BevyMode};
use ssx_assets::display::WindowMode;

#[derive(Resource)]
struct FailIn {
    modes: Vec<WindowMode>,
    now: Option<WindowMode>,
    entered: bool,
    restore: Vec<(Entity, u32)>,
}

pub(super) fn parse(v: &str) -> Option<Vec<WindowMode>> {
    let modes: Option<Vec<WindowMode>> = v.split(',').map(|m| WindowMode::parse(m.trim())).collect();
    modes.filter(|m| !m.is_empty())
}

pub(super) fn register(app: &mut App) {
    let Ok(value) = std::env::var("SSX_SURFACE_FAIL") else { return };
    let Some(modes) = parse(&value) else {
        warn!(
            "SSX_SURFACE_FAIL={value:?}: not windowed, borderless, exclusive (comma-separated); the switch stays off"
        );
        return;
    };
    let Some(render) = app.get_sub_app_mut(RenderApp) else { return };
    // PORT(choice): `SSX_SURFACE_FAIL=<modes>` (a test switch; `windowed`, `borderless`, `exclusive`, comma-separated)
    // makes every configure of the window's surface fail while the window is in one of them, and configures it when
    // the window enters one (as a mode change's new size does on Windows; an X server without a window manager keeps
    // the size): that configure is given a width one more than the device's largest texture side, which wgpu-core
    // 30.0.2 refuses
    // (`ConfigureSurfaceError::TooLarge`, the same uncaptured `Surface::configure` error a driver's refusal gives as
    // `InvalidSurface`; on a surface's first configure it leaves it without the error sink, as the player's
    // `CreateSwapChainForHwnd` failure did), so the display's answer to a failed surface runs on a machine whose driver
    // never refuses one. The console had no such switch.
    warn!("SSX_SURFACE_FAIL: the window's surface configures fail in {modes:?} (a test switch)");
    render
        .insert_resource(FailIn { modes, now: None, entered: false, restore: Vec::new() })
        .add_systems(ExtractSchedule, extract_mode)
        .add_systems(
            Render,
            (
                oversize.after(super::settle).before(create_surfaces),
                restore.after(create_surfaces).before(super::hold_new),
            ),
        );
}

fn extract_mode(mut fail: ResMut<FailIn>, windows: Extract<Query<&Window, With<PrimaryWindow>>>) {
    let now = windows.single().ok().map(|w| match w.mode {
        BevyMode::Windowed => WindowMode::Windowed,
        BevyMode::BorderlessFullscreen(_) => WindowMode::Borderless,
        BevyMode::Fullscreen(..) => WindowMode::Exclusive,
    });
    fail.entered = now != fail.now;
    fail.now = now;
}

fn oversize(
    mut fail: ResMut<FailIn>,
    device: Res<RenderDevice>,
    mut windows: Query<(Entity, &mut ExtractedWindow, Has<SurfaceData>), With<RawHandleWrapper>>,
) {
    let Some(mode) = fail.now.filter(|m| fail.modes.contains(m)) else { return };
    let too_wide = device.limits().max_texture_dimension_2d.saturating_add(1);
    let entered = fail.entered;
    for (entity, mut window, configured) in &mut windows {
        if configured && !window.size_changed && !window.present_mode_changed {
            if !entered {
                continue;
            }
            window.size_changed = true;
        }
        warn!(
            "SSX_SURFACE_FAIL: the window's surface configure in {mode:?} is given the width {too_wide} (its own {})",
            window.physical_width
        );
        fail.restore.push((entity, window.physical_width));
        window.physical_width = too_wide;
    }
}

fn restore(mut fail: ResMut<FailIn>, mut windows: Query<&mut ExtractedWindow>) {
    for (entity, width) in std::mem::take(&mut fail.restore) {
        if let Ok(mut window) = windows.get_mut(entity) {
            window.physical_width = width;
        }
    }
}
