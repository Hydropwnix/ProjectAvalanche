use bevy::asset::RenderAssetUsages;
use bevy::camera::{Hdr, RenderTarget};
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::image::Image;
use bevy::prelude::*;
use bevy::render::render_resource::{
    Extent3d, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureViewDescriptor,
};
use bevy::render::renderer::RenderDevice;
use bevy::ui::IsDefaultUiCamera;
use bevy::window::{PrimaryWindow, WindowRef};
use ssx_config::port_options::ResolutionScale;

use super::RenderScale;
use ssx_bevy_render::post::GamePostCamera;
use ssx_bevy_render::post::fsr::{FsrUpscale, RCAS_SHARPNESS_STOPS, SCENE_FORMAT, ScaledScene};

#[derive(Resource)]
pub struct SceneScale {
    pub scale: ResolutionScale,
    image: Option<(Handle<Image>, UVec2)>,
    logged: Option<(ResolutionScale, UVec2)>,
    tried: (UVec2, u32, [Option<bool>; 2]),
}

impl SceneScale {
    pub fn new(scale: ResolutionScale) -> SceneScale {
        SceneScale { scale, image: None, logged: None, tried: (UVec2::ZERO, 0, [None; 2]) }
    }
}

#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SupersamplingHolds(pub [bool; 2]);

pub(super) fn register(app: &mut App, scale: ResolutionScale) {
    app.insert_resource(SceneScale::new(scale))
        .insert_resource(SupersamplingHolds([true; 2]))
        .add_systems(Update, follow.after(super::render_scale::Retarget));
}

// PORT(choice): a supersampling step is drawn only when the card holds it: no side of the scene longer than the
// device's `max_texture_dimension_2d` (the adapter's own limit, which Bevy creates the device with), and its targets
// allocated once beforehand inside an out-of-memory error scope (TARGET_BYTES_PER_PIXEL bytes a scene pixel as textures
// of the scene's size, freed at once; tried again when the screen's size or that largest side changes), so a step too
// large draws the scene at native and the Options say so instead of a validation error or a renderer stopped for
// memory. The 64 bytes: wgpu's allocator report (`SSX_GPU_ALLOC_LOG=1`, Vulkan on Intel Arc, SMAA Ultra, 200 % of 1920
// × 1080, a 3840 × 2160 scene) lists 430.5 MiB of scene-sized targets (the two Rgba16Float main textures 8 bytes a
// pixel each; the depth, the prepass depth and the mid-ground depth about 4.1 each; the post frame, its anti-aliased
// copy, SMAA's weights, the particles' full depth and the scaled scene's image 4 each; SMAA's edges 2; the particles'
// three half-size targets 1 each), 54.4 bytes a pixel, plus SMAA's Stencil8 (not among the listed allocations: 1 to 4)
// and the TOPOGRID's Rgb10a2Unorm normal prepass while the goggles' grid is on (4): at most 62.4. The console rendered
// at 1280 × 720 with no supersampling.
const TARGET_BYTES_PER_PIXEL: u64 = 64;

fn memory_holds(device: &RenderDevice, size: UVec2) -> Result<(), String> {
    let descriptor = TextureDescriptor {
        label: Some("ssx_supersample_memory_check"),
        size: Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba16Float,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    };
    let scope = device.wgpu_device().push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let textures: Vec<_> =
        (0..TARGET_BYTES_PER_PIXEL.div_ceil(8)).map(|_| device.create_texture(&descriptor)).collect();
    drop(textures.iter().map(|t| t.create_view(&TextureViewDescriptor::default())).collect::<Vec<_>>());
    let error = bevy::tasks::block_on(scope.pop());
    for t in &textures {
        t.destroy();
    }
    error.map_or(Ok(()), |e| Err(e.to_string()))
}

fn holds(state: &mut SceneScale, device: Option<&RenderDevice>, screen: UVec2, drawn: bool) -> [bool; 2] {
    let Some(device) = device else { return [true; 2] };
    let max_side = device.limits().max_texture_dimension_2d;
    if (state.tried.0, state.tried.1) != (screen, max_side) {
        state.tried = (screen, max_side, [None; 2]);
    }
    let steps = [ResolutionScale::Supersampling200, ResolutionScale::Supersampling133];
    let mut held = [true; 2];
    for (i, step) in steps.into_iter().enumerate() {
        if !step.fits((screen.x, screen.y), max_side) {
            held[i] = false;
            continue;
        }
        if drawn && state.scale == step && state.tried.2[i].is_none() {
            let (w, h) = step.render_size((screen.x, screen.y));
            let tried = memory_holds(device, UVec2::new(w, h));
            if let Err(e) = &tried {
                warn!("display: {step} at {w}x{h} does not fit the graphics card's memory ({e}): the scene at native");
            }
            state.tried.2[i] = Some(tried.is_ok());
        }
        held[i] = state.tried.2[i] != Some(false);
    }
    held
}

fn scene_image(size: UVec2) -> Image {
    let extent = Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 };
    let mut image = Image::new_uninit(extent, TextureDimension::D2, SCENE_FORMAT, RenderAssetUsages::RENDER_WORLD);
    image.texture_descriptor.usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
    image
}

#[derive(Component)]
pub struct ScaledSceneUi;

type SceneCameras<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut RenderTarget,
        Option<&'static ScaledScene>,
        Has<IsDefaultUiCamera>,
        Has<ssx_bevy_ui::UiCamera>,
        Has<Hdr>,
        &'static Msaa,
    ),
    (With<GamePostCamera>, Without<ScaledSceneUi>),
>;
type UiCameras<'w, 's> =
    Query<'w, 's, (Entity, Option<&'static FsrUpscale>, Has<IsDefaultUiCamera>), With<ScaledSceneUi>>;

// PORT(choice): at the screen's resolution a level's UI is drawn by its 3-D camera, after its post-processing and
// Bevy's UI, before its output to the screen (`ssx_bevy_ui::gpu`'s pass and the screen fade in its `Core3d` schedule);
// a 2-D camera of its own (order 10, sharing the 3-D camera's main texture) cost the render thread its `Core2d`
// schedule, its 2-D passes and a second output to the screen every frame (Mount Eddie traced: 0.36 ms of the render
// thread's schedule, 0.24 of the pool's command buffers). The UI reads the same finished picture and writes the same
// result, which the 3-D camera's output copies to the screen as the 2-D camera's did. A scaled scene still has one: it
// brings the scene up to the screen's resolution and draws the UI there. Bevy's cameras are the port's engine; the
// console drew its UI into its back buffer after the scene.
fn follow(
    mut commands: Commands,
    mut state: ResMut<SceneScale>,
    render: Res<RenderScale>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut images: ResMut<Assets<Image>>,
    mut scenes: SceneCameras,
    (uis, device, mut held): (UiCameras, Option<Res<RenderDevice>>, ResMut<SupersamplingHolds>),
) {
    let Ok(window) = windows.single() else { return };
    let screen = if render.enabled { render.size } else { window.physical_size() };
    let ui_camera = uis.iter().next();
    let Some((cam, mut target, scaled_scene, scene_default_ui, scene_ui, hdr, msaa)) = scenes.iter_mut().next() else {
        held.set_if_neq(SupersamplingHolds(holds(&mut state, device.as_deref(), screen, false)));
        drop_image(&mut state, &mut images);
        return;
    };
    let was_scaled = scaled_scene.is_some();
    let has_ui = scene_ui || ui_camera.is_some();
    let drawable = state.scale.factor().is_some() && has_ui && screen.min_element() > 0;
    let now = holds(&mut state, device.as_deref(), screen, drawable);
    held.set_if_neq(SupersamplingHolds(now));
    let unheld = match state.scale {
        ResolutionScale::Supersampling200 => !now[0],
        ResolutionScale::Supersampling133 => !now[1],
        _ => false,
    };
    let scaled = drawable && !unheld;
    if !scaled {
        if was_scaled {
            *target = if render.enabled {
                RenderTarget::Image(render.image.clone().into())
            } else {
                RenderTarget::Window(WindowRef::Primary)
            };
            commands.entity(cam).remove::<ScaledScene>();
            info!("display: the 3-D scene at the screen's resolution ({}x{}), not scaled", screen.x, screen.y);
        }
        if let Some((ui_cam, _, ui_default)) = ui_camera {
            commands.entity(ui_cam).despawn();
            commands.entity(cam).insert(ssx_bevy_ui::UiCamera);
            if ui_default {
                commands.entity(cam).insert(IsDefaultUiCamera);
            }
        }
        state.logged = None;
        drop_image(&mut state, &mut images);
        return;
    }
    let (w, h) = state.scale.render_size((screen.x, screen.y));
    let size = UVec2::new(w, h);
    let handle = match &state.image {
        Some((handle, s)) if *s == size => handle.clone(),
        _ => {
            let handle = images.add(scene_image(size));
            if let Some((old, _)) = state.image.replace((handle.clone(), size)) {
                images.remove(&old);
            }
            handle
        }
    };
    if target.as_image() != Some(&handle) {
        *target = RenderTarget::Image(handle.clone().into());
    }
    if scaled_scene.map(|s| s.screen) != Some(screen) {
        commands.entity(cam).insert(ScaledScene { screen });
    }
    let fsr = FsrUpscale { input: handle, sharpness: RCAS_SHARPNESS_STOPS };
    match ui_camera {
        Some((ui_cam, current, ui_default)) => {
            if current.is_none_or(|f| f.input != fsr.input) {
                commands.entity(ui_cam).insert(fsr);
            }
            if scene_default_ui && !ui_default {
                commands.entity(cam).remove::<IsDefaultUiCamera>();
                commands.entity(ui_cam).insert(IsDefaultUiCamera);
            }
        }
        None => {
            let mut ui_cam = commands.spawn((
                Camera2d,
                Camera { order: 10, clear_color: ClearColorConfig::None, ..default() },
                Tonemapping::None,
                DebandDither::Disabled,
                *msaa,
                ssx_bevy_ui::UiCamera,
                ScaledSceneUi,
                fsr,
            ));
            if hdr {
                ui_cam.insert(Hdr);
            }
            if scene_default_ui {
                ui_cam.insert(IsDefaultUiCamera);
                commands.entity(cam).remove::<IsDefaultUiCamera>();
            }
            commands.entity(cam).remove::<ssx_bevy_ui::UiCamera>();
        }
    }
    if state.logged != Some((state.scale, size)) {
        state.logged = Some((state.scale, size));
        let way = if state.scale.supersampled() { "a box filter" } else { "FSR 1" };
        info!(
            "display: the 3-D scene at {}x{} ({}), {way} to the screen's {}x{}",
            size.x, size.y, state.scale, screen.x, screen.y
        );
    }
}

fn drop_image(state: &mut SceneScale, images: &mut Assets<Image>) {
    if let Some((old, _)) = state.image.take() {
        images.remove(&old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_levels_ui_moves_to_the_scaled_scenes_camera_and_back() {
        let mut app = App::new();
        app.insert_resource(Assets::<Image>::default()).insert_resource(RenderScale::off());
        register(&mut app, ResolutionScale::Quality);
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        let cam = app
            .world_mut()
            .spawn((Camera3d::default(), GamePostCamera, Hdr, Msaa::Off, ssx_bevy_ui::UiCamera, IsDefaultUiCamera))
            .id();
        let ui_cameras = |w: &mut World| w.query_filtered::<Entity, With<ScaledSceneUi>>().iter(w).collect::<Vec<_>>();

        app.update();
        let w = app.world_mut();
        let scaled = ui_cameras(w);
        assert_eq!(scaled.len(), 1);
        let ui_cam = w.entity(scaled[0]);
        let fsr = ui_cam.get::<FsrUpscale>().expect("the scaled scene's FSR");
        assert!(
            ui_cam.contains::<ssx_bevy_ui::UiCamera>()
                && ui_cam.contains::<IsDefaultUiCamera>()
                && ui_cam.contains::<Hdr>()
        );
        assert_eq!(ui_cam.get::<Msaa>(), Some(&Msaa::Off));
        assert_eq!(ui_cam.get::<Camera>().map(|c| c.order), Some(10));
        let scene = w.entity(cam);
        assert!(!scene.contains::<ssx_bevy_ui::UiCamera>() && !scene.contains::<IsDefaultUiCamera>());
        assert!(scene.contains::<ScaledScene>());
        assert_eq!(scene.get::<RenderTarget>().and_then(|t| t.as_image()), Some(&fsr.input));
        let size = w.resource::<Assets<Image>>().get(&fsr.input).map(|i| i.size());
        assert_eq!(size, Some(UVec2::new(853, 480)), "1280 × 720 ÷ 1.5");

        app.update();
        assert_eq!(ui_cameras(app.world_mut()), scaled);

        app.world_mut().resource_mut::<SceneScale>().scale = ResolutionScale::Native;
        app.update();
        let w = app.world_mut();
        assert!(ui_cameras(w).is_empty() && w.get_entity(scaled[0]).is_err());
        let scene = w.entity(cam);
        assert!(scene.contains::<ssx_bevy_ui::UiCamera>() && scene.contains::<IsDefaultUiCamera>());
        assert!(!scene.contains::<ScaledScene>());
        assert!(matches!(scene.get::<RenderTarget>(), Some(RenderTarget::Window(WindowRef::Primary))));
        assert!(w.resource::<Assets<Image>>().is_empty(), "the scaled image dropped");
    }
}
