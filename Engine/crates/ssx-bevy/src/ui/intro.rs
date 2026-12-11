//! PORT(choice): the logo intro, the Enhanced Menus start (`skip-intros`: no EA logo movie, no start screen). The
//! Project Avalanche logo on the menus' dark blue: its black lines and its words fade in, then ice spreads over the
//! mountain and the triangle, crackling and cracking; once the logo is set and the main menu is up behind it, an
//! avalanche pours down over it all from the top, and as its powder clears the menu shows. The menus take no input
//! till the avalanche has covered the screen. It stands in for the startup's black screen
//! (`ssx_ui::game::fe::boot::startup_black`), drawn over everything in the overlay (`script::draw`), and the menus'
//! music fades in from its start. The console had the EA logo movie and the start screen here.
//!
//! The pictures (`Engine/assets/intro`) are the logo cut into its parts, in the no-background logo's frame
//! (2158 × 1203): the black lines, PROJECT, AVALANCHE and the two pieces of ice; the ice spreading (`grow_*.bin`);
//! and the avalanche, rendered in Blender (`avalanche.bin`). The sounds are made to their timing (`make/` holds what
//! made them).

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use bevy::prelude::*;
use ssx_ui::image::ImageData;
use ssx_ui::render::overlay::OverlayDraw;

macro_rules! asset {
    ($name:literal) => {
        include_bytes!(concat!("../../../../assets/intro/", $name))
    };
}

// --- the timeline (seconds from the intro's start) -------------------------------------------------------------
/// The black at the start fades to the backdrop.
const BLACK_FADE: f32 = 0.45;
/// The black lines, PROJECT and AVALANCHE fade in (start, end).
const LINES_IN: (f32, f32) = (0.35, 1.15);
const PROJECT_IN: (f32, f32) = (0.70, 1.40);
const AVALANCHE_IN: (f32, f32) = (0.95, 1.65);
/// The ice spreads: its frames from GROW_FROM, GROW_FPS a second (the ice's own picture after them), and its sound
/// (`ice_grow.wav`) with them.
const GROW_FROM: f32 = 1.25;
const GROW_FPS: f32 = 60.0;
/// The logo stays at least till then before the avalanche. Its sound (`avalanche.wav`) is asked for APPROACH seconds
/// before its first sight, so that its roar is at its loudest as it covers the screen.
const LOGO_DONE: f32 = 4.9;
const APPROACH: f32 = 0.53;
/// The game's own whoosh of the globe's entrance (`globe_intro`) is held back for it too: it swells for 0.9 s and
/// stops at its loudest; let go this long after the avalanche's sound, both peak together.
const WHOOSH_AFTER: f32 = 0.17;
const GLOBE_INTRO: i32 = 0x3E;
/// A sound asked for is heard this much later (the music bus mixes ahead).
const SOUND_LAG: f32 = 0.13;
/// When the avalanche starts at the latest whatever the menus say.
const FALL_LATEST: f32 = 12.0;
/// The menus' music fades in over these seconds.
const MUSIC_IN: (f32, f32) = (0.2, 2.4);
/// A long frame (the game loading) moves the intro on at most this much.
const MAX_STEP: f32 = 1.0 / 20.0;

// --- where the logo goes on the stage (1280 × 720) ---------------------------------------------------------------
const FRAME: (f32, f32) = (2158.0, 1203.0);
const LOGO_W: f32 = 840.0;
const LOGO_CENTRE: (f32, f32) = (640.0, 352.0);
/// The stage drawn beyond its edges too (a window of another shape shows more of it).
const BEYOND: (f32, f32, f32, f32) = (-400.0, -260.0, 2080.0, 1240.0);

/// The light snowfall behind the logo.
const SNOW: usize = 90;
/// The avalanche's frame rate; how long the last of it fades; and, without its pictures, how long the intro fades out.
const FALL_FPS: f32 = 60.0;
const FALL_OUT: f32 = 0.35;
const NO_FALL: f32 = 0.6;

static REQUESTED: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// The menus' input back (the avalanche over the whole screen, or the intro over).
static INPUT_OPEN: AtomicBool = AtomicBool::new(false);
/// The globe's whoosh let go, and whether the game has asked for it meanwhile.
static WHOOSH_GO: AtomicBool = AtomicBool::new(false);
static WHOOSH_HELD: AtomicBool = AtomicBool::new(false);
static MUSIC: AtomicU32 = AtomicU32::new(0);
static ASSETS: OnceLock<Option<Arc<Assets>>> = OnceLock::new();
static SOUND_QUEUE: Mutex<Vec<Arc<[f32]>>> = Mutex::new(Vec::new());
/// The avalanche's frames (read after the logo's pictures; let go once the intro is over), and whether the reading is
/// done (well or not).
static FALL: Mutex<Option<Arc<Avalanche>>> = Mutex::new(None);
/// The ice spreading (let go once it has).
static GROWING: Mutex<Option<Arc<Growing>>> = Mutex::new(None);
static FALL_READ: AtomicBool = AtomicBool::new(false);

/// Starts the intro (the game's start with `skip-intros`): its pictures are read on a thread of their own, the
/// screen black till then. `SSX_INTRO=off` leaves it out (the startup's black screen as before).
pub fn start() {
    if std::env::var("SSX_INTRO").is_ok_and(|v| matches!(v.to_ascii_lowercase().as_str(), "off" | "0" | "false")) {
        info!("intro: off (SSX_INTRO)");
        return;
    }
    REQUESTED.store(true, Relaxed);
    INPUT_OPEN.store(false, Relaxed);
    WHOOSH_GO.store(false, Relaxed);
    WHOOSH_HELD.store(false, Relaxed);
    ACTIVE.store(true, Relaxed);
    MUSIC.store(0f32.to_bits(), Relaxed);
    FALL_READ.store(false, Relaxed);
    let _ = std::thread::Builder::new().name("intro".into()).spawn(|| {
        let t0 = std::time::Instant::now();
        match Growing::load() {
            Ok(g) => {
                if let Ok(mut s) = GROWING.lock() {
                    *s = Some(Arc::new(g));
                }
            }
            Err(e) => warn!("intro: its ice spreading: {e}"),
        }
        let assets = Assets::load().map_err(|e| warn!("intro: its pictures: {e}")).ok().map(Arc::new);
        if assets.is_some() {
            info!("intro: ready in {:.2} s", t0.elapsed().as_secs_f32());
        }
        let _ = ASSETS.set(assets);
        let t1 = std::time::Instant::now();
        match Avalanche::load() {
            Ok(fall) => {
                info!("intro: the avalanche's {} frames in {:.2} s", fall.frames.len(), t1.elapsed().as_secs_f32());
                if let Ok(mut s) = FALL.lock() {
                    *s = Some(Arc::new(fall));
                }
            }
            Err(e) => warn!("intro: its avalanche: {e}"),
        }
        FALL_READ.store(true, Relaxed);
    });
}

/// While the intro runs: the menus' music's level (0 to 1), from the intro's start.
pub fn music_gain() -> Option<f32> {
    ACTIVE.load(Relaxed).then(|| f32::from_bits(MUSIC.load(Relaxed)))
}

/// Whether the intro is on the screen (the startup's black is then not drawn: the intro covers the menus).
pub fn active() -> bool {
    ACTIVE.load(Relaxed)
}

/// Whether the menus' input is held back: the intro on the screen, not yet under its avalanche (presses then go
/// nowhere: the game's menus, the mouse and the mods' keys alike).
pub fn input_locked() -> bool {
    ACTIVE.load(Relaxed) && !INPUT_OPEN.load(Relaxed)
}

/// The menus' post of a sound: true when the intro keeps it for its avalanche (the globe's whoosh: `released_post`).
pub fn holds_post(id: i32) -> bool {
    let hold = id == GLOBE_INTRO && ACTIVE.load(Relaxed) && !WHOOSH_GO.load(Relaxed);
    if hold {
        WHOOSH_HELD.store(true, Relaxed);
    }
    hold
}

/// The post kept back, once its time has come.
pub fn released_post() -> Option<i32> {
    let go = WHOOSH_GO.load(Relaxed) || !ACTIVE.load(Relaxed);
    (go && WHOOSH_HELD.swap(false, Relaxed)).then_some(GLOBE_INTRO)
}

// --- the sounds ------------------------------------------------------------------------------------------------

/// The intro's sounds playing on the menus' music bus (44.1 kHz stereo, as the bus).
#[derive(Default)]
pub struct IntroVoices {
    playing: Vec<(Arc<[f32]>, usize)>,
}

impl IntroVoices {
    pub fn render_add(&mut self, out: &mut [f32]) {
        if let Ok(mut q) = SOUND_QUEUE.try_lock() {
            self.playing.extend(q.drain(..).map(|s| (s, 0)));
        }
        if self.playing.is_empty() {
            return;
        }
        // (a little under the music bus's level: the ice and the avalanche sit just above the song fading in)
        let level = ssx_assets::musicbox::MUSIC_SUBMIX_LEVEL * 0.8;
        for (pcm, at) in &mut self.playing {
            let n = (pcm.len() - *at).min(out.len());
            for (o, x) in out[..n].iter_mut().zip(&pcm[*at..*at + n]) {
                *o += x * level;
            }
            *at += n;
        }
        self.playing.retain(|(pcm, at)| *at < pcm.len());
    }

    pub fn finished(&self) -> bool {
        self.playing.is_empty()
    }
}

fn play(sound: &Arc<[f32]>) {
    if let Ok(mut q) = SOUND_QUEUE.lock() {
        q.push(sound.clone());
    }
}

fn wav(bytes: &[u8]) -> Result<Arc<[f32]>, String> {
    // (the intro's own files: 16-bit PCM, stereo, 44.1 kHz; the "data" chunk found by name)
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let len = u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]]) as usize;
        if id == b"data" {
            let data = bytes.get(at + 8..at + 8 + len).ok_or("the sound is cut short")?;
            return Ok(data.chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect());
        }
        at += 8 + len + (len & 1);
    }
    Err("no sound data".into())
}

// --- the pictures ----------------------------------------------------------------------------------------------

struct Layer {
    image: Arc<ImageData>,
    /// Where it sits in the logo's frame (x, y).
    at: (f32, f32),
}

/// The ice spreading: the mountain's and the triangle's frames (the same places as their finished pictures).
struct Growing {
    ice: [Vec<Arc<ImageData>>; 2],
}

impl Growing {
    fn load() -> Result<Growing, String> {
        let read = |name: &str, b: &'static [u8]| -> Result<Vec<Arc<ImageData>>, String> {
            // "SEQ1", the frames; each frame (its length, WebP)
            if b.get(..4) != Some(b"SEQ1") {
                return Err(format!("{name}: not a sequence"));
            }
            frames(name, b, 8, word(b, 4)? as usize)
        };
        Ok(Growing {
            ice: [read("grow_mountain", asset!("grow_mountain.bin"))?, read("grow_triangle", asset!("grow_triangle.bin"))?],
        })
    }
}

/// The little-endian word at `at`.
fn word(b: &[u8], at: usize) -> Result<u32, String> {
    b.get(at..at + 4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).ok_or_else(|| "cut short".into())
}

/// `count` frames from `at` (each its length, then WebP), read on a few threads.
fn frames(name: &str, b: &[u8], mut at: usize, count: usize) -> Result<Vec<Arc<ImageData>>, String> {
    let mut parts = Vec::with_capacity(count);
    for _ in 0..count {
        let len = word(b, at)? as usize;
        parts.push(b.get(at + 4..at + 4 + len).ok_or("cut short")?);
        at += 4 + len;
    }
    let read = &|bytes: &[u8]| -> Result<Arc<ImageData>, String> {
        let i = image::load_from_memory_with_format(bytes, image::ImageFormat::WebP)
            .map_err(|e| format!("{name}: {e}"))?
            .to_rgba8();
        let (width, height) = i.dimensions();
        Ok(Arc::new(ImageData { width, height, rgba: i.into_raw(), source: format!("intro/{name}") }))
    };
    std::thread::scope(|scope| {
        let chunks: Vec<_> = parts
            .chunks(count.div_ceil(6).max(1))
            .map(|c| scope.spawn(move || c.iter().map(|b| read(b)).collect::<Result<Vec<_>, _>>()))
            .collect();
        let mut out = Vec::with_capacity(count);
        for c in chunks {
            out.extend(c.join().map_err(|_| format!("{name}: its reading failed"))??);
        }
        Ok(out)
    })
}

/// The avalanche, rendered (Blender): its frames over the stage (straight alpha) from its first sight, and the one by
/// which it covers everything (the menus are behind it from there).
struct Avalanche {
    frames: Vec<Arc<ImageData>>,
    cover: usize,
}

impl Avalanche {
    fn load() -> Result<Avalanche, String> {
        // "AVAL", the frames, the covering one; each frame (its length, WebP)
        let b: &[u8] = asset!("avalanche.bin");
        if b.get(..4) != Some(b"AVAL") {
            return Err("not an avalanche".into());
        }
        let (count, cover) = (word(b, 4)? as usize, word(b, 8)? as usize);
        if count == 0 || cover >= count {
            return Err(format!("{count} frames, covering at {cover}"));
        }
        Ok(Avalanche { frames: frames("avalanche", b, 12, count)?, cover })
    }

    /// Its seconds (from its first sight).
    fn secs(&self) -> f32 {
        self.frames.len() as f32 / FALL_FPS
    }
}

struct Assets {
    backdrop: Arc<ImageData>,
    flake: Arc<ImageData>,
    lines: Layer,
    project: Layer,
    avalanche: Layer,
    ice: [Layer; 2],
    grow_sound: Arc<[f32]>,
    fall_sound: Arc<[f32]>,
}

fn png(name: &str, bytes: &[u8]) -> Result<image::DynamicImage, String> {
    image::load_from_memory_with_format(bytes, image::ImageFormat::Png).map_err(|e| format!("{name}: {e}"))
}

fn rgba(name: &str, bytes: &[u8]) -> Result<Arc<ImageData>, String> {
    let i = png(name, bytes)?.to_rgba8();
    let (width, height) = i.dimensions();
    Ok(Arc::new(ImageData { width, height, rgba: i.into_raw(), source: format!("intro/{name}") }))
}

/// A small, fixed random sequence (the same intro every time).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
}

impl Assets {
    fn load() -> Result<Assets, String> {
        let layer = |name: &str, bytes: &[u8], at: (f32, f32)| rgba(name, bytes).map(|image| Layer { image, at });
        let lines = layer("lines", asset!("lines.png"), (24.0, 20.0))?;
        let project = layer("project", asset!("project.png"), (498.0, 560.0))?;
        let avalanche = layer("avalanche", asset!("avalanche.png"), (21.0, 689.0))?;
        let ice = [
            layer("ice_mountain", asset!("ice_mountain.png"), (600.0, 103.0))?,
            layer("ice_triangle", asset!("ice_triangle.png"), (1014.0, 937.0))?,
        ];
        Ok(Assets {
            backdrop: rgba("backdrop", asset!("backdrop.png"))?,
            flake: rgba("flake", asset!("flake.png"))?,
            lines,
            project,
            avalanche,
            ice,
            grow_sound: wav(asset!("ice_grow.wav"))?,
            fall_sound: wav(asset!("avalanche.wav"))?,
        })
    }
}

fn scale() -> f32 {
    LOGO_W / FRAME.0
}

/// A point of the logo's frame on the stage.
fn stage(x: f32, y: f32) -> (f32, f32) {
    let s = scale();
    (LOGO_CENTRE.0 - FRAME.0 * s / 2.0 + x * s, LOGO_CENTRE.1 - FRAME.1 * s / 2.0 + y * s)
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// --- the intro's frames ----------------------------------------------------------------------------------------

/// The intro's draws and pictures this frame (the overlay puts them over everything, `script::draw`).
#[derive(Resource, Default)]
pub struct IntroOverlay {
    pub draws: Vec<OverlayDraw>,
    pub images: Vec<Arc<ImageData>>,
}

#[derive(Default)]
pub struct IntroClock {
    t: f32,
    started: bool,
    grow_played: bool,
    /// When the avalanche was first heard, and first seen.
    heard: Option<f32>,
    seen: Option<f32>,
    /// The ice spreading (till it has).
    growing: Option<Arc<Growing>>,
    /// The avalanche (taken at its first sight), when it covers everything and how long it lasts (seconds).
    fall: Option<Arc<Avalanche>>,
    cover: f32,
    len: f32,
    snow: Vec<[f32; 5]>,
}

// image slots of a frame's pictures
const BACKDROP: usize = 0;
const FLAKE: usize = 1;
const LINES: usize = 2;
const PROJECT: usize = 3;
const AVALANCHE: usize = 4;
const ICE: usize = 5;

pub fn intro_frame(time: Res<Time<Real>>, mut clock: Local<IntroClock>, mut out: ResMut<IntroOverlay>) {
    if !REQUESTED.load(Relaxed) || !ACTIVE.load(Relaxed) {
        if !out.draws.is_empty() || !out.images.is_empty() || clock.fall.is_some() {
            *out = IntroOverlay::default();
            clock.growing = None;
            clock.fall = None;
        }
        return;
    }
    let Some(assets) = ASSETS.get() else {
        // (its pictures not read yet: black, as the startup's)
        out.draws = vec![OverlayDraw::Fill { color: [0.0, 0.0, 0.0, 1.0] }];
        out.images.clear();
        return;
    };
    let Some(assets) = assets.clone() else {
        // (no pictures: the startup's black screen as before)
        ACTIVE.store(false, Relaxed);
        return;
    };
    let c = &mut *clock;
    if !c.started {
        c.started = true;
        c.setup();
        c.growing = GROWING.lock().ok().and_then(|mut g| g.take());
    } else {
        // (once the avalanche is heard, real time: the picture keeps to its sound)
        c.t += time.delta_secs().min(if c.heard.is_some() { 0.5 } else { MAX_STEP });
    }
    let t = c.t;
    if !c.grow_played && t >= GROW_FROM - SOUND_LAG {
        c.grow_played = true;
        play(&assets.grow_sound);
    }
    // the avalanche heard once the logo has stood a while and the main menu is up behind it (the startup's black
    // would be fading), then seen
    let ready = (ssx_ui::game::fe::boot::startup_black() < 1.0 && FALL_READ.load(Relaxed)) || t >= FALL_LATEST;
    if c.heard.is_none() && t >= LOGO_DONE - APPROACH && ready {
        c.heard = Some(t);
        play(&assets.fall_sound);
        info!("intro: the avalanche heard at {t:.2} s");
    }
    if c.heard.is_some_and(|h| t >= h + WHOOSH_AFTER) {
        WHOOSH_GO.store(true, Relaxed);
    }
    if c.seen.is_none() && c.heard.is_some_and(|h| t >= h + APPROACH) {
        c.seen = Some(t);
        c.fall = FALL.lock().ok().and_then(|s| s.clone());
        (c.cover, c.len) = c.fall.as_ref().map_or((NO_FALL, NO_FALL), |f| (f.cover as f32 / FALL_FPS, f.secs()));
        info!("intro: the avalanche seen at {t:.2} s");
    }
    let fall = c.seen.map(|a| t - a);
    if fall.is_some_and(|s| s >= c.cover) && !INPUT_OPEN.swap(true, Relaxed) {
        info!("intro: the menus' input back");
    }
    if fall.is_some_and(|s| s >= c.len) {
        info!("intro: over");
        c.fall = None;
        if let Ok(mut s) = FALL.lock() {
            *s = None;
        }
        INPUT_OPEN.store(true, Relaxed);
        ACTIVE.store(false, Relaxed);
        *out = IntroOverlay::default();
        return;
    }
    MUSIC.store(smooth(MUSIC_IN.0, MUSIC_IN.1, t).to_bits(), Relaxed);

    // the pictures: the static ones, then this frame's ice
    let mut images = vec![
        assets.backdrop.clone(),
        assets.flake.clone(),
        assets.lines.image.clone(),
        assets.project.image.clone(),
        assets.avalanche.image.clone(),
    ];
    images.extend(assets.ice.iter().map(|p| p.image.clone()));
    // the ice spreading: this moment's frames (the mountain, the triangle), and how far the ice's own
    // picture has taken over
    let mut grow_slots = None;
    let mut set = 1.0;
    if let Some(g) = &c.growing {
        let k = ((t - GROW_FROM) * GROW_FPS).max(0.0) as usize;
        if t < GROW_FROM {
            set = 0.0;
        } else if k < g.ice[0].len().min(g.ice[1].len()) {
            set = 0.0; // (its last frame is the picture itself)
            grow_slots = Some(images.len());
            images.extend([g.ice[0][k].clone(), g.ice[1][k].clone()]);
        }
        if k >= g.ice[0].len() {
            c.growing = None;
        }
    } else if t < GROW_FROM {
        // (without the frames: the ice fades in)
        set = 0.0;
    }
    let fall_slot = fall.zip(c.fall.as_ref()).map(|(s, f)| {
        images.push(f.frames[((s * FALL_FPS) as usize).min(f.frames.len() - 1)].clone());
        images.len() - 1
    });

    let mut d = Vec::with_capacity(256);
    // the logo on its backdrop, till the avalanche is over it all (without the avalanche: fading)
    if fall.is_none_or(|s| s < c.cover) {
        let a = if c.fall.is_none() { 1.0 - fall.map_or(0.0, |s| s / NO_FALL) } else { 1.0 };
        // the backdrop, beyond the stage's edges
        let (x0, y0, x1, y1) = BEYOND;
        d.push(image_draw(&images, BACKDROP, x0, y0, x1 - x0, y1 - y0, [1.0, 1.0, 1.0, a]));
        // a light snowfall behind the logo
        let snow_in = smooth(0.2, 1.4, t);
        for &[x0, y0, size, speed, phase] in &c.snow {
            let y = (y0 + speed * t).rem_euclid(820.0) - 50.0;
            let x = x0 + 14.0 * (t * 0.9 + phase).sin();
            d.push(image_draw(&images, FLAKE, x, y, size, size, [1.0, 1.0, 1.0, 0.55 * a * snow_in * (size / 7.0)]));
        }
        let mut logo = |slot: usize, at: (f32, f32), alpha: f32, rise: f32| {
            if alpha > 0.0 {
                let (img, s, (x, y)) = (&images[slot], scale(), stage(at.0, at.1));
                let (w, h) = (img.width as f32 * s, img.height as f32 * s);
                d.push(image_draw(&images, slot, x, y + rise, w, h, [1.0, 1.0, 1.0, alpha * a]));
            }
        };
        logo(LINES, assets.lines.at, smooth(LINES_IN.0, LINES_IN.1, t), 0.0);
        for k in 0..2 {
            match grow_slots {
                Some(slot) => logo(slot + k, assets.ice[k].at, 1.0, 0.0),
                None => logo(ICE + k, assets.ice[k].at, set, 0.0),
            }
        }
        let p = smooth(PROJECT_IN.0, PROJECT_IN.1, t);
        logo(PROJECT, assets.project.at, p, 6.0 * (1.0 - p));
        let v = smooth(AVALANCHE_IN.0, AVALANCHE_IN.1, t);
        logo(AVALANCHE, assets.avalanche.at, v, 8.0 * (1.0 - v));
    }
    // the avalanche over it all, the last of it fading
    if let Some((slot, s)) = fall_slot.zip(fall) {
        let a = 1.0 - smooth(c.len - FALL_OUT, c.len, s);
        d.push(image_draw(&images, slot, 0.0, 0.0, 1280.0, 720.0, [1.0, 1.0, 1.0, a]));
    }
    // the black at the start
    let black = 1.0 - smooth(0.0, BLACK_FADE, t);
    if black > 0.0 {
        d.push(OverlayDraw::Fill { color: [0.0, 0.0, 0.0, black] });
    }
    out.draws = d;
    out.images = images;
}

fn image_draw(images: &[Arc<ImageData>], slot: usize, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) -> OverlayDraw {
    let img = &images[slot];
    OverlayDraw::Image { x, y, w, h, image: slot, texels: [img.width, img.height], color }
}

impl IntroClock {
    fn setup(&mut self) {
        let mut rng = Rng(0xa11a_c4e5_5eed_0042);
        self.snow = (0..SNOW)
            .map(|_| {
                [rng.range(-60.0, 1340.0), rng.range(0.0, 820.0), rng.range(2.0, 7.0), rng.range(35.0, 80.0), rng.range(0.0, 6.3)]
            })
            .collect();
    }
}
