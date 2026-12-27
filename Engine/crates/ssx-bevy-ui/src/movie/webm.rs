//! A package's movie (WebM: AV1 + Vorbis, modding M6b) on screen and on the mixer, as the disc's movies play: the
//! pictures into the same image, the sound into the movie's voice (`Cinematic_BUS`), the clock the voice's (run smooth
//! on the frames' time and in step with them, `clock.rs`) — a picture is shown when the clock reaches its time, the pictures a slow decoder delivers late are passed over (counted), the
//! shown one is held until the next is due; the picture worker never makes the frame wait (`ssx_movie::play`). A
//! damaged stream ends the movie with its reason, as a disc movie's end (`Docs/architecture/content.md` §20.6). A port
//! slot's movie loops without its sound, on the stopwatch (§20.14).

use std::sync::Arc;

use anyhow::Result;
use bevy::asset::RenderAssetUsages;
use bevy::prelude::{Assets, Handle, Image};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use ssx_assets::content::GameContent;
use ssx_assets::content::fmv::Fmv;
use ssx_audio::sfx::movie::MovieAudio;
use ssx_content::movie::Limits;
use ssx_movie::Threads;
use ssx_movie::play::{AudioSink, Playback};

/// A worker that sends no picture for this long (s) while the player waits on it has stopped: the movie ends with that
/// reason (a slow decoder still sends pictures, late; one stuck in a stream sends none; a picture waiting for its time
/// is not a wait).
const STALL_S: f64 = 10.0;

pub struct WebmMovie {
    play: Playback,
    pub image: Handle<Image>,
    pub time: f64,
    audio: Option<Arc<MovieAudio>>,
    preroll: bool,
    stopwatch: f64,
    /// The clock while the voice runs, and on from it once the voice ran out.
    voice_clock: super::clock::VoiceClock,
    /// The voice ran out: the clock goes on by the frames' time.
    voice_over: bool,
    /// The clock this frame was the voice's ([`Self::voice_clock`]): the picture is chosen in step with the frames.
    voice_clocked: bool,
    cadence: super::clock::Cadence,
    /// The shown picture's time (s) and that time against the voice's.
    shown_at: Option<f64>,
    picture_sync: super::clock::Sync,
    /// The pictures' spacing (s, the video track's default duration).
    picture_period: Option<f64>,
    /// The pictures passed over (for the log): after a frame at which the decoder had the one due not ready
    /// ([`Self::starved`]), at a frame of the game off its steady period (the clock took it in full), moving the
    /// pictures on to the voice.
    passed_starved: u64,
    passed_unsteady: u64,
    passed_moved_on: u64,
    /// At the last frame the decoder had no picture ahead, and a later one than the shown one was due.
    starved: bool,
    since_picture: f64,
    /// The game's frames the movie was on screen.
    frames_seen: u64,
    pub failure: Option<String>,
    /// The package movie: its id and package.
    pub id: ssx_content::ContentId,
    pub source: String,
}

/// The AV1 decoder's threads in the game: the machine's, one left for the game's frame, at most eight (each picture
/// worker's rav1d context; `content.md` §20.9 gives the measured speeds).
pub fn decoder_threads() -> Threads {
    let n = std::thread::available_parallelism().map_or(2, |n| n.get());
    Threads { threads: (n.saturating_sub(1)).clamp(1, 8) as u16, frame_delay: 0 }
}

/// A package movie's playback started — its file opened, its headers read, its decoder's process running — before
/// its image is made.
pub struct Started {
    play: Playback,
    id: ssx_content::ContentId,
    source: String,
    /// The voice's packets (a movie with its sound).
    audio: Option<Arc<MovieAudio>>,
}

impl WebmMovie {
    pub fn open(fmv: &Fmv, content: &GameContent, images: &mut Assets<Image>) -> Result<Self> {
        let Fmv::Package { id, source, info, .. } = fmv else { anyhow::bail!("not a package movie") };
        let (file, len) = content.open_fmv(fmv).map_err(anyhow::Error::msg)?;
        let audio = info.audio.as_ref().map(|a| MovieAudio::new(usize::from(a.channels), a.rate));
        let play = Playback::start(file, len, &Limits::default(), decoder_threads(), sink(&audio))
            .map_err(anyhow::Error::msg)?;
        let started = Started { play, id: id.clone(), source: source.clone(), audio };
        Ok(Self::shown(started, TextureFormat::Rgba8UnormSrgb, images))
    }

    /// A package movie started to loop without its sound (`Playback::start_looping`): the blocking part (the file, the
    /// headers, the decoder's process), for a worker thread.
    pub fn start_looping(fmv: &Fmv, content: &GameContent) -> Result<Started> {
        let Fmv::Package { id, source, .. } = fmv else { anyhow::bail!("not a package movie") };
        let (file, len) = content.open_fmv(fmv).map_err(anyhow::Error::msg)?;
        let play =
            Playback::start_looping(file, len, &Limits::default(), decoder_threads()).map_err(anyhow::Error::msg)?;
        Ok(Started { play, id: id.clone(), source: source.clone(), audio: None })
    }

    /// The looping movie on screen, its clock the stopwatch (no sound), its pictures' texels raw (`Rgba8Unorm`: the
    /// globe's backdrop pass samples them as it samples `fe_background`'s, which its shader squares).
    pub fn looping(started: Started, images: &mut Assets<Image>) -> Self {
        Self::shown(started, TextureFormat::Rgba8Unorm, images)
    }

    // API level 2 (modorders1)
    /// A package movie started without its sound (its sound track left undecoded: the sink is silent), once or
    /// looping from its one open file: the blocking part, for a worker thread.
    pub fn start_silent(fmv: &Fmv, content: &GameContent, looping: bool) -> Result<Started> {
        let Fmv::Package { id, source, .. } = fmv else { anyhow::bail!("not a package movie") };
        let (file, len) = content.open_fmv(fmv).map_err(anyhow::Error::msg)?;
        let (limits, threads) = (Limits::default(), decoder_threads());
        let play = if looping {
            Playback::start_looping(file, len, &limits, threads)
        } else {
            Playback::start(file, len, &limits, threads, Arc::new(Silent))
        }
        .map_err(anyhow::Error::msg)?;
        Ok(Started { play, id: id.clone(), source: source.clone(), audio: None })
    }

    /// A silent movie on the UI (its pictures sRGB, as the front end's movies), its clock the stopwatch.
    pub fn silent(started: Started, images: &mut Assets<Image>) -> Self {
        Self::shown(started, TextureFormat::Rgba8UnormSrgb, images)
    }

    /// The movie's image (black until its first picture), its clock at 0.
    fn shown(started: Started, format: TextureFormat, images: &mut Assets<Image>) -> Self {
        let Started { play, id, source, audio } = started;
        let v = &play.info.video;
        let picture_period = v.default_duration_ns.filter(|&d| d > 0).map(|d| d as f64 * 1e-9);
        let size = Extent3d { width: v.width, height: v.height, depth_or_array_layers: 1 };
        let black = vec![0u8; v.width as usize * v.height as usize * 4];
        let image = images.add(Image::new(size, TextureDimension::D2, black, format, RenderAssetUsages::default()));
        // PORT(choice): hold the mixer and stopwatch while the macOS helper starts, up to VOICE_WAIT so an
        // audio lead cannot block the first picture. The disc's VP6 movies have no separate AV1 helper.
        let preroll = cfg!(target_os = "macos");
        if preroll && let Some(a) = &audio {
            a.set_paused(true);
        }
        Self {
            play,
            image,
            time: 0.0,
            audio,
            preroll,
            stopwatch: 0.0,
            voice_clock: super::clock::VoiceClock::default(),
            voice_over: false,
            voice_clocked: false,
            cadence: super::clock::Cadence::default(),
            shown_at: None,
            picture_sync: super::clock::Sync::default(),
            picture_period,
            passed_starved: 0,
            passed_unsteady: 0,
            passed_moved_on: 0,
            starved: false,
            since_picture: 0.0,
            frames_seen: 0,
            failure: None,
            id,
            source,
        }
    }

    pub fn audio(&self) -> Option<Arc<MovieAudio>> {
        self.audio.clone()
    }

    /// The movie's clock: the voice's (bounded by the stopwatch, as the disc movies'), run smooth on the frames' time
    /// ([`super::clock::VoiceClock`]), once the voice runs; the stopwatch without a voice; after the voice ran out, on
    /// by the frames' time.
    // PORT(choice): the clock moves by the frames' steady period (the mean of the last 31 frames' times within 10 % of
    // their median; a frame more than a quarter off it counts in full) and closes its distance to the voice's time
    // averaged over 0.2 s at 2 per second, at most 5 % faster or slower; it takes the voice's time when farther than
    // 0.2 s and waits while the voice's time stands still for more than 0.2 s (the voice held for want of sound). The
    // voice's time is the time heard: what the port's mixer has taken less the lead it renders ahead of the device and
    // the device's delay (the host's report, else its buffer's model; the picture was 154 ms ahead of the sound on the
    // intro with a simulated ALSA device of 2048-frame periods); until the first sound is heard the clock waits at 0.
    // The mixer takes the device's pulls in bursts of 256-frame blocks (5.3 to 21.3 ms steps with the null device,
    // 42.7 ms with a 2048-frame pull): as the clock that time passed over 10 to 86 of the intro's 300 pictures with the
    // decoder ahead. The console's movie timer (0x828B9310) reads the audio renderer's played frames (0x82A4B178),
    // which its XAudio mixer advanced in 256-sample frames with no output ahead of them.
    fn clock(&mut self, dt: f64) -> f64 {
        self.stopwatch += dt;
        let Some(a) = self.audio.as_ref().filter(|a| a.attached()) else {
            if self.stopwatch >= super::VOICE_WAIT {
                self.play.mute();
            }
            return self.stopwatch;
        };
        if self.voice_over {
            self.voice_clocked = true;
            return self.voice_clock.run(dt);
        }
        match a.audible_seconds() {
            Some(t) if t <= 0.0 && !a.is_over() => {
                // its sound not heard yet (the mixer's lead and the device's delay ahead of it): the clock waits at the
                // start, as the console's timer read 0 until its renderer had played frames
                0.0
            }
            Some(t) if a.is_over() => {
                // its last time taken up once, then on by the frames' time
                self.voice_over = true;
                self.voice_clocked = true;
                self.voice_clock.step(dt, t.min(self.stopwatch))
            }
            Some(t) => {
                self.voice_clocked = true;
                self.voice_clock.step(dt, t.min(self.stopwatch))
            }
            None if self.stopwatch < super::VOICE_WAIT => 0.0,
            None => {
                // no voice took the sound: the stopwatch is the clock, and the sound is skipped (not held)
                self.play.mute();
                self.stopwatch - super::VOICE_WAIT
            }
        }
    }

    /// Advances the clock and shows the picture due; `true` once the movie is over (its last picture taken and its
    /// sound played, or a failure).
    pub fn advance(&mut self, dt: f64, images: &mut Assets<Image>) -> bool {
        let t = if self.preroll { 0.0 } else { self.clock(dt) };
        self.time = t;
        self.frames_seen += 1;
        if self.failure.is_some() {
            return true;
        }
        let (received, dropped, waits, moved_on) =
            (self.play.received, self.play.dropped, self.play.waits, self.cadence.on);
        // with the voice's clock the picture is chosen in step with the frames (`clock::Cadence`)
        // PORT(choice): when the frames keep step with the pictures (their spacing within 1 % of a whole number of
        // frames: 60 pictures on 60 or 59.94 Hz, 30 on 60), the frame's place on the pictures' times moves on by exactly
        // the frame's share of the spacing at each frame, begun at the place next to the clock, and toward the clock by
        // whole shares once its distance from the clock, averaged over about two frames, is more than one share (a
        // picture passed over or shown again); the picture is chosen half a share past that place, midway between two
        // pictures' times. Chosen by the clock itself, the frames' jitter (±0.5 ms where a frame's time is read; a late
        // frame and an early one, 24 and 9 ms) and the clock's slewing toward the voice passed pictures over (up to 6 of
        // 300 in a run with a 480-frame pull, 17 in one with the game's frames late and early). The console's movie
        // timer chooses the picture due at its time (0x828B9310), with nothing between.
        let pick =
            if self.voice_clocked { self.cadence.pick(t, self.voice_clock.period(), self.picture_period) } else { t };
        if let Some(f) = self.play.due((pick * 1e9) as i64) {
            self.shown_at = Some(f.pts_ns as f64 * 1e-9);
            if let Some(mut img) = images.get_mut(&self.image) {
                img.data = Some(f.rgba);
            }
        }
        // the decoder ran out of pictures with a later one than the shown one due
        let starved = self.play.waits != waits
            && match (self.shown_at, self.picture_period) {
                (Some(at), Some(p)) => at + p <= pick,
                _ => self.play.received == received,
            };
        if self.voice_clocked
            && !self.voice_over
            && let Some(at) = self.shown_at
        {
            self.picture_sync.add(at - self.voice_clock.voice());
        }
        let passed = self.play.dropped - dropped;
        if passed > 0 {
            if self.starved {
                self.passed_starved += passed;
            } else if self.voice_clocked && !self.voice_clock.is_steady(dt) {
                self.passed_unsteady += passed;
            } else if self.cadence.on != moved_on {
                self.passed_moved_on += passed;
            }
        }
        self.starved = starved;
        if self.play.received != received || !self.play.waiting() {
            self.since_picture = 0.0;
        } else {
            self.since_picture += dt;
        }
        if self.preroll
            && (self.play.received > 0 || self.since_picture >= super::VOICE_WAIT || self.play.ended().is_some())
        {
            self.preroll = false;
            if let Some(a) = &self.audio {
                a.set_paused(false);
            }
        }
        match self.play.ended() {
            Some(Ok(())) => self.audio.as_ref().is_none_or(|a| !a.attached() || a.is_over()),
            Some(Err(e)) => {
                self.failure = Some(e.clone());
                true
            }
            None if self.since_picture > STALL_S => {
                self.failure = Some(format!("no picture came for {STALL_S:.0} s (the picture decoder stopped)"));
                true
            }
            None => false,
        }
    }

    /// The shown picture's index (`None` before the first).
    pub fn frame(&self) -> Option<u64> {
        self.play.frame
    }

    /// What plays, for the log: the picture's size, the duration, the sound.
    pub fn describe(&self) -> String {
        let i = &self.play.info;
        let sound = i.audio.as_ref().map_or("no sound".into(), |a| format!("Vorbis {} ch {} Hz", a.channels, a.rate));
        format!(
            "{} of {}: AV1 {} × {}, {:.3} s, {sound}",
            self.id,
            self.source,
            i.video.width,
            i.video.height,
            i.duration_seconds()
        )
    }

    /// What the movie's pictures did, for the log: shown, passed over (a later one due at the same frame of the game),
    /// over how many frames of the game, and at how many of them the decoder had no picture ahead of the clock.
    pub fn picture_counts(&self) -> String {
        let p = &self.play;
        let rate = self.frames_seen as f64 / self.time.max(1e-3);
        let (clock, picture) = (&self.voice_clock.sync, &self.picture_sync);
        let voice = if picture.frames == 0 {
            String::new()
        } else {
            format!(
                "; over {} frames the shown picture's time against the voice's: mean {:+.1} ms, mean size {:.1} ms, \
                 largest {:.1} ms (in step with the frames: moved on {} times, back {} times, their place up to {:.1} ms \
                 off the clock); the clock against it: mean {:+.1} ms, mean size {:.1} ms, largest {:.1} ms, taken up \
                 {} times",
                picture.frames,
                picture.mean() * 1000.0,
                picture.mean_abs() * 1000.0,
                picture.max_abs * 1000.0,
                self.cadence.on,
                self.cadence.back,
                self.cadence.max_abs * 1000.0,
                clock.mean() * 1000.0,
                clock.mean_abs() * 1000.0,
                clock.max_abs * 1000.0,
                clock.resyncs
            )
        };
        format!(
            "{} pictures shown, {} passed over ({} after a frame at which the decoder had the one due not ready, {} at \
             frames of the game off its steady period by more than a quarter, {} moving the pictures on to the voice); \
             {} frames of the game ({rate:.1} a second), at {} of them the decoder had no picture ahead{voice}",
            p.shown,
            p.dropped,
            self.passed_starved,
            self.passed_unsteady,
            self.passed_moved_on,
            self.frames_seen,
            p.waits
        )
    }
}

impl Drop for WebmMovie {
    /// The player is gone (finished, skipped or failed): the voice ends at its next block, the workers stop.
    fn drop(&mut self) {
        if let Some(a) = &self.audio {
            a.stop();
        }
    }
}

/// A mod movie's sound goes into the disc movies' voice (`ssx_movie::play`: its reader's worker decodes the Vorbis
/// audio a second ahead into it; `Docs/architecture/content.md` §20.6). The player's own type: `ssx-assets` builds
/// without the movie crate (pull request #183).
struct MovieSink(Arc<MovieAudio>);

impl AudioSink for MovieSink {
    fn push(&self, frames: &[f32]) {
        self.0.push(frames);
    }

    fn finish(&self) {
        self.0.finish();
    }

    fn queued_frames(&self) -> usize {
        self.0.queued_frames()
    }

    fn stopped(&self) -> bool {
        self.0.stopped()
    }
}

/// The sink of a movie's sound: its voice, or [`Silent`] for a movie without sound.
fn sink(audio: &Option<Arc<MovieAudio>>) -> Arc<dyn AudioSink> {
    match audio {
        Some(a) => Arc::new(MovieSink(a.clone())),
        None => Arc::new(Silent),
    }
}

/// A movie without sound: its sink takes nothing.
struct Silent;

impl AudioSink for Silent {
    fn push(&self, _frames: &[f32]) {}
    fn finish(&self) {}
    fn queued_frames(&self) -> usize {
        0
    }
    fn stopped(&self) -> bool {
        false
    }
}
