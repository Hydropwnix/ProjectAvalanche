use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bevy::ecs::entity::EntityHashSet;
use bevy::prelude::*;
use bevy::render::error_handler::{ErrorType, RenderError};
use bevy::render::view::{ExtractedWindow, SurfaceData, create_surfaces, prepare_windows};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};
use bevy::window::RawHandleWrapper;
use wgpu::wgc::present::{ConfigureSurfaceError, SurfaceError};

mod fail;

pub struct SurfaceGuardPlugin;

impl Plugin for SurfaceGuardPlugin {
    fn build(&self, app: &mut App) {
        let report = SurfaceReport::default();
        app.insert_resource(report.clone());
        let Some(render) = app.get_sub_app_mut(RenderApp) else { return };
        // PORT(choice): a window's new surface draws nothing in the frame it was made in: it is taken out of the
        // window after Bevy's `create_surfaces` and given back in the next frame once the renderer's error handler has
        // seen the frame (its error comes at the next extract), so no image is taken from a surface whose first
        // configure failed (wgpu 30.0.2 panics there; a player's DX12 log, `CreateSwapChainForHwnd` 0x887A0001, ended
        // the game so). One frame per new surface: at the start (the window still hidden) and after a surface was made
        // again. Engine mechanics: the console's renderer had one fixed display.
        render
            .insert_resource(report)
            .init_resource::<SurfaceGuard>()
            .add_systems(ExtractSchedule, extract_asked)
            .add_systems(
                Render,
                (
                    settle.after(RenderSystems::ExtractCommands).before(create_surfaces),
                    hold_new.after(create_surfaces).before(prepare_windows),
                ),
            );
        fail::register(app);
    }
}

#[derive(Resource, Clone, Default)]
pub struct SurfaceReport(Arc<AtomicU32>);

impl SurfaceReport {
    pub fn passed(&self) -> u32 {
        self.0.load(Ordering::Acquire)
    }

    fn pass(&self) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
}

#[derive(Resource)]
pub struct SurfaceRecovery {
    noted: u32,
    asked: u32,
    open: bool,
}

impl Default for SurfaceRecovery {
    fn default() -> Self {
        SurfaceRecovery { noted: 0, asked: 0, open: true }
    }
}

impl SurfaceRecovery {
    pub fn note(&mut self) {
        self.noted = self.noted.saturating_add(1);
    }

    pub fn take_noted(&mut self) -> u32 {
        std::mem::take(&mut self.noted)
    }

    pub fn ask_new_surfaces(&mut self) {
        self.asked = self.asked.wrapping_add(1);
    }

    pub fn open(&self) -> bool {
        self.open
    }

    pub fn set_open(&mut self, open: bool) {
        self.open = open;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceFailure {
    Configure,
    NotConfigured,
}

pub fn surface_failure(error: &RenderError) -> Option<SurfaceFailure> {
    if error.ty != ErrorType::Validation {
        return None;
    }
    let source: &(dyn std::error::Error + Send + Sync) = &***error.source.as_ref()?;
    let context = source.downcast_ref::<wgpu::wgc::error::ContextError>()?;
    let inner: &(dyn std::error::Error + Send + Sync) = &*context.source;
    if let Some(e) = inner.downcast_ref::<ConfigureSurfaceError>() {
        return (!matches!(e, ConfigureSurfaceError::Device(_))).then_some(SurfaceFailure::Configure);
    }
    matches!(inner.downcast_ref::<SurfaceError>(), Some(SurfaceError::NotConfigured))
        .then_some(SurfaceFailure::NotConfigured)
}

pub fn note_failure(render: &mut World) -> bool {
    let Some(mut guard) = render.get_resource_mut::<SurfaceGuard>() else { return false };
    guard.failed = true;
    true
}

#[derive(Resource, Default)]
pub(crate) struct SurfaceGuard {
    held: Vec<(Entity, SurfaceData)>,
    passed: EntityHashSet,
    failed: bool,
    waiting: Vec<(Entity, RawHandleWrapper)>,
    asked: u32,
    ask_due: bool,
}

fn extract_asked(mut guard: ResMut<SurfaceGuard>, recovery: Extract<Option<Res<SurfaceRecovery>>>) {
    if newly_asked(recovery.as_ref().map(|r| r.asked), &mut guard.asked) {
        guard.ask_due = true;
    }
}

fn newly_asked(now: Option<u32>, seen: &mut u32) -> bool {
    match now {
        Some(n) if n != *seen => {
            *seen = n;
            true
        }
        _ => false,
    }
}

fn settle(world: &mut World) {
    world.resource_scope(|world, mut guard: Mut<SurfaceGuard>| {
        let held = std::mem::take(&mut guard.held);
        if std::mem::take(&mut guard.failed) {
            let mut gone: Vec<Entity> = held.into_iter().map(|(e, _)| e).collect();
            let attached: Vec<Entity> = world.query_filtered::<Entity, With<SurfaceData>>().iter(world).collect();
            for e in attached {
                let mut entity = world.entity_mut(e);
                if let Some(mut window) = entity.get_mut::<ExtractedWindow>() {
                    window.swap_chain_texture = None;
                    window.swap_chain_texture_view = None;
                }
                entity.remove::<SurfaceData>();
                guard.passed.remove(&e);
                gone.push(e);
            }
            for e in gone {
                if let Some(handle) = world.get_entity_mut(e).ok().and_then(|mut w| w.take::<RawHandleWrapper>()) {
                    guard.waiting.push((e, handle));
                }
            }
            warn!("render: the window's surface failed: it is dropped; the window waits for a new one");
        } else {
            let report = world.resource::<SurfaceReport>().clone();
            for (e, data) in held {
                if let Ok(mut entity) = world.get_entity_mut(e)
                    && entity.contains::<ExtractedWindow>()
                {
                    entity.insert(data);
                    guard.passed.insert(e);
                    report.pass();
                }
            }
        }
        if std::mem::take(&mut guard.ask_due) {
            for (e, handle) in std::mem::take(&mut guard.waiting) {
                if let Ok(mut entity) = world.get_entity_mut(e)
                    && entity.contains::<ExtractedWindow>()
                {
                    entity.insert(handle);
                    info!("render: a new surface for the window");
                }
            }
        }
    });
}

fn hold_new(world: &mut World) {
    world.resource_scope(|world, mut guard: Mut<SurfaceGuard>| {
        let fresh: Vec<Entity> = world
            .query_filtered::<Entity, With<SurfaceData>>()
            .iter(world)
            .filter(|e| !guard.passed.contains(e))
            .collect();
        for e in fresh {
            if let Some(data) = world.entity_mut(e).take::<SurfaceData>() {
                guard.held.push((e, data));
            }
        }
        guard.passed.retain(|e| world.get::<SurfaceData>(*e).is_some());
    });
}

#[cfg(test)]
mod tests {
    use bevy::render::error_handler::WgpuErrorSource;
    use wgpu::wgc::device::DeviceError;
    use wgpu::wgc::error::ContextError;

    use super::*;

    fn error(ty: ErrorType, fn_ident: &'static str, source: wgpu::wgc::error::ContextErrorSource) -> RenderError {
        let context = ContextError { fn_ident, source, label: String::new() };
        RenderError { ty, description: context.to_string(), source: Some(WgpuErrorSource::new(Box::new(context))) }
    }

    #[test]
    fn a_failed_configure_and_an_unconfigured_surface_are_surface_failures() {
        let configure = |e: ConfigureSurfaceError| error(ErrorType::Validation, "Surface::configure", Box::new(e));
        assert_eq!(surface_failure(&configure(ConfigureSurfaceError::InvalidSurface)), Some(SurfaceFailure::Configure));
        let large = ConfigureSurfaceError::TooLarge { width: 18000, height: 1500, max_texture_dimension_2d: 16384 };
        assert_eq!(surface_failure(&configure(large)), Some(SurfaceFailure::Configure));
        assert_eq!(surface_failure(&configure(ConfigureSurfaceError::GpuWaitTimeout)), Some(SurfaceFailure::Configure));
        let unconfigured =
            error(ErrorType::Validation, "Surface::get_current_texture_view", Box::new(SurfaceError::NotConfigured));
        assert_eq!(surface_failure(&unconfigured), Some(SurfaceFailure::NotConfigured));
    }

    #[test]
    fn other_errors_are_not_surface_failures() {
        let device = error(
            ErrorType::OutOfMemory,
            "Surface::configure",
            Box::new(ConfigureSurfaceError::Device(DeviceError::OutOfMemory)),
        );
        assert_eq!(surface_failure(&device), None);
        let device = error(
            ErrorType::Validation,
            "Surface::configure",
            Box::new(ConfigureSurfaceError::Device(DeviceError::Lost)),
        );
        assert_eq!(surface_failure(&device), None);
        let acquired =
            error(ErrorType::Validation, "Surface::get_current_texture_view", Box::new(SurfaceError::AlreadyAcquired));
        assert_eq!(surface_failure(&acquired), None);
        let texture = error(ErrorType::Validation, "Device::create_texture", Box::new(std::fmt::Error));
        assert_eq!(surface_failure(&texture), None);
        let bare = RenderError { ty: ErrorType::Validation, description: "In Surface::configure".into(), source: None };
        assert_eq!(surface_failure(&bare), None);
        let lost = RenderError { ty: ErrorType::DeviceLost, description: String::new(), source: None };
        assert_eq!(surface_failure(&lost), None);
    }

    #[test]
    fn the_noted_failures_are_taken_once() {
        let mut r = SurfaceRecovery::default();
        assert!(r.open());
        r.note();
        r.note();
        assert_eq!((r.take_noted(), r.take_noted()), (2, 0));
    }

    #[test]
    fn the_test_switch_reads_its_modes() {
        use ssx_assets::display::WindowMode;
        assert_eq!(fail::parse("exclusive"), Some(vec![WindowMode::Exclusive]));
        assert_eq!(fail::parse("Exclusive, borderless"), Some(vec![WindowMode::Exclusive, WindowMode::Borderless]));
        assert_eq!(fail::parse("windowed"), Some(vec![WindowMode::Windowed]));
        assert_eq!(fail::parse(""), None);
        assert_eq!(fail::parse("exclusive,"), None);
        assert_eq!(fail::parse("fullscreen"), None);
    }

    #[test]
    fn an_ask_is_due_once() {
        let mut r = SurfaceRecovery::default();
        let mut seen = 0;
        assert!(!newly_asked(Some(r.asked), &mut seen), "nothing asked");
        r.ask_new_surfaces();
        assert!(newly_asked(Some(r.asked), &mut seen), "asked");
        assert!(!newly_asked(Some(r.asked), &mut seen), "the same ask is not due again");
        r.ask_new_surfaces();
        r.ask_new_surfaces();
        assert!(newly_asked(Some(r.asked), &mut seen), "two asks in one frame are one");
        assert!(!newly_asked(None, &mut seen), "the viewer: no recovery, nothing due");
    }
}
