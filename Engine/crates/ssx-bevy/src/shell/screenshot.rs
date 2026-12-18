pub mod record;

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::prelude::{
    App, AppExit, Commands, Image, IntoScheduleConfigs, Mesh3d, MessageWriter, On, Plugin, Query, Res, ResMut,
    Resource, Startup, Time, Update, Virtual, With, error, info, warn,
};
use bevy::render::render_resource::{CachedPipelineState, PipelineCache, PipelineDescriptor};
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::render::{ExtractSchedule, MainWorld, RenderApp, RenderPlugin};
use bevy::time::TimeUpdateStrategy;

const MAX_WAIT_FRAMES: u32 = 1200;
const UP_FRAMES: u32 = 30;
const SETTLE_FRAMES: u32 = 3;
pub const FIXED_FRAME: Duration = Duration::from_nanos(1_000_000_000 / 30);

pub struct AutoScreenshotPlugin {
    pub path: PathBuf,
    pub frames: u32,
}

impl Plugin for AutoScreenshotPlugin {
    fn build(&self, app: &mut App) {
        if fixed_clock() {
            info!(
                "screenshot: the fixed clock (SSX_SHOT_CLOCK=fixed): standing until the scene is up, then 1/30 s a frame"
            );
            app.insert_resource(TimeUpdateStrategy::ManualDuration(FIXED_FRAME))
                .init_resource::<FixedShotClock>()
                .add_systems(Startup, |mut time: ResMut<Time<Virtual>>| time.pause());
        }
        app.insert_resource(AutoScreenshot {
            path: self.path.clone(),
            frames: self.frames,
            ready_frames: 0,
            elapsed_frames: 0,
            up_since: None,
            requested: false,
        })
        .init_resource::<PipelinesReady>()
        .init_resource::<PipelinesWaiting>()
        .add_systems(Update, request_screenshot.after(crate::ride::RideStepSet));
        app.sub_app_mut(RenderApp).add_systems(ExtractSchedule, report_pipelines);
    }
}

#[derive(Resource)]
struct AutoScreenshot {
    path: PathBuf,
    frames: u32,
    ready_frames: u32,
    elapsed_frames: u32,
    up_since: Option<u32>,
    requested: bool,
}

#[derive(Resource, Default)]
pub struct FixedShotClock {
    pub ride: bool,
    pub ride_done: bool,
}

pub fn fixed_clock() -> bool {
    crate::render::post::env_is("SSX_SHOT_CLOCK", "fixed")
}

// PORT(choice): on a fixed clock Bevy creates a render or compute pipeline in the frame that first needs it
// (`synchronous_pipeline_compilation`), not on its worker threads. There it was ready frames later as the machine's
// load fell, and the frames between drew without what it draws: alps0101 drop 1, a fixed-clock ride of 90 steps from
// frame 2, six runs: the GPU culling's, the particles' and the shadow casters' pipelines compiled until frame 7 to 26
// and again from frame 47 for 2 to 10 frames, the player shadow query read the shadow map without its casters (1.0,
// lit) until the query of frame 4 to 12 and the spray was stamped with it, and 20 runs drew 4 pictures that differ in
// the spray behind the rider. On the wall clock they compile on the workers as before (a frame without the new mesh
// rather than a frame's stall). The console's shaders were compiled for the disc; a draw drew in its first frame.
pub fn on_fixed_clock(plugin: RenderPlugin) -> RenderPlugin {
    RenderPlugin { synchronous_pipeline_compilation: true, ..plugin }
}

#[derive(Resource, Default)]
pub struct PipelinesReady(pub bool);

#[derive(Resource, Default)]
pub struct PipelinesWaiting(pub Vec<String>);

fn report_pipelines(mut main_world: ResMut<MainWorld>, pipelines: Res<PipelineCache>) {
    let waiting: Vec<usize> = pipelines.waiting_pipelines().collect();
    if let Some(mut ready) = main_world.get_resource_mut::<PipelinesReady>() {
        ready.0 = waiting.is_empty();
    }
    let Some(mut out) = main_world.get_resource_mut::<PipelinesWaiting>() else { return };
    if waiting.is_empty() && out.0.is_empty() {
        return;
    }
    let all: Vec<_> = pipelines.pipelines().collect();
    out.0 = waiting.iter().filter_map(|&id| all.get(id).map(|p| describe_pipeline(id, p))).collect();
}

fn describe_pipeline(id: usize, p: &bevy::render::render_resource::CachedPipeline) -> String {
    let state = match &p.state {
        CachedPipelineState::Queued => "queued".to_string(),
        CachedPipelineState::Creating(_) => "creating".to_string(),
        CachedPipelineState::Ok(_) => "ok".to_string(),
        CachedPipelineState::Err(e) => format!("error: {e}"),
    };
    match &p.descriptor {
        PipelineDescriptor::RenderPipelineDescriptor(d) => {
            let fragment = d.fragment.as_ref().map(|f| (f.shader.path().map(|p| p.to_string()), f.shader.id()));
            format!(
                "#{id} render {:?}: vertex {:?} ({:?}), fragment {fragment:?}, {} vertex defs — {state}",
                d.label.as_deref().unwrap_or("-"),
                d.vertex.shader.path().map(|p| p.to_string()),
                d.vertex.shader.id(),
                d.vertex.shader_defs.len(),
            )
        }
        PipelineDescriptor::ComputePipelineDescriptor(d) => format!(
            "#{id} compute {:?}: {:?} ({:?}) — {state}",
            d.label.as_deref().unwrap_or("-"),
            d.shader.path().map(|p| p.to_string()),
            d.shader.id(),
        ),
        PipelineDescriptor::MeshPipelineDescriptor(d) => {
            let fragment = d.fragment.as_ref().map(|f| (f.shader.path().map(|p| p.to_string()), f.shader.id()));
            format!(
                "#{id} mesh {:?}: mesh {:?} ({:?}), fragment {fragment:?}, {} mesh defs — {state}",
                d.label.as_deref().unwrap_or("-"),
                d.mesh.shader.path().map(|p| p.to_string()),
                d.mesh.shader.id(),
                d.mesh.shader_defs.len(),
            )
        }
    }
}

fn request_screenshot(
    mut commands: Commands,
    mut shot: ResMut<AutoScreenshot>,
    (clock, mut time): (Option<Res<FixedShotClock>>, ResMut<Time<Virtual>>),
    pipelines_ready: Res<PipelinesReady>,
    waiting: Res<PipelinesWaiting>,
    meshes: Query<(), With<Mesh3d>>,
    diagnostics: Res<DiagnosticsStore>,
) {
    if shot.requested {
        return;
    }
    shot.elapsed_frames += 1;
    let before = shot.ready_frames;
    let drawn = pipelines_ready.0 && !meshes.is_empty() && !crate::render::hooks::runtime::composing();
    shot.ready_frames = if drawn { shot.ready_frames + 1 } else { 0 };
    let up_frames = UP_FRAMES.min(shot.frames);
    if shot.up_since.is_none() && shot.ready_frames >= up_frames {
        shot.up_since = Some(shot.elapsed_frames - up_frames);
    }
    if clock.as_deref().is_some_and(|c| !c.ride) {
        if shot.up_since.is_some() && shot.ready_frames > 0 {
            time.unpause();
        } else {
            time.pause();
        }
    }
    if before >= UP_FRAMES && shot.ready_frames == 0 {
        info!(
            "screenshot: a pipeline compiles at frame {} after {before} fully drawn frames: {:?}",
            shot.elapsed_frames, waiting.0
        );
    }

    let counted = counted(&shot, clock.as_deref());
    let timed_out = shot.elapsed_frames >= shot.frames.saturating_add(MAX_WAIT_FRAMES);
    if (counted < shot.frames || shot.ready_frames < SETTLE_FRAMES.min(shot.frames)) && !timed_out {
        return;
    }
    if timed_out {
        warn!(
            "Render pipelines still compiling {MAX_WAIT_FRAMES} frames after the {} asked for; capturing anyway ({} \
             fully drawn frames in a row; waiting: {:?})",
            shot.frames, shot.ready_frames, waiting.0
        );
    }
    info!("Capturing screenshot at frame {}", shot.elapsed_frames);
    if let Some(ms) = diagnostics.get(&FrameTimeDiagnosticsPlugin::FRAME_TIME).and_then(|d| d.average()) {
        info!("Frame time before capture: {ms:.2} ms average ({:.0} fps)", 1000.0 / ms);
    }
    shot.requested = true;

    let path = shot.path.clone();
    commands.spawn(Screenshot::primary_window()).observe(
        move |captured: On<ScreenshotCaptured>, mut exit: MessageWriter<AppExit>| {
            let status = save_png(captured.image.clone(), &path);
            exit.write(match status {
                Ok(()) => {
                    info!("Screenshot saved to {}", path.display());
                    AppExit::Success
                }
                Err(e) => {
                    error!("Saving the screenshot failed: {e:#}");
                    AppExit::error()
                }
            });
        },
    );
}

// PORT(choice): a screenshot ride on the fixed clock is captured at its last step's frame (once the frame and the two
// before it are fully drawn), not `--frames` frames after the first lasting run of fully drawn frames: the ride starts
// at the first frame without a pipeline compiling, and pipelines that compiled in the first 30 frames moved that run
// later, so the capture came 4 to 117 frames after the ride's last step (newzeal0904 drop 3, 60 steps, 18 runs). The
// particles update in each of those frames with no time (`Lynx_Manager_Update` 0x82BBCB48 runs every drawn frame, at
// 0x82964D40), and the falling snow's periodic box (`Lynx_PeriodicBox_Operate` 0x82B9AB48, the game's inverted selects
// for the scalar tail of each 64-chunk; it reads no time) moves those particles on every update: 2 of its 1 486 by 35
// to 173 m an update, so their copies around the camera stood elsewhere, three pictures 61 512 and 63 852 px apart.
// Now 4 of 4 runs capture at frame 61, no update without time before it. The console had no screenshot ride.
fn counted(shot: &AutoScreenshot, clock: Option<&FixedShotClock>) -> u32 {
    match clock {
        Some(c) if c.ride => {
            if c.ride_done {
                shot.frames
            } else {
                0
            }
        }
        _ => shot.up_since.map_or(0, |up| shot.elapsed_frames - up),
    }
}

fn save_png(image: Image, path: &Path) -> Result<()> {
    let rgb = image.try_into_dynamic().context("converting the captured frame")?.to_rgb8();
    rgb.save(path).with_context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot(frames: u32, elapsed: u32, up_since: Option<u32>) -> AutoScreenshot {
        AutoScreenshot {
            path: PathBuf::new(),
            frames,
            ready_frames: 0,
            elapsed_frames: elapsed,
            up_since,
            requested: false,
        }
    }

    #[test]
    fn a_ride_on_the_fixed_clock_is_captured_at_its_last_step() {
        assert_eq!(counted(&shot(60, 110, Some(40)), None), 70);
        assert_eq!(counted(&shot(60, 110, None), None), 0);
        assert_eq!(counted(&shot(60, 110, Some(40)), Some(&FixedShotClock { ride: false, ride_done: false })), 70);
        let riding = FixedShotClock { ride: true, ride_done: false };
        assert_eq!(counted(&shot(60, 110, Some(40)), Some(&riding)), 0);
        let done = FixedShotClock { ride: true, ride_done: true };
        assert_eq!(counted(&shot(60, 62, Some(40)), Some(&done)), 60);
        assert_eq!(counted(&shot(60, 62, None), Some(&done)), 60);
    }

    #[test]
    fn the_fixed_clock_s_renderer_creates_pipelines_in_their_frame_and_keeps_the_rest() {
        let plugin =
            on_fixed_clock(RenderPlugin { debug_flags: bevy::render::RenderDebugFlags::all(), ..Default::default() });
        assert!(plugin.synchronous_pipeline_compilation);
        assert_eq!(plugin.debug_flags, bevy::render::RenderDebugFlags::all());
        assert!(!RenderPlugin::default().synchronous_pipeline_compilation, "the wall clock's: on the workers");
    }
}
