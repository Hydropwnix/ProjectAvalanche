use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use bevy::camera::visibility::RenderLayers;
use bevy::prelude::{
    Assets, Camera, Camera2d, ClearColorConfig, Color, Entity, Handle, Image, Msaa, Query, Sprite, UVec2, Vec2,
    Visibility, World, default, error, info, warn,
};
use bevy::render::render_resource::WgpuLimits;
use bevy::render::view::Tonemapping;
use ssx_audio::sfx::intro::{self as player, Mixes, Playback, Shared, Timeline};
use ssx_ui::game::GameUi;

use ssx_bevy_audio::music::frontend::FrontEndAudio;
use ssx_bevy_ui::intro::{Fade, IntroPicture, PictureFrame, picture_image, picture_size};

const NAME: &str = "the Project Avalanche intro";
const LAYER: usize = 8;
const ORDER: isize = 2;
const BLOCK: usize = 256;
const SOUND_WAIT_S: f64 = 1.0;
const TAIL_WAIT_S: f64 = 1.0;
const PICTURE_WAIT_S: f64 = 3.0;
const DISPLAY_FRAMES: f64 = 2.0;

enum Sound {
    Idle,
    Mixer { shared: Arc<Shared>, posted: Instant },
    Virtual { shared: Arc<Shared>, timeline: Timeline, start_ns: u64 },
    Off,
}

pub(super) struct IntroView {
    camera: Entity,
    picture: Entity,
    decoding: Option<Mutex<Receiver<Decoded>>>,
    mixes: Option<Mixes>,
    sound: Sound,
    first: Option<Arc<Shared>>,
    bins: Vec<Arc<OnceLock<Playback>>>,
    image: Option<(Handle<Image>, UVec2)>,
    began: Option<Instant>,
    clock: f64,
    over: Option<Instant>,
    interval: f64,
    clock_read: ClockRead,
    first_picture: bool,
    first_heard: bool,
    failed: bool,
    trace: Option<std::io::BufWriter<std::fs::File>>,
}

type Decoded = (anyhow::Result<Mixes>, std::time::Duration);

const TRACE_COLUMNS: &str = "now_ms\tdt_ms\tt_pic\talpha\theard_s\tlead_ms\tpulled\tqueued\theard_at_ms";

#[derive(Clone, Copy, Debug, Default)]
struct ClockRead {
    ns: u64,
    pulled: u64,
    queued: u64,
    heard_at_ns: u64,
}

impl ClockRead {
    fn now() -> Self {
        use ssx_audio::sfx::output::stats;
        use std::sync::atomic::Ordering::Relaxed;
        let ns = player::now_ns();
        Self {
            ns,
            pulled: stats::PULLED.load(Relaxed),
            queued: stats::QUEUED.load(Relaxed),
            heard_at_ns: stats::HEARD_AT_NS.load(Relaxed),
        }
    }
}

pub(super) struct Draw<'a, 'w, 's> {
    pub images: &'a mut Assets<Image>,
    pub sprites: &'a mut Query<'w, 's, (&'static mut Sprite, &'static mut Visibility)>,
    pub cameras: &'a mut Query<'w, 's, &'static mut Camera>,
    pub window: Vec2,
    pub pixels: UVec2,
    pub picture: &'a mut IntroPicture,
    pub limits: Option<WgpuLimits>,
}

impl IntroView {
    pub(super) fn spawn(world: &mut World, shared: Arc<Shared>) -> Self {
        let layer = RenderLayers::layer(LAYER);
        let picture = world
            .spawn((
                Sprite { color: Color::WHITE, custom_size: Some(Vec2::ONE), ..default() },
                Visibility::Hidden,
                layer.clone(),
            ))
            .id();
        let camera = world
            .spawn((
                Camera2d,
                Camera { order: ORDER, clear_color: ClearColorConfig::None, is_active: false, ..default() },
                Tonemapping::None,
                Msaa::Off,
                layer,
            ))
            .id();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let decoding = match std::thread::Builder::new().name("ssx_intro_sound".into()).spawn(move || {
            let t0 = Instant::now();
            let mixes = Mixes::decode();
            let _ = tx.send((mixes, t0.elapsed()));
        }) {
            Ok(_) => Some(Mutex::new(rx)),
            Err(e) => {
                error!("shell: {NAME}: no worker thread to decode its sound ({e}); it plays silent");
                None
            }
        };
        Self {
            camera,
            picture,
            decoding,
            mixes: None,
            sound: Sound::Idle,
            bins: Vec::new(),
            image: None,
            began: None,
            clock: 0.0,
            clock_read: ClockRead::default(),
            over: None,
            interval: 1.0 / 60.0,
            first_picture: false,
            first_heard: false,
            failed: false,
            first: Some(shared),
            trace: trace(),
        }
    }

    pub(super) fn frame(&mut self, ui: &mut GameUi, dt: f64, draw: &mut Draw, mut audio: Option<&mut FrontEndAudio>) {
        self.bins.retain(|b| Arc::strong_count(b) > 1);
        let Some(fe) = ui.fe.as_mut() else { return };
        let fe_time = fe.time;
        let intro = &mut fe.ava.intro;
        if !intro.covers() {
            if self.began.is_some() {
                self.began = None;
                self.image = None;
                self.trace = None;
                self.over = Some(Instant::now());
                info!("shell: {NAME} is over at {:.2} s of its clock ({fe_time:.2} s of the front end's)", self.clock);
            }
            let ended = self.shared().is_none_or(|s| s.done());
            if !matches!(self.sound, Sound::Off)
                && (ended || self.over.is_some_and(|t| t.elapsed().as_secs_f64() >= TAIL_WAIT_S))
            {
                self.stop_sound(audio.as_deref_mut());
                self.sound = Sound::Off;
            }
            draw.picture.frame = None;
            self.show(None, 0.0, draw);
            return;
        }
        let now = Instant::now();
        let began = *self.began.get_or_insert(now);
        self.interval += 0.1 * (dt.clamp(0.0, 0.25) - self.interval);
        self.receive_mixes();
        let status = draw.picture.status.clone();
        if !self.failed {
            let why = status
                .failure()
                .or_else(|| draw.limits.is_none().then(|| "no graphics device".to_string()))
                .or_else(|| {
                    (status.frames() == 0 && now.duration_since(began).as_secs_f64() >= PICTURE_WAIT_S)
                        .then(|| format!("no picture drawn {PICTURE_WAIT_S:.0} s after it began"))
                });
            if let Some(why) = why {
                error!("shell: {NAME}: its picture cannot be drawn: {why}; the game goes on without it");
                intro.player_failed(&why);
                self.stop_sound(audio.as_deref_mut());
                self.sound = Sound::Off;
                self.failed = true;
            }
        }
        if !self.failed && status.frames() > 0 && !self.first_picture {
            self.first_picture = true;
            info!("shell: {NAME}'s first picture drawn at {fe_time:.2} s of the front end's clock");
        }
        if matches!(self.sound, Sound::Idle) && !self.failed && status.frames() > 0 && self.decoding.is_none() {
            let shared = self.first.take().unwrap_or_default();
            self.start_sound(shared, audio.as_deref_mut(), intro);
        }
        if let Sound::Mixer { shared, posted } = &self.sound
            && shared.heard_seconds(player::now_ns()).is_none()
            && posted.elapsed().as_secs_f64() >= SOUND_WAIT_S
        {
            warn!("shell: {NAME}: its sound was not heard {SOUND_WAIT_S:.0} s after its start; it plays silent");
            self.stop_sound(audio);
            let shared = Arc::new(Shared::default());
            intro.attach(Some(shared.clone()));
            self.sound = Sound::Virtual { shared, timeline: Timeline::default(), start_ns: player::now_ns() };
        }
        if let Sound::Virtual { shared, timeline, start_ns } = &mut self.sound {
            let elapsed = player::now_ns().saturating_sub(*start_ns);
            let target = u128::from(elapsed) * u128::from(player::RATE) / 1_000_000_000;
            while u128::from(timeline.rendered() + BLOCK as u64) <= target {
                timeline.advance(BLOCK, shared.is_loaded());
                let heard = *start_ns + timeline.rendered() * 1_000_000_000 / u64::from(player::RATE);
                shared.publish(heard.max(1), timeline);
            }
        }
        if let Some((t, heard)) = self.picture_clock() {
            if heard && !self.first_heard {
                self.first_heard = true;
                info!("shell: {NAME}'s sound is heard at {fe_time:.2} s of the front end's clock");
            }
            intro.player_time(t);
        }
        let alpha = if self.failed { 0.0 } else { intro.alpha() };
        let image = self.picture_frame(draw);
        self.show(image, alpha, draw);
        self.trace_row(dt, alpha);
    }
}

impl IntroView {
    fn receive_mixes(&mut self) {
        let Some(rx) = self.decoding.as_mut() else { return };
        let got = rx.get_mut().map_or(Err(TryRecvError::Disconnected), |rx| rx.try_recv());
        match got {
            Err(TryRecvError::Empty) => return,
            Ok((Ok(mixes), took)) => {
                info!("shell: {NAME}'s sound decoded in {:.0} ms on its worker", took.as_secs_f64() * 1e3);
                self.mixes = Some(mixes);
            }
            Ok((Err(e), _)) => error!("shell: {NAME}: its sound could not be decoded ({e:#}); it plays silent"),
            Err(TryRecvError::Disconnected) => error!("shell: {NAME}: its sound's worker ended without them; silent"),
        }
        self.decoding = None;
    }

    fn start_sound(
        &mut self,
        shared: Arc<Shared>,
        audio: Option<&mut FrontEndAudio>,
        intro: &mut ssx_ui::game::fe::ava::intro::Intro,
    ) {
        intro.attach(Some(shared.clone()));
        let posted = match (&self.mixes, audio) {
            (Some(mixes), Some(a)) => a.intro_play(Playback::new(mixes, shared.clone(), BLOCK)),
            _ => false,
        };
        if posted {
            info!("shell: {NAME}'s sound starts on the mixer");
            self.sound = Sound::Mixer { shared, posted: Instant::now() };
        } else {
            info!("shell: {NAME} plays without its sound (no output takes it): on the game's clock");
            self.sound = Sound::Virtual { shared, timeline: Timeline::default(), start_ns: player::now_ns() };
        }
    }

    fn stop_sound(&mut self, audio: Option<&mut FrontEndAudio>) {
        if let (Sound::Mixer { .. }, Some(a)) = (&self.sound, audio) {
            let bin = Arc::new(OnceLock::new());
            if a.intro_stop(bin.clone()) {
                self.bins.push(bin);
            }
        }
    }

    // PORT(choice): the intro's picture is drawn at the time its sound will be heard when the picture is on screen: the
    // sound's heard clock (`Shared::heard_seconds`: the device's playback position, from its timestamps or its buffer's
    // model) taken two frame intervals ahead — the frame built now is rendered while the next one is built (Bevy's
    // pipelined rendering) and presented at the display's next refresh —, the interval the frames' own, smoothed; the
    // clock never runs back and holds the first picture until the sound is heard. The console has no intro of the
    // port's.
    fn picture_clock(&mut self) -> Option<(f64, bool)> {
        self.clock_read = ClockRead::now();
        let shared = self.shared()?;
        let heard = shared.heard_seconds(self.clock_read.ns + self.lead_ns());
        if let Some(t) = heard {
            self.clock = self.clock.max(t);
        }
        Some((self.clock, heard.is_some()))
    }

    fn shared(&self) -> Option<&Arc<Shared>> {
        match &self.sound {
            Sound::Mixer { shared, .. } | Sound::Virtual { shared, .. } => Some(shared),
            Sound::Idle | Sound::Off => None,
        }
    }

    fn lead_ns(&self) -> u64 {
        (DISPLAY_FRAMES * self.interval * 1e9) as u64
    }

    fn trace_row(&mut self, dt: f64, alpha: f32) {
        use std::io::Write as _;
        if self.trace.is_none() {
            return;
        }
        let read = self.clock_read;
        let heard = self.shared().and_then(|s| s.heard_seconds(read.ns)).unwrap_or(f64::NAN);
        let row = format!(
            "{:.3}\t{:.3}\t{:.6}\t{alpha:.5}\t{heard:.6}\t{:.3}\t{}\t{}\t{:.3}",
            read.ns as f64 / 1e6,
            dt * 1e3,
            self.clock,
            self.lead_ns() as f64 / 1e6,
            read.pulled,
            read.queued,
            read.heard_at_ns as f64 / 1e6
        );
        if let Some(w) = self.trace.as_mut()
            && let Err(e) = writeln!(w, "{row}")
        {
            warn!("shell: {NAME}'s trace: {e}; no more rows");
            self.trace = None;
        }
    }

    fn picture_frame(&mut self, draw: &mut Draw) -> Option<Handle<Image>> {
        let limits = draw.limits.as_ref()?;
        let size = picture_size(draw.pixels, limits);
        if self.image.as_ref().is_none_or(|(_, s)| *s != size) {
            self.image = Some((draw.images.add(picture_image(size)), size));
        }
        let (image, size) = self.image.clone()?;
        draw.picture.frame = (!self.failed).then(|| PictureFrame {
            image: image.clone(),
            size,
            t: self.clock,
            exact: false,
            fade: Fade::In,
        });
        Some(image)
    }

    fn show(&self, image: Option<Handle<Image>>, alpha: f32, draw: &mut Draw) {
        let shown = image.is_some() && alpha > 0.0;
        if let Ok((mut sprite, mut v)) = draw.sprites.get_mut(self.picture) {
            if let Some(image) = image
                && sprite.image != image
            {
                sprite.image = image;
            }
            sprite.custom_size = Some(draw.window);
            sprite.color = Color::srgba(1.0, 1.0, 1.0, alpha);
            *v = if shown { Visibility::Visible } else { Visibility::Hidden };
        }
        if let Ok(mut c) = draw.cameras.get_mut(self.camera) {
            c.is_active = shown;
        }
    }
}

// PORT(choice): a test run may write the intro's frames to a file of its own (`SSX_INTRO_TRACE`): its clock, its
// opacity and the output's totals a frame, which a capture of the output (`SSX_AUDIO_CAPTURE`) is laid under to
// measure the picture against the sound. The console has no intro of the port's.
fn trace() -> Option<std::io::BufWriter<std::fs::File>> {
    use std::io::Write as _;
    let path = std::env::var_os("SSX_INTRO_TRACE")?;
    let made = std::fs::File::create(&path).and_then(|f| {
        let mut w = std::io::BufWriter::new(f);
        writeln!(w, "{TRACE_COLUMNS}")?;
        Ok(w)
    });
    match made {
        Ok(w) => Some(w),
        Err(e) => {
            warn!("shell: {NAME}'s trace {}: {e}; none written", std::path::Path::new(&path).display());
            None
        }
    }
}
