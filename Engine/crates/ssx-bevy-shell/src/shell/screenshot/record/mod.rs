pub mod encode;
pub mod map;
pub mod order;
pub mod timeline;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::time::TimeUpdateStrategy;
use bevy::window::PrimaryWindow;

use encode::Encoder;
use map::{MapWriter, Row};
use order::Order;
use ssx_bevy_audio::music::stats;
use timeline::{Placed, Timeline};

pub const FRAME_RATES: [u32; 2] = [30, 60];
pub const MAX_CRF: u8 = 51;
const MAX_FROM_S: f64 = 86_400.0;
pub const MAX_IN_FLIGHT: u64 = 16;
pub const GIVE_UP_AFTER: u32 = 120;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Clock {
    #[default]
    Fixed,
    Real,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VideoSpec {
    pub path: PathBuf,
    pub fps: u32,
    pub crf: u8,
    pub from_s: f64,
    pub clock: Clock,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recording {
    pub video: Option<VideoSpec>,
    pub map: PathBuf,
}

impl Recording {
    pub fn fixed_clock(&self) -> bool {
        self.video.as_ref().is_some_and(|v| v.clock == Clock::Fixed)
    }

    pub fn from_options(
        video: Option<PathBuf>,
        fps: u32,
        crf: u8,
        from_s: f64,
        clock: Clock,
        map: Option<PathBuf>,
    ) -> Result<Option<Self>, String> {
        if !FRAME_RATES.contains(&fps) {
            return Err(format!("--record-fps {fps}: 30 or 60 (a whole number of frames per 30 Hz ride step)"));
        }
        if crf > MAX_CRF {
            return Err(format!("--record-crf {crf}: 0 (lossless) to {MAX_CRF}"));
        }
        if !(from_s.is_finite() && (0.0..=MAX_FROM_S).contains(&from_s)) {
            return Err(format!("--record-from {from_s}: 0 to {MAX_FROM_S} seconds"));
        }
        let video = video.map(|path| VideoSpec { path, fps, crf, from_s, clock });
        let map = match (map, &video) {
            (Some(m), _) => m,
            (None, Some(v)) => sidecar_of(&v.path),
            (None, None) => return Ok(None),
        };
        if video.as_ref().is_some_and(|v| v.path == map) {
            return Err(format!("--record-map {}: the video's own file", map.display()));
        }
        for path in video.iter().map(|v| v.path.as_path()).chain([map.as_path()]) {
            if path.exists() {
                return Err(format!("{}: exists (a recording never overwrites a file)", path.display()));
            }
            let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
            if !folder.is_dir() {
                return Err(format!("{}: no folder {}", path.display(), folder.display()));
            }
        }
        Ok(Some(Self { video, map }))
    }
}

pub fn sidecar_of(video: &Path) -> PathBuf {
    let mut name = OsString::from(video.as_os_str());
    name.push(".frames.tsv");
    PathBuf::from(name)
}

pub fn frame_duration(fps: u32) -> Duration {
    let step = Time::<Fixed>::from_hz(f64::from(ssx_physics::SIM_HZ)).timestep();
    let per_step = (f64::from(fps) / f64::from(ssx_physics::SIM_HZ)).round().max(1.0) as u128;
    Duration::from_nanos(u64::try_from(step.as_nanos().div_ceil(per_step)).unwrap_or(u64::MAX))
}

pub struct RecordingPlugin(pub Recording);

impl Plugin for RecordingPlugin {
    fn build(&self, app: &mut App) {
        let r = &self.0;
        let (map, failure) = match MapWriter::create(&r.map) {
            Ok(m) => (Some(m), None),
            Err(e) => (None, Some(e)),
        };
        if let Some(v) = r.video.as_ref().filter(|v| v.clock == Clock::Real) {
            // PORT(choice): `--record-clock real` leaves the game on the wall clock and captures the frames the
            // window draws while fewer than 16 captures are on their way back; each picture goes on the video's
            // frame (1/60 s or 1/30 s) nearest the time it was drawn at, a frame no picture fell on repeats the one
            // before, of two on one frame the later is kept. For a network session, whose server and other riders run
            // in real time; the sound device's capture of the same run lies under it. The console drew in real time
            // and had no recording.
            info!(
                "record: {} at {} frames a second on the wall clock, from {} s, x264 CRF {}; the sidecar {}",
                v.path.display(),
                v.fps,
                v.from_s,
                v.crf,
                r.map.display()
            );
        } else if let Some(v) = &r.video {
            let frame = frame_duration(v.fps);
            // PORT(choice): a recording runs the game on a fixed clock, `frame` (1/60 s or 1/30 s) of game time per
            // captured frame however long the frame took, so its video plays at the game's speed on any machine (the
            // ride's 30 Hz steps fall on every second or every frame); while 16 captures are on their way back the
            // clock holds (a frame of no time, not captured); the sound device stays on the wall clock, so its capture
            // belongs to a real-time run of the same script (`--record-map` lays it under the video). The console
            // drew in real time and had no recording.
            app.insert_resource(TimeUpdateStrategy::ManualDuration(frame));
            info!(
                "record: {} at {} frames a second on a fixed clock ({frame:?} a frame), from {} s, x264 CRF {}; the \
                 sidecar {}",
                v.path.display(),
                v.fps,
                v.from_s,
                v.crf,
                r.map.display()
            );
        } else {
            info!("record: the sidecar {} on the wall clock (no video)", r.map.display());
        }
        app.insert_resource(Recorder {
            video: r.video.clone(),
            map,
            failure,
            began: Instant::now(),
            app_frame: 0,
            rides: 0,
            requested: 0,
            rows: BTreeMap::new(),
            order: Order::default(),
            encoder: None,
            last: None,
            window: None,
            unsettled: 0,
            frame: r.video.as_ref().map_or(Duration::ZERO, |v| frame_duration(v.fps)),
            timeline: r.video.as_ref().filter(|v| v.clock == Clock::Real).map(|v| Timeline::new(v.fps)),
            dropped: 0,
            advancing: true,
            held: 0,
            held_in_a_row: 0,
            written: 0,
            finished: false,
        })
        .add_systems(Last, (frame_end, finish_at_exit).chain());
    }
}

#[derive(Resource)]
struct Recorder {
    video: Option<VideoSpec>,
    map: Option<MapWriter>,
    failure: Option<String>,
    began: Instant,
    app_frame: u64,
    rides: u32,
    requested: u64,
    rows: BTreeMap<u64, Row>,
    order: Order<Image>,
    encoder: Option<Encoder>,
    last: Option<Arc<Vec<u8>>>,
    window: Option<(u32, u32)>,
    unsettled: u64,
    frame: Duration,
    timeline: Option<Timeline<(Row, Arc<Vec<u8>>)>>,
    dropped: u64,
    advancing: bool,
    held: u64,
    held_in_a_row: u32,
    written: u64,
    finished: bool,
}

impl Recorder {
    fn fail(&mut self, why: String) {
        if self.failure.is_none() {
            error!("record: {why}");
            self.failure = Some(why);
        }
    }

    fn arrived(&mut self, seq: u64, image: Image) {
        if self.failure.is_some() || self.finished {
            return;
        }
        let due = self.order.push(seq, image);
        self.hand_on(due);
    }

    fn hand_on(&mut self, due: Vec<(u64, Option<Image>)>) {
        for (seq, image) in due {
            let Some(row) = self.rows.remove(&seq) else {
                self.fail(format!("capture {seq} has no row"));
                return;
            };
            if let Err(e) = self.write(row, image) {
                self.fail(e);
                return;
            }
        }
        let next = self.order.next();
        self.rows.retain(|&k, _| k >= next);
    }

    fn write(&mut self, row: Row, image: Option<Image>) -> Result<(), String> {
        let video = self.video.as_ref().ok_or("a frame captured without a video")?;
        let data = match image {
            Some(image) => {
                let (w, h, layout, data) = encode::pixels(image)?;
                if self.encoder.is_none() && self.window != Some((w, h)) {
                    self.unsettled += 1;
                    return Ok(());
                }
                if self.encoder.is_none() {
                    self.encoder = Some(Encoder::start(&video.path, (w, h), layout, video.fps, video.crf)?);
                    info!(
                        "record: the video's first frame is the app's frame {} ({w} x {h}, {layout:?}; {} frame(s) \
                         before it had no picture, {} another size than the window's)",
                        row.app_frame,
                        self.order.skipped(),
                        self.unsettled
                    );
                }
                let encoder = self.encoder.as_ref().ok_or("the encoder did not start")?;
                if encoder.size != (w, h) || encoder.layout != layout {
                    return Err(format!(
                        "the window's picture changed from {:?} {:?} to {:?} {layout:?} at the app's frame {}: a \
                         video keeps one size",
                        encoder.size,
                        encoder.layout,
                        (w, h),
                        row.app_frame
                    ));
                }
                let data = Arc::new(data);
                self.last = Some(Arc::clone(&data));
                Some(data)
            }
            None => {
                warn!("record: the window did not present the app's frame {}", row.app_frame);
                None
            }
        };
        if let Some(timeline) = self.timeline.as_mut() {
            let Some(data) = data else {
                return Ok(());
            };
            for placed in timeline.push(row.clock_s, (row, data)) {
                self.put(placed)?;
            }
            return Ok(());
        }
        match data {
            Some(data) => self.emit(row, data, false),
            None => {
                let last = self.last.clone().ok_or("a missing frame before the first")?;
                self.emit(row, last, true)
            }
        }
    }

    fn put(&mut self, placed: Placed<(Row, Arc<Vec<u8>>)>) -> Result<(), String> {
        match placed {
            Placed::Shown((row, data)) => self.emit(row, data, false),
            Placed::Repeated((row, data)) => self.emit(row, data, true),
            Placed::Dropped((row, _)) => {
                self.dropped += 1;
                self.map_row(&row)
            }
        }
    }

    fn emit(&mut self, mut row: Row, data: Arc<Vec<u8>>, repeated: bool) -> Result<(), String> {
        self.encoder.as_ref().ok_or("the encoder did not start")?.send(data)?;
        row.video_frame = Some(self.written);
        row.repeated = repeated;
        self.written += 1;
        self.map_row(&row)
    }

    fn map_row(&mut self, row: &Row) -> Result<(), String> {
        match self.map.as_mut() {
            Some(m) => m.write(row),
            None => Ok(()),
        }
    }

    fn finish(&mut self) {
        if std::mem::replace(&mut self.finished, true) {
            return;
        }
        if self.failure.is_none()
            && let Some(placed) = self.timeline.as_mut().and_then(Timeline::finish)
            && let Err(err) = self.put(placed)
        {
            self.fail(err);
        }
        if let Some(mut e) = self.encoder.take()
            && let Err(err) = e.finish()
        {
            self.fail(err);
        }
        if let Some(m) = self.map.as_mut()
            && let Err(err) = m.finish()
        {
            self.fail(err);
        }
        match &self.video {
            Some(v) if v.clock == Clock::Real => info!(
                "record: {} frames written to {} on the wall clock ({} asked of the window; {} before its first \
                 picture; {} of another size than the window's before the first written; {} not presented by the \
                 window; {} arrived too late; {} on no frame of their own (a later one on the same frame); at the exit \
                 {} waiting for an earlier one and the ones still in flight not written; {} frames not captured while \
                 captures were on their way)",
                self.written,
                v.path.display(),
                self.requested,
                self.order.skipped(),
                self.unsettled,
                self.order.missing(),
                self.order.late(),
                self.dropped,
                self.order.waiting(),
                self.held
            ),
            Some(v) => info!(
                "record: {} frames written to {} ({} asked of the window; {} before its first picture; {} of another \
                 size than the window's before the first written; {} not presented by the window, each the frame \
                 before repeated; {} arrived too late; at the exit {} waiting for an earlier one and the ones still \
                 in flight not written; {} frames held while captures were on their way)",
                self.written,
                v.path.display(),
                self.requested,
                self.order.skipped(),
                self.unsettled,
                self.order.missing(),
                self.order.late(),
                self.order.waiting(),
                self.held
            ),
            None => info!("record: {} frames in the sidecar", self.app_frame),
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.finish();
    }
}

fn frame_end(
    mut commands: Commands,
    mut rec: ResMut<Recorder>,
    ride: Option<Res<ssx_bevy_world::ride::Ride>>,
    real: Res<Time<Real>>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut strategy: ResMut<TimeUpdateStrategy>,
) {
    if rec.finished || rec.failure.is_some() {
        return;
    }
    rec.window = window.single().ok().map(|w| (w.physical_width(), w.physical_height()));
    if ride.as_ref().is_some_and(|r| r.is_added()) {
        rec.rides += 1;
    }
    let row = Row {
        video_frame: None,
        repeated: false,
        app_frame: rec.app_frame,
        clock_s: real.elapsed_secs_f64(),
        wall_ms: rec.began.elapsed().as_secs_f64() * 1e3,
        ride: rec.rides,
        step: ride.map(|r| r.steps),
        audio_pulled: stats::PULLED.load(Relaxed),
        audio_queued: stats::QUEUED.load(Relaxed),
    };
    rec.app_frame += 1;
    let from = match rec.video.as_ref().map(|v| v.from_s) {
        None => {
            if let Some(Err(e)) = rec.map.as_mut().map(|m| m.write(&row)) {
                rec.fail(e);
            }
            return;
        }
        Some(from) => from,
    };
    if row.clock_s < from {
        return;
    }
    let real_clock = rec.timeline.is_some();
    let capture = if real_clock { rec.requested - rec.order.next() < MAX_IN_FLIGHT } else { rec.advancing };
    if capture {
        let seq = rec.requested;
        rec.requested += 1;
        rec.rows.insert(seq, row);
        commands.spawn(Screenshot::primary_window()).observe(
            move |mut captured: On<ScreenshotCaptured>, mut rec: ResMut<Recorder>| {
                let image = std::mem::take(&mut captured.image);
                rec.arrived(seq, image);
            },
        );
    }
    if rec.requested - rec.order.next() >= MAX_IN_FLIGHT {
        rec.held += 1;
        rec.held_in_a_row += 1;
        if rec.held_in_a_row >= GIVE_UP_AFTER {
            rec.held_in_a_row = 0;
            let due = rec.order.give_up();
            rec.hand_on(due);
        }
    } else {
        rec.held_in_a_row = 0;
    }
    if !real_clock {
        rec.advancing = rec.requested - rec.order.next() < MAX_IN_FLIGHT;
        *strategy = TimeUpdateStrategy::ManualDuration(if rec.advancing { rec.frame } else { Duration::ZERO });
    }
}

fn finish_at_exit(mut rec: ResMut<Recorder>, mut exits: ResMut<Messages<AppExit>>) {
    if rec.finished {
        return;
    }
    let failed = rec.failure.is_some();
    if exits.is_empty() && !failed {
        return;
    }
    rec.finish();
    if failed {
        exits.write(AppExit::error());
    }
}

#[cfg(test)]
mod tests;
