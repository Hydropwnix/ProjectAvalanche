//! PORT(choice): the logo intro, the Enhanced Menus start (`skip-intros`: no EA logo movie, no start screen). The
//! Project Avalanche logo on the menus' dark blue: its black lines and its words fade in, then ice spreads over the
//! mountain and the triangle, crackling softly; once the logo is set and the main menu is up behind it, an
//! avalanche rushes down at the viewer and through the screen, and the menu shows as its back breaks up
//! and the last of its debris flies past, off the screen. The menus take no input till the avalanche has covered the screen. It stands in for the startup's black screen
//! (`ssx_ui::game::fe::boot::startup_black`), drawn over everything in the overlay (`script::draw`), and the menus'
//! music starts, with no fade, as it ends. The console had the EA logo movie and the start screen here.
//!
//! The pictures (`Engine/assets/intro`) are the logo cut into its parts, in the no-background logo's frame
//! (2158 × 1203): the black lines, PROJECT, AVALANCHE and the two pieces of ice; the ice spreading (`grow_*.bin`);
//! and the avalanche, rendered too (`avalanche.bin`). The sounds are made to their timing (`make/` holds what
//! made them).

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use ssx_ui::image::ImageData;
use ssx_ui::render::overlay::OverlayDraw;
use ssx_ui::tess::Mesh;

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
/// A high, quiet ring (`title.wav`) swells with them, from here (made to these times).
const TITLE_FROM: f32 = 0.3;
const TITLE_GAIN: f32 = 0.058;
/// The ice spreads: its frames from GROW_FROM, GROW_FPS a second (the ice's own picture after them), and its sound
/// (`ice_grow.wav`) with them.
const GROW_FROM: f32 = 0.35;
const GROW_FPS: f32 = 52.0;
/// The logo stays at least till then before the avalanche. Its sound (`avalanche.wav`) is asked for APPROACH seconds
/// before its first sight, so that its roar is at its loudest as it covers the screen.
const LOGO_DONE: f32 = 6.1;
const APPROACH: f32 = 0.66;
/// The game's own whoosh of the globe's entrance is held back for it too: it swells for 0.9 s and stops at its
/// loudest; let go with the avalanche's sound, both peak together.
const GLOBE_INTRO: i32 = 0x3E;
/// WIND_RISE seconds before the avalanche is heard its far rumble begins (`rumble.wav`, made that long: it runs straight
/// on into the avalanche's sound), and WIND_FLARE_LATE later the wind flares up, close on its coming into sight.
/// The wind (`wind_calm.wav`, `wind_rush.wav`: loops, both playing, their levels steered): light over the logo from the
/// start; as it flares up the rushing one eases in and, once it's as loud as the calm one, the calm one eases out under
/// it (never a dip between them); all gone under the avalanche's roar over WIND_OUT seconds from its first sight.
/// Their levels in the finished sound (as heard, after all the game's mixing): the calm one's light, well under the
/// ice; the rush just under the roar as it comes.
const WIND_RISE: f32 = 2.4;
const WIND_FLARE_LATE: f32 = 1.3;
const WIND_OUT: f32 = 0.7;
const WIND_CALM: f32 = 0.019;
const WIND_RUSH: f32 = 0.14;
/// The snow drifts with the wind's gusts (stage pixels a second at a gust's height, for the furthest flakes; the
/// nearer drift faster), and drifts this many times faster as the strong wind rises.
const DRIFT: f32 = 26.0;
const DRIFT_RISE: f32 = 3.0;
/// A sound asked for is heard this much later (the music bus mixes ahead).
const SOUND_LAG: f32 = 0.13;
/// When the avalanche starts at the latest whatever the menus say.
const FALL_LATEST: f32 = 12.0;
/// A long frame (the game loading) moves the intro on at most this much.
const MAX_STEP: f32 = 1.0 / 20.0;

// --- where the logo goes on the stage (1280 × 720) ---------------------------------------------------------------
const FRAME: (f32, f32) = (2158.0, 1203.0);
const LOGO_W: f32 = 840.0;
const LOGO_CENTRE: (f32, f32) = (640.0, 352.0);
/// The stage drawn beyond its edges too (a window of another shape shows more of it).
const BEYOND: (f32, f32, f32, f32) = (-400.0, -260.0, 2080.0, 1240.0);

/// The light snowfall: behind the logo, and the few big soft flakes before it.
const SNOW: usize = 230;
const SNOW_FRONT: usize = 24;
/// The wind that blows it at the viewer just before the avalanche: this long before the avalanche is seen, its
/// pull (depths a second, a second on: 1 is how far off the furthest flake is), the point it all comes from, and the
/// flakes it brings with it.
const GUST_LEAD: f32 = 0.22;
const GUST_PULL: f32 = 2.6;
/// It sweeps down as it comes, curving round to the viewer: how fast (stage pixels a second), and the seconds it takes
/// to get up to that.
// (gentle: a quick drop drew the small flakes out into falling streaks, like rain)
const GUST_DOWN: f32 = 140.0;
const GUST_TURN: f32 = 0.16;
const GUST_FROM: (f32, f32) = (640.0, 150.0);
const SNOW_GUST: usize = 380;
/// How near the viewer a flake comes before it's gone past (and another comes from afar).
const SNOW_NEAR: f32 = 0.07;
/// The avalanche's frame rate (1.4 times the pace it was rendered at), till the last of its debris has flown off the
/// screen; and, without its pictures, how long the intro fades out.
const FALL_FPS: f32 = 84.0;
/// Where its pictures go across the stage (x, width): as wide as an ultrawide window sees.
const FALL_X: (f32, f32) = (-220.0, 1720.0);
const NO_FALL: f32 = 0.6;

// --- the motion blur ---------------------------------------------------------------------------------------------
/// The shutter's open this long (seconds; or a whole frame where the game runs slower): the snow's streaks and the
/// avalanche's frames are spread over it. The snow's opens wider as the strong wind rises, this many times as long.
const SHUTTER: f32 = 1.0 / 60.0;
const SHUTTER_MOST: f32 = 1.0 / 24.0;
const SNOW_SHUTTER: f32 = 3.0;

static ACTIVE: AtomicBool = AtomicBool::new(false);
/// The menus' input back (the avalanche over the whole screen, or the intro over).
static INPUT_OPEN: AtomicBool = AtomicBool::new(false);
/// The globe's whoosh let go, and whether the game has asked for it meanwhile.
static WHOOSH_GO: AtomicBool = AtomicBool::new(false);
static WHOOSH_HELD: AtomicBool = AtomicBool::new(false);
/// The menus' music let go (the intro over, less the time a sound takes to be heard).
static MUSIC_GO: AtomicBool = AtomicBool::new(false);
/// The logo's pictures and the sounds (taken by the intro's clock, let go once it's over), and whether the reading is
/// done (well or not).
static ASSETS: Mutex<Option<Arc<Assets>>> = Mutex::new(None);
static ASSETS_READ: AtomicBool = AtomicBool::new(false);
static SOUND_QUEUE: Mutex<Vec<Arc<[f32]>>> = Mutex::new(Vec::new());
/// The levels the wind's loops are steered to (f32 bits).
static WIND_LEVELS: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
/// The wind's silent (none asked for, its last faded away).
static WIND_SILENT: AtomicBool = AtomicBool::new(true);

/// How gusty the wind is `t` seconds in (0 to about 1, repeating every 8 s; a gust as the ice's sound ends): the
/// wind's sound gusts the same (`make/wind.py`).
fn gust(t: f32) -> f32 {
    let w = std::f32::consts::TAU / 8.0;
    let t = t + 4.0;
    0.5 + 0.28 * (w * t + 0.4).sin() + 0.14 * (3.0 * w * t + 2.1).sin() + 0.08 * (5.0 * w * t + 4.0).sin()
}

/// The wind, mixed into the finished sound just before the device (`set_post_mix`): after the game's own mixing, which
/// changes the music bus's level as the startup's black fades, so it stays the same wind throughout. Its loops (44.1 kHz
/// stereo) stepped at the mix's rate, each at its level, eased toward the one asked for.
struct WindPlayer {
    loops: [Arc<[f32]>; 2],
    at: [f64; 2],
    now: [f32; 2],
}

impl WindPlayer {
    fn render(&mut self, mix: &mut [f32], channels: usize) {
        if channels < 2 {
            return;
        }
        let want: [f32; 2] = std::array::from_fn(|k| f32::from_bits(WIND_LEVELS[k].load(Relaxed)));
        let silent = want.iter().chain(&self.now).all(|v| *v < 1e-6);
        WIND_SILENT.store(silent, Relaxed);
        if silent {
            return;
        }
        let step = 44_100.0 / f64::from(ssx_assets::sfx::output::RATE);
        // (eased over about a twentieth of a second, so no steps are heard)
        let ease = 1.0 / (0.05 * ssx_assets::sfx::output::RATE as f32);
        for k in 0..2 {
            let pcm = &self.loops[k];
            let frames = pcm.len() / 2;
            if frames < 2 {
                continue;
            }
            for f in mix.chunks_exact_mut(channels) {
                self.now[k] += (want[k] - self.now[k]) * ease;
                let i = self.at[k] as usize;
                let u = (self.at[k] - i as f64) as f32;
                let j = (i + 1) % frames;
                for c in 0..2 {
                    f[c] += (pcm[2 * i + c] * (1.0 - u) + pcm[2 * j + c] * u) * self.now[k];
                }
                self.at[k] = (self.at[k] + step) % frames as f64;
            }
        }
    }
}

fn set_wind(levels: [f32; 2]) {
    for (l, v) in WIND_LEVELS.iter().zip(levels) {
        l.store(v.to_bits(), Relaxed);
    }
}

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
    INPUT_OPEN.store(false, Relaxed);
    WHOOSH_GO.store(false, Relaxed);
    WHOOSH_HELD.store(false, Relaxed);
    ACTIVE.store(true, Relaxed);
    MUSIC_GO.store(false, Relaxed);
    ASSETS_READ.store(false, Relaxed);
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
        if let Ok(mut s) = ASSETS.lock() {
            *s = assets;
        }
        ASSETS_READ.store(true, Relaxed);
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

/// Whether the menus' music waits, unplayed: till the intro is over, when it starts from its beginning, at once loud.
pub fn holds_music() -> bool {
    ACTIVE.load(Relaxed) && !MUSIC_GO.load(Relaxed)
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
        // (a little under the music bus's level: the ice and the avalanche were set just above a song)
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

/// A sound, `gain` times as loud.
fn wav(bytes: &[u8], gain: f32) -> Result<Arc<[f32]>, String> {
    // (the intro's own files: 16-bit PCM, stereo, 44.1 kHz; the "data" chunk found by name)
    let gain = gain / 32768.0;
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let len = u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]]) as usize;
        if id == b"data" {
            let data = bytes.get(at + 8..at + 8 + len).ok_or("the sound is cut short")?;
            return Ok(data.chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) * gain).collect());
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
            ice: [
                read("grow_mountain", asset!("grow_mountain.bin"))?,
                read("grow_triangle", asset!("grow_triangle.bin"))?,
            ],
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
    std::thread::scope(|scope| {
        let chunks: Vec<_> = parts
            .chunks(count.div_ceil(6).max(1))
            .map(|c| {
                scope.spawn(move || {
                    c.iter().map(|b| picture(name, b, image::ImageFormat::WebP)).collect::<Result<Vec<_>, _>>()
                })
            })
            .collect();
        let mut out = Vec::with_capacity(count);
        for c in chunks {
            out.extend(c.join().map_err(|_| format!("{name}: its reading failed"))??);
        }
        Ok(out)
    })
}

/// The avalanche, rendered: its frames over the stage and its sides (straight alpha) from its first sight, and the one by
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

    /// Its seconds (from its first sight), till the shutter has seen the last of it.
    fn secs(&self) -> f32 {
        self.frames.len() as f32 / FALL_FPS + 0.5 * SHUTTER
    }

    /// When it covers everything (seconds from its first sight), all the while the shutter's open.
    fn cover_secs(&self) -> f32 {
        (self.cover as f32 + 0.5) / FALL_FPS + 0.5 * SHUTTER
    }

    /// What the shutter sees of it, open for `shutter` seconds about `s` seconds from its first sight, into `out`: the
    /// light of each frame (itself blurred over the whole of its own time, `make/powder.py`) for as long as it was in
    /// it. So the blur is whole and even at any frame rate, with no frame seen over another.
    fn exposed(&self, s: f32, shutter: f32, out: &mut Vec<u8>) {
        let (a, b) = ((s - 0.5 * shutter) * FALL_FPS, (s + 0.5 * shutter) * FALL_FPS);
        // (before its first frame there's nothing of it, nor after its last)
        let parts: Vec<(&[u8], f32)> = (0..self.frames.len())
            .filter_map(|i| {
                let w = (b.min(i as f32 + 0.5) - a.max(i as f32 - 0.5)) / (b - a);
                (w > 0.002).then(|| (&self.frames[i].rgba[..], w))
            })
            .collect();
        let size = self.frames[0].rgba.len();
        out.resize(size, 0);
        let rows = self.frames[0].width as usize * 4 * 32;
        bevy::tasks::ComputeTaskPool::get_or_init(Default::default).scope(|scope| {
            for (k, out) in out.chunks_mut(rows).enumerate() {
                let parts = &parts;
                scope.spawn(async move { mix(parts, k * rows, out) });
            }
        });
    }
}

/// Pictures (straight alpha) averaged, each by its weight: their light, not their colours (`from`: where `out` is in them).
fn mix(parts: &[(&[u8], f32)], from: usize, out: &mut [u8]) {
    let mut sum = vec![[0.0f32; 4]; out.len() / 4];
    for (rgba, w) in parts {
        for (s, p) in sum.iter_mut().zip(rgba[from..from + out.len()].as_chunks::<4>().0) {
            let a = w * f32::from(p[3]);
            s[0] += a * f32::from(p[0]);
            s[1] += a * f32::from(p[1]);
            s[2] += a * f32::from(p[2]);
            s[3] += a;
        }
    }
    for (o, s) in out.as_chunks_mut::<4>().0.iter_mut().zip(&sum) {
        let k = 1.0 / s[3].max(1e-3);
        *o = [(s[0] * k + 0.5) as u8, (s[1] * k + 0.5) as u8, (s[2] * k + 0.5) as u8, (s[3] + 0.5) as u8];
    }
}

struct Assets {
    backdrop: Arc<ImageData>,
    /// What the flakes are drawn with (`streak_picture`).
    flake: Arc<ImageData>,
    lines: Layer,
    project: Layer,
    avalanche: Layer,
    ice: [Layer; 2],
    title_sound: Arc<[f32]>,
    grow_sound: Arc<[f32]>,
    fall_sound: Arc<[f32]>,
    rumble_sound: Arc<[f32]>,
    wind: [Arc<[f32]>; 2],
}

fn picture(name: &str, bytes: &[u8], format: image::ImageFormat) -> Result<Arc<ImageData>, String> {
    let i = image::load_from_memory_with_format(bytes, format).map_err(|e| format!("{name}: {e}"))?.to_rgba8();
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
        let rgba = |name: &str, bytes: &[u8]| picture(name, bytes, image::ImageFormat::Png);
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
            flake: Arc::new(streak_picture()),
            lines,
            project,
            avalanche,
            ice,
            title_sound: wav(asset!("title.wav"), TITLE_GAIN)?,
            grow_sound: wav(asset!("ice_grow.wav"), 2.85)?,
            // (the roar well over the song)
            fall_sound: wav(asset!("avalanche.wav"), 1.6)?,
            rumble_sound: wav(asset!("rumble.wav"), 0.5)?,
            wind: [wav(asset!("wind_calm.wav"), 1.0)?, wav(asset!("wind_rush.wav"), 1.0)?],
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
    /// The pictures and the sounds (none yet: not begun).
    assets: Option<Arc<Assets>>,
    /// The wind's player still to be let go, the intro over.
    wind_left: bool,
    title_played: bool,
    grow_played: bool,
    /// When the strong wind began to rise, when the wind blew the snow at the viewer just before the avalanche, and
    /// when the avalanche was first heard, and first seen.
    rise: Option<f32>,
    gust: Option<f32>,
    heard: Option<f32>,
    seen: Option<f32>,
    /// The ice spreading (till it has).
    growing: Option<Arc<Growing>>,
    /// The avalanche (taken at its first sight), when it covers everything and how long it lasts (seconds).
    fall: Option<Arc<Avalanche>>,
    cover: f32,
    len: f32,
    /// The last few pictures the avalanche was shown by, the oldest written anew. (A picture is known to the graphics
    /// card by where it's kept, so the next must never be where the last one was.)
    shown: std::collections::VecDeque<Arc<ImageData>>,
    snow: Vec<Flake>,
    /// How far the wind has drifted the snow (in gusts: stage pixels over DRIFT), and how fast it's drifting now
    /// (eased toward the wind's pace, so it never jumps).
    drift: f32,
    drift_rate: f32,
    /// How far the strong wind has risen (0 to 1).
    rising: f32,
}

// image slots of a frame's pictures
const BACKDROP: usize = 0;
const FLAKE: usize = 1;
const LINES: usize = 2;
const PROJECT: usize = 3;
const AVALANCHE: usize = 4;
const ICE: usize = 5;

pub fn intro_frame(time: Res<Time<Real>>, mut clock: Local<IntroClock>, mut out: ResMut<IntroOverlay>) {
    let c = &mut *clock;
    if !ACTIVE.load(Relaxed) {
        // (the wind's player let go here once it's faded away, not on the sound's thread)
        if c.wind_left && WIND_SILENT.load(Relaxed) {
            c.wind_left = false;
            ssx_assets::sfx::output::set_post_mix(None);
        }
        return;
    }
    let begins = c.assets.is_none();
    if begins {
        if !ASSETS_READ.load(Relaxed) {
            // (its pictures not read yet: black, as the startup's)
            out.draws = vec![OverlayDraw::Fill { color: [0.0, 0.0, 0.0, 1.0] }];
            return;
        }
        c.assets = ASSETS.lock().ok().and_then(|mut a| a.take());
    }
    let Some(assets) = c.assets.clone() else {
        // (no pictures: the startup's black screen as before)
        ACTIVE.store(false, Relaxed);
        *out = IntroOverlay::default();
        return;
    };
    if begins {
        c.setup();
        c.growing = GROWING.lock().ok().and_then(|mut g| g.take());
        let mut wind = WindPlayer { loops: assets.wind.clone(), at: [0.0; 2], now: [0.0; 2] };
        ssx_assets::sfx::output::set_post_mix(Some(Box::new(move |mix, channels| wind.render(mix, channels))));
    } else {
        // (once the avalanche is heard, real time: the picture keeps to its sound)
        let step = time.delta_secs().min(if c.heard.is_some() { 0.5 } else { MAX_STEP });
        c.t += step;
        // (the snow drifting with the wind's gusts, as they're heard; quicker as the strong wind rises: on a gentle
        // curve, its pace easing toward the wind's over about a third of a second, so it gathers speed smoothly)
        let over = WIND_RISE + APPROACH * 0.5 - WIND_FLARE_LATE;
        let x = c.rise.map_or(0.0, |r| ((c.t - r - WIND_FLARE_LATE) / over).clamp(0.0, 1.0));
        let rising = x * x * x * (x * (6.0 * x - 15.0) + 10.0);
        c.rising = rising;
        let want = (0.3 + gust(c.t - SOUND_LAG)) * (1.0 + DRIFT_RISE * rising);
        c.drift_rate += (want - c.drift_rate) * (1.0 - (-step / 0.35).exp());
        c.drift += step * c.drift_rate;
    }
    let t = c.t;
    if !c.title_played && t >= TITLE_FROM - SOUND_LAG {
        c.title_played = true;
        play(&assets.title_sound);
    }
    if !c.grow_played && t >= GROW_FROM - SOUND_LAG {
        c.grow_played = true;
        play(&assets.grow_sound);
    }
    // the avalanche heard once the logo has stood a while and the main menu is up behind it (the startup's black
    // would be fading), then seen
    let ready = (ssx_ui::game::fe::boot::startup_black() < 1.0 && FALL_READ.load(Relaxed)) || t >= FALL_LATEST;
    if c.rise.is_none() && t >= LOGO_DONE - APPROACH - WIND_RISE && ready {
        c.rise = Some(t);
        play(&assets.rumble_sound);
    }
    if c.heard.is_none() && c.rise.is_some_and(|r| t >= r + WIND_RISE) {
        c.heard = Some(t);
        play(&assets.fall_sound);
        WHOOSH_GO.store(true, Relaxed);
        info!("intro: the avalanche heard at {t:.2} s");
    }
    // (the wind just ahead of it, so its snow runs straight on into the avalanche's)
    if c.gust.is_none() && c.heard.is_some_and(|h| t >= h + APPROACH - GUST_LEAD) {
        c.gust = Some(t);
    }
    if c.seen.is_none() && c.heard.is_some_and(|h| t >= h + APPROACH) {
        c.seen = Some(t);
        c.fall = FALL.lock().ok().and_then(|mut s| s.take());
        (c.cover, c.len) = c.fall.as_ref().map_or((NO_FALL, NO_FALL), |f| (f.cover_secs(), f.secs()));
        info!("intro: the avalanche seen at {t:.2} s");
    }
    let fall = c.seen.map(|a| t - a);
    // the wind: light from the start, handing over to the rush to meet the avalanche, all gone under its roar
    {
        let out_of = 1.0 - fall.map_or(0.0, |s| smooth(0.0, WIND_OUT, s));
        let up = c.rise.map_or(0.0, |r| smooth(r + WIND_FLARE_LATE, r + WIND_RISE + APPROACH * 0.8, t));
        // (the rush is as loud as the calm wind about a quarter of the way up: the calm one holds till then)
        let calm = WIND_CALM * smooth(0.0, 1.4, t) * (1.0 - smooth(0.25, 0.85, up));
        set_wind([calm * out_of, WIND_RUSH * up.powf(1.6) * out_of]);
    }
    if fall.is_some_and(|s| s >= c.cover) && !INPUT_OPEN.swap(true, Relaxed) {
        info!("intro: the menus' input back");
    }
    if fall.is_some_and(|s| s >= c.len) {
        info!("intro: over");
        INPUT_OPEN.store(true, Relaxed);
        set_wind([0.0; 2]);
        ACTIVE.store(false, Relaxed);
        // (all its pictures and sounds let go)
        *c = IntroClock { wind_left: true, ..default() };
        *out = IntroOverlay::default();
        return;
    }
    if fall.is_some_and(|s| s >= c.len - SOUND_LAG) && !MUSIC_GO.swap(true, Relaxed) {
        info!("intro: the menus' music");
    }

    // the pictures: the static ones, then this frame's ice
    let mut images = std::mem::take(&mut out.images);
    images.clear();
    images.extend([
        assets.backdrop.clone(),
        assets.flake.clone(),
        assets.lines.image.clone(),
        assets.project.image.clone(),
        assets.avalanche.image.clone(),
    ]);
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
    // (the avalanche at its pace, as the shutter sees it)
    let shutter = time.delta_secs().clamp(SHUTTER, SHUTTER_MOST);
    let fall_slot = fall.zip(c.fall.as_ref()).map(|(s, f)| {
        let oldest = if c.shown.len() >= 5 { c.shown.pop_front() } else { None };
        let mut rgba = oldest.and_then(|p| Arc::try_unwrap(p).ok()).map(|p| p.rgba).unwrap_or_default();
        f.exposed(s, shutter, &mut rgba);
        let (width, height) = (f.frames[0].width, f.frames[0].height);
        let shown = Arc::new(ImageData { width, height, rgba, source: "intro/avalanche".into() });
        c.shown.push_back(shown.clone());
        images.push(shown);
        images.len() - 1
    });

    let mut d = std::mem::take(&mut out.draws);
    d.clear();
    // the logo on its backdrop, till the avalanche is over it all (without the avalanche: fading)
    if fall.is_none_or(|s| s < c.cover) {
        let a = if c.fall.is_none() { 1.0 - fall.map_or(0.0, |s| s / NO_FALL) } else { 1.0 };
        // the backdrop, beyond the stage's edges
        let (x0, y0, x1, y1) = BEYOND;
        d.push(image_draw(&images, BACKDROP, x0, y0, x1 - x0, y1 - y0, [1.0, 1.0, 1.0, a]));
        // a light snowfall behind the logo (blown at the viewer just before the avalanche)
        let blown = c.gust.map_or(0.0, |g| t - g);
        let snow_a = a * smooth(0.2, 1.4, t);
        let wind =
            Wind { drift: c.drift, rate: c.drift_rate, shutter: shutter * (1.0 + (SNOW_SHUTTER - 1.0) * c.rising) };
        let snow = |front: bool, d: &mut Vec<OverlayDraw>| {
            let mut streaks = Streaks::default();
            for f in c.snow.iter().filter(|f| f.front == front) {
                f.draw(t, blown, wind, snow_a, &mut streaks);
            }
            streaks.draw(d);
        };
        snow(false, &mut d);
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
        // (and the few flakes before it)
        snow(true, &mut d);
    }
    // the avalanche over it all, till it has all flown past
    if let Some(slot) = fall_slot {
        d.push(image_draw(&images, slot, FALL_X.0, 0.0, FALL_X.1, 720.0, [1.0; 4]));
    }
    // the black at the start
    let black = 1.0 - smooth(0.0, BLACK_FADE, t);
    if black > 0.0 {
        d.push(OverlayDraw::Fill { color: [0.0, 0.0, 0.0, black] });
    }
    out.draws = d;
    out.images = images;
}

/// A snowflake: where it starts on the stage, how big and bright it is, how fast it falls, and how far off (1 the
/// furthest); before the logo or behind it; one the wind brings.
struct Flake {
    x: f32,
    y: f32,
    size: f32,
    speed: f32,
    phase: f32,
    depth: f32,
    alpha: f32,
    front: bool,
    gust_only: bool,
    seed: u64,
    /// Its own way of moving: how fast and how far it sways, how its fall speeds and slows, how much the wind takes
    /// it (the lighter more), and how it catches the light as it turns.
    sway_f: f32,
    sway_a: f32,
    fall_f: f32,
    drift_k: f32,
    glint_f: f32,
}

impl Flake {
    /// Where it is `t` seconds in, the wind having blown for `blown`.
    fn at(&self, t: f32, blown: f32, drift: f32) -> Seen {
        // (drifted by the wind, the nearer and the lighter more; round again past the stage's right)
        let x0 = self.x + 300.0 + DRIFT * self.drift_k * drift / self.depth.max(0.25);
        let round = (x0 / 1880.0).floor() as i32;
        let x0 = x0.rem_euclid(1880.0) - 300.0;
        // (falling at its own pace, now a little quicker, now slower, as the air holds it up and lets it go)
        let wf = self.fall_f;
        let fall = self.speed * t - 0.18 * self.speed / wf * ((t * wf + self.phase).cos() - self.phase.cos());
        let fallen = ((self.y + fall) / 820.0).floor() as i32;
        let y0 = (self.y + fall).rem_euclid(820.0) - 50.0;
        // (the air's own eddies, slow and broad, the same for flakes near each other, so they move together as real
        // snow does; the nearer seem to move more)
        let reach = 1.0 / self.depth.max(0.3).sqrt();
        let eddy_x = 20.0 * (0.0045 * y0 + 0.37 * t + 1.3).sin() + 9.0 * (0.011 * y0 - 0.0062 * x0 + 0.71 * t).sin();
        let eddy_y = 12.0 * (0.005 * x0 + 0.29 * t + 0.4).sin() + 6.0 * (0.009 * x0 + 0.012 * y0 - 0.6 * t).sin();
        // (and its own sway and flutter, each flake its own)
        let sf = self.sway_f;
        let sway = self.sway_a * ((t * sf + self.phase).sin() + 0.35 * (t * sf * 2.7 + self.phase * 1.7).sin());
        let flutter = 0.3 * self.sway_a * (t * sf * 1.9 + self.phase * 2.3).cos();
        let (x, y) = (x0 + reach * eddy_x + sway, y0 + reach * eddy_y + flutter);
        // (rising over the first second, then steady)
        let (rise, on) = (blown.clamp(0.0, 1.0), (blown - 1.0).max(0.0));
        let come = GUST_PULL * (0.4 * rise.powf(2.5) + on);
        let b = blown.max(0.0);
        let down = GUST_DOWN * (b - GUST_TURN * (1.0 - (-b / GUST_TURN).exp()));
        let z = self.depth - come;
        let size = |z: f32| (self.size * self.depth / z).min(80.0);
        let near = |z: f32| smooth(SNOW_NEAR, SNOW_NEAR * 2.5, z);
        if z > SNOW_NEAR {
            let k = self.depth / z;
            let (cx, cy) = GUST_FROM;
            return Seen {
                x: cx + (x - cx) * k,
                y: cy + (y + down - cy) * k,
                size: size(z),
                seen: if come > 0.0 { near(z) } else { 1.0 },
                life: (round, fallen, 0),
            };
        }
        // (gone past: another in its place, from afar)
        let span = 1.0 - SNOW_NEAR;
        let n = ((SNOW_NEAR - z) / span).floor() + 1.0;
        let z = z + n * span;
        let mut rng = Rng(self.seed ^ (n as u64 + 1).wrapping_mul(0x2545_f491_4f6c_dd1d));
        rng.next();
        let spread = rng.range(0.15, 1.0);
        let (dx, dy) = (spread * rng.range(-900.0, 900.0), spread * rng.range(-520.0, 520.0));
        Seen {
            x: GUST_FROM.0 + dx / z,
            y: GUST_FROM.1 + (dy - 180.0 + 420.0 * (1.0 - z)) / z,
            size: size(z),
            seen: near(z) * smooth(1.0, 0.75, z),
            life: (0, 0, n as i32),
        }
    }

    /// Adds it to `out`, drawn out along its way while the shutter was open.
    fn draw(&self, t: f32, blown: f32, wind: Wind, alpha: f32, out: &mut Streaks) {
        // (the ones the wind brings: not there till it blows)
        let alpha = alpha * if self.gust_only { smooth(0.03, 0.35, blown) } else { 1.0 };
        if alpha < 0.01 {
            return;
        }
        // (brighter as it's blown nearer, to be seen at that speed)
        let lit = (self.alpha * (1.0 + 0.9 * smooth(0.05, 0.5, blown))).min(1.0);
        // (catching the light now and then as it turns)
        let lit = lit * (0.82 + 0.18 * (t * self.glint_f + self.phase * 3.1).sin().powi(2));
        let now = self.at(t, blown, wind.drift);
        let alpha = alpha * lit * now.seen;
        if alpha < 0.01 || !(-420.0..=1700.0).contains(&now.x) || !(-280.0..=1000.0).contains(&now.y) {
            return;
        }
        // (motion blur: its light spread along the way it came while the shutter was open, the steps of it back from now;
        // one that has just come round again, or past the viewer, only as far as that)
        let mut way = [(0.0, 0.0, 0.0); STEPS + 1];
        let mut steps = 0;
        for (k, w) in way.iter_mut().enumerate() {
            let back = wind.shutter * k as f32 / STEPS as f32;
            let p = self.at(t - back, blown - back, wind.drift - wind.rate * back);
            if p.life != now.life {
                break;
            }
            *w = (p.x, p.y, p.size * SPOT);
            steps = k;
        }
        out.add(&way[..=steps], alpha);
    }
}

/// The steps a flake's way is followed in while the shutter is open.
const STEPS: usize = 6;
/// A flake's picture as a soft round spot: its spread (a Gaussian's sigma) over its size.
const SPOT: f32 = 0.1465;
/// The flakes' picture: how bright (down it, 0 to 1) by how far off the streak's middle (across it, 0 to REACH sigmas).
const STREAK: (u32, u32) = (64, 256);
const REACH: f32 = 3.0;

/// The picture the streaks are drawn with (`STREAK`).
fn streak_picture() -> ImageData {
    let (width, height) = STREAK;
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let r = REACH * x as f32 / (width - 1) as f32;
            // (down to nothing at its edge)
            let edge = (-REACH * REACH / 2.0).exp();
            let a = ((-r * r / 2.0).exp() - edge) / (1.0 - edge) * y as f32 / (height - 1) as f32;
            rgba.extend([255, 255, 255, (a * 255.0).round() as u8]);
        }
    }
    ImageData { width, height, rgba, source: "intro/streak".into() }
}

/// The snow's streaks in one mesh: each flake the light of a soft round spot moving along its way, worked out exactly
/// (a still one is its spot; a fast one a streak that narrows and fades to its ends), so there are no copies to see.
#[derive(Default)]
struct Streaks {
    mesh: Mesh,
}

impl Streaks {
    /// A flake's way (x, y, its spot's sigma), and how bright it is when still.
    fn add(&mut self, way: &[(f32, f32, f32)], alpha: f32) {
        let n = way.len();
        let Some(&(hx, hy, hs)) = way.first() else { return };
        let mut along = [0.0f32; STEPS + 1];
        for k in 1..n {
            along[k] = along[k - 1] + (way[k].0 - way[k - 1].0).hypot(way[k].1 - way[k - 1].1);
        }
        let (tx, ty, ts) = way[n - 1];
        let len = along[n - 1];
        // (never thinner than the screen can show: the same light spread a little wider)
        const FINEST: f32 = 0.4;
        let wide = |s: f32| s.hypot(FINEST);
        let dim = (hs / wide(hs)).powi(2);
        // (drawn out, its light would thin away: part of that made up for, so the streaks stay to be seen)
        let alpha = alpha * dim * (1.0 + len / (2.5 * wide(hs))).powf(0.5);
        let (dx, dy) = if len > 1e-3 {
            let d = (tx - hx).hypot(ty - hy).max(1e-3);
            ((tx - hx) / d, (ty - hy) / d)
        } else {
            (1.0, 0.0)
        };
        // how bright it is `s` along its way: each step's share of the time, its spot swept over that step
        let light = |s: f32| -> f32 {
            let erf = |x: f32| (1.2 * x).tanh();
            if n < 2 {
                return (-0.5 * (s / wide(hs)).powi(2)).exp();
            }
            let sum: f32 = (1..n)
                .map(|k| {
                    let (a, b) = (along[k - 1], along[k]);
                    let w = wide(0.5 * (way[k - 1].2 + way[k].2));
                    if b - a < 0.3 * w {
                        (-0.5 * ((s - 0.5 * (a + b)) / w).powi(2)).exp()
                    } else {
                        let r = std::f32::consts::SQRT_2 * w;
                        0.886_23 * r / (b - a) * (erf((s - a) / r) - erf((s - b) / r))
                    }
                })
                .sum();
            sum / (n - 1) as f32
        };
        let place = |s: f32| -> (f32, f32, f32) {
            if s <= 0.0 || len < 1e-3 {
                return (hx + dx * s, hy + dy * s, wide(hs));
            }
            if s >= len {
                return (tx + dx * (s - len), ty + dy * (s - len), wide(ts));
            }
            let k = along[..n].partition_point(|a| *a <= s).clamp(1, n - 1);
            let u = (s - along[k - 1]) / (along[k] - along[k - 1]).max(1e-4);
            let (a, b) = (way[k - 1], way[k]);
            (a.0 + (b.0 - a.0) * u, a.1 + (b.1 - a.1) * u, wide(a.2 + (b.2 - a.2) * u))
        };
        const ENDS: [f32; 6] = [3.0, 2.2, 1.6, 1.1, 0.7, 0.35];
        let middle = ((len / (1.2 * wide(hs))).ceil() as usize).clamp(1, 14);
        let stations = ENDS
            .iter()
            .map(|e| -e * wide(hs))
            .chain((0..=middle).map(|k| len * k as f32 / middle as f32))
            .chain(ENDS.iter().rev().map(|e| len + e * wide(ts)));
        let (tw, th) = (STREAK.0 as f32, STREAK.1 as f32);
        for (i, s) in stations.enumerate() {
            let (x, y, w) = place(s);
            let v = 0.5 + (alpha * light(s)).clamp(0.0, 1.0) * (th - 1.0);
            let (ox, oy) = (-dy * w * REACH, dx * w * REACH);
            let base = self.mesh.vertices.len() as u32;
            self.mesh.vertices.extend([[x - ox, y - oy], [x, y], [x + ox, y + oy]]);
            self.mesh.paint.extend([[tw - 0.5, v], [0.5, v], [tw - 0.5, v]]);
            if i > 0 {
                let (a, b) = (base - 3, base);
                self.mesh.indices.extend([a, a + 1, b + 1, a, b + 1, b, a + 1, a + 2, b + 2, a + 1, b + 2, b + 1]);
            }
        }
    }

    fn draw(self, d: &mut Vec<OverlayDraw>) {
        if !self.mesh.is_empty() {
            let texels = [STREAK.0, STREAK.1];
            d.push(OverlayDraw::Mesh { mesh: Arc::new(self.mesh), image: FLAKE, texels, color: [1.0; 4] });
        }
    }
}

/// The wind on the snow now: how far it has drifted it, how fast it's drifting it, and how long the shutter's open.
#[derive(Clone, Copy)]
struct Wind {
    drift: f32,
    rate: f32,
    shutter: f32,
}

/// Where a flake is: its middle on the stage, its size, how much it's to be seen, and which of its lives this is (it
/// comes round again).
struct Seen {
    x: f32,
    y: f32,
    size: f32,
    seen: f32,
    life: (i32, i32, i32),
}

fn image_draw(images: &[Arc<ImageData>], slot: usize, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) -> OverlayDraw {
    let img = &images[slot];
    OverlayDraw::Image { x, y, w, h, image: slot, texels: [img.width, img.height], color }
}

impl IntroClock {
    fn setup(&mut self) {
        let mut rng = Rng(0xa11a_c4e5_5eed_0042);
        self.snow = (0..SNOW + SNOW_GUST + SNOW_FRONT)
            .map(|i| {
                let front = i >= SNOW + SNOW_GUST;
                let (size, speed, depth, alpha) = if front {
                    let s = rng.range(14.0, 34.0);
                    (s, rng.range(95.0, 170.0), 7.0 / s, 0.55)
                } else {
                    let s = rng.range(2.5, 9.0);
                    (s, rng.range(35.0, 80.0), 1.0 - 0.07 * (s - 2.5), 0.2 + 0.6 * s / 9.0)
                };
                // (the ones the wind brings: spread out along its way, so it never thins)
                let gust_only = (SNOW..SNOW + SNOW_GUST).contains(&i);
                let depth = if gust_only { rng.range(0.3, 1.7) } else { depth };
                // (the big near ones tumble slowly and wide; the small far ones flit quicker and less)
                let (sway_f, sway_a) = if front {
                    (rng.range(0.35, 0.8), rng.range(18.0, 40.0))
                } else {
                    (rng.range(0.5, 1.6), rng.range(4.0, 16.0) * (0.6 + 0.08 * size))
                };
                let (fall_f, drift_k, glint_f) = (rng.range(0.4, 1.3), rng.range(0.7, 1.35), rng.range(0.6, 2.2));
                Flake {
                    x: rng.range(-300.0, 1580.0),
                    y: rng.range(0.0, 820.0),
                    size,
                    speed,
                    phase: rng.range(0.0, 6.3),
                    depth,
                    alpha,
                    front,
                    gust_only,
                    seed: 0x9e37_79b9_7f4a_7c15u64.wrapping_mul(i as u64 + 1) | 1,
                    sway_f,
                    sway_a,
                    fall_f,
                    drift_k,
                    glint_f,
                }
            })
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_averaged_by_their_light() {
        // (half an opaque white and half nothing: white, half there; opaque ones stay opaque)
        let (white, clear, grey) = ([255u8; 4], [0u8; 4], [101u8, 101, 101, 255]);
        let mut out = [0u8; 4];
        mix(&[(&white, 0.5), (&clear, 0.5)], 0, &mut out);
        assert_eq!(out, [255, 255, 255, 128]);
        mix(&[(&white, 0.3), (&grey, 0.7)], 0, &mut out);
        assert_eq!(out, [147, 147, 147, 255]);
    }

    #[test]
    fn a_flake_is_a_spot_when_still_and_one_even_streak_when_fast() {
        let alpha = |s: &Streaks| -> Vec<f32> {
            s.mesh.paint.as_chunks::<3>().0.iter().map(|p| (p[1][1] - 0.5) / 255.0).collect()
        };
        let mut still = Streaks::default();
        still.add(&[(10.0, 10.0, 2.0); STEPS + 1], 0.5);
        let peak = alpha(&still).into_iter().fold(0.0, f32::max);
        assert!((peak - 0.5).abs() < 0.03, "as bright as it is: {peak}");
        let mut fast = Streaks::default();
        let way: [_; STEPS + 1] = std::array::from_fn(|k| (10.0 + 15.0 * k as f32, 10.0, 2.0));
        fast.add(&way, 0.5);
        let a = alpha(&fast);
        // (its middle: no steps seen in it)
        let middle = &a[a.len() / 2 - 3..a.len() / 2 + 3];
        let (lo, hi) = middle.iter().fold((1.0f32, 0.0f32), |(l, h), v| (l.min(*v), h.max(*v)));
        assert!(hi < 0.5 && lo > 0.05 && hi - lo < 0.1 * hi, "{lo} to {hi}");
        assert!(a[0] < 0.02 && a[a.len() - 1] < 0.02, "nothing at its ends");
        assert!(fast.mesh.indices.iter().all(|i| (*i as usize) < fast.mesh.vertices.len()));
    }
}
