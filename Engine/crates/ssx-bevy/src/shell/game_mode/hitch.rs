//! The hitch log: a frame that takes much longer than the ones around it is written to the log with where the game
//! was and what was going on then (shaders being built, the rider showcase's riders loading or arriving), so a
//! stutter can be traced afterwards. A level's first seconds are also summed up second by second (`ride start:`).

use std::sync::atomic::Ordering;

use bevy::prelude::{
    ButtonInput, Camera, Camera3d, GlobalTransform, KeyCode, Query, Res, ResMut, Resource, Time, With, info,
};
use bevy::time::Real;

use super::showcase::{SPAWNED_LAST_FRAME, ShowcaseState};
use super::{GameUiRes, Shell, Stage};

/// A frame this long (seconds) or longer is a hitch.
const HITCH_SECS: f32 = 0.05;
/// The game's first seconds (the window and the first screens being made): not logged.
const START_SECS: f64 = 3.0;
/// At most this many hitches logged a minute (a long stall is a run of them).
const PER_MINUTE: u32 = 30;
/// A level's first seconds (the helicopter, the drop and the start of the run): their frames summed up second by
/// second, so a slow start shows even when no single frame is a hitch.
const RIDE_REPORT_SECS: f64 = 20.0;
/// A frame this long (seconds) or longer counts as slow in that summary (under 50 frames a second).
const SLOW_SECS: f32 = 0.02;

/// Where the last whole frame's time went (milliseconds): the main world's schedules (`First` to `PreUpdate`, on to the
/// fixed steps, to `Update`, to `PostUpdate`, to `Last`) and the wait from `Last` to the next frame (handing the frame
/// to the render world and waiting on it and the GPU), marked by `mark::<K>` in each schedule.
#[derive(Resource, Default)]
pub struct FrameParts {
    marks: [Option<std::time::Instant>; 6],
    last: [f32; 6],
    second: [f32; 6],
}

const PART_NAMES: [&str; 6] = ["first", "pre-update", "fixed", "update", "post-update", "render wait"];

pub(super) fn mark<const K: usize>(mut parts: ResMut<FrameParts>) {
    let now = std::time::Instant::now();
    if K == 0 {
        let m = parts.marks;
        let mut last = [0.0; 6];
        for k in 0..6 {
            let next = if k == 5 { Some(now) } else { m[k + 1] };
            if let (Some(a), Some(b)) = (m[k], next) {
                last[k] = b.saturating_duration_since(a).as_secs_f32() * 1000.0;
            }
        }
        parts.last = last;
        for k in 0..6 {
            parts.second[k] += last[k];
        }
        parts.marks = [None; 6];
    }
    parts.marks[K] = Some(now);
}

fn parts_text(ms: &[f32; 6], n: f32) -> String {
    PART_NAMES.iter().zip(ms).map(|(name, t)| format!("{name} {:.1}", t / n.max(1.0))).collect::<Vec<_>>().join(", ")
}

/// Pipelines (shaders) the GPU is still building, as the render world saw them last frame.
#[derive(Resource, Default)]
pub struct PipelinesWaiting(pub usize);

#[derive(Resource, Default)]
pub(super) struct HitchLog {
    minute: f64,
    logged: u32,
    stage: Option<Stage>,
    stage_since: f64,
    second: u32,
    frames: Vec<f32>,
}

fn ride_second(second: u32, frames: &[f32], parts: &mut FrameParts) {
    let n = frames.len().max(1) as f32;
    let average = frames.iter().sum::<f32>() / n;
    let worst = frames.iter().copied().fold(0.0, f32::max);
    let slow = frames.iter().filter(|&&f| f >= SLOW_SECS).count();
    info!(
        "ride start: second {second}: {} frames, {:.1} ms average, {:.0} ms worst, {slow} over {:.0} ms; per frame (ms): {}",
        frames.len(),
        average * 1000.0,
        worst * 1000.0,
        SLOW_SECS * 1000.0,
        parts_text(&parts.second, frames.len() as f32),
    );
}

pub(super) fn hitch_log(
    mut log: ResMut<HitchLog>,
    time: Res<Time<Real>>,
    shell: Res<Shell>,
    ui: Res<GameUiRes>,
    showcase: Res<ShowcaseState>,
    pipelines: Res<PipelinesWaiting>,
    mut parts: ResMut<FrameParts>,
) {
    let spawned = SPAWNED_LAST_FRAME.swap(0, Ordering::Relaxed);
    let now = time.elapsed_secs_f64();
    if log.stage != Some(shell.stage) {
        log.stage = Some(shell.stage);
        log.stage_since = now;
        log.second = 0;
        log.frames.clear();
    }
    let dt = time.delta_secs();
    if shell.stage == Stage::Level && log.stage_since >= START_SECS {
        let t = now - log.stage_since;
        if t < RIDE_REPORT_SECS {
            let second = t as u32;
            if second != log.second && !log.frames.is_empty() {
                ride_second(log.second, &log.frames, &mut parts);
                log.frames.clear();
                parts.second = [0.0; 6];
            }
            log.second = second;
            log.frames.push(dt);
        } else if !log.frames.is_empty() {
            ride_second(log.second, &log.frames, &mut parts);
            log.frames.clear();
        }
    }
    if log.frames.is_empty() {
        parts.second = [0.0; 6];
    }
    if dt < HITCH_SECS || now < START_SECS {
        return;
    }
    if now - log.minute >= 60.0 {
        log.minute = now;
        log.logged = 0;
    }
    if log.logged >= PER_MINUTE {
        return;
    }
    log.logged += 1;
    let screen = ui.0.fe.as_ref().map_or(0, |fe| fe.screen);
    info!(
        "hitch: a {:.0} ms frame ({:?} for {:.1} s, screen {screen:#x}); shaders building {}, showcase riders loading {}, \
         put in the world {spawned}; the frame before it (ms): {}",
        dt * 1000.0,
        shell.stage,
        now - log.stage_since,
        pipelines.0,
        showcase.loading(),
        parts_text(&parts.last, 1.0),
    );
}

/// A test peak aid (the `hidden-maps` mod): End in a level writes where the camera is and where it looks to the log
/// (`spot marked:`), so a broken spot seen on a test track can be found and fixed afterwards.
pub(super) fn mark_spot(
    keys: Res<ButtonInput<KeyCode>>,
    shell: Res<Shell>,
    cameras: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
) {
    if shell.stage != Stage::Level
        || !keys.just_pressed(KeyCode::End)
        || !ssx_assets::content::data::dev_peak::enabled()
    {
        return;
    }
    for (camera, at) in &cameras {
        if !camera.is_active {
            continue;
        }
        let (p, f) = (at.translation(), at.forward());
        info!(
            "spot marked: camera at ({:.1}, {:.1}, {:.1}) looking ({:.2}, {:.2}, {:.2})",
            p.x, p.y, p.z, f.x, f.y, f.z
        );
    }
}
