//! The boots', hands' and snowballs' sounds of the On-foot mod, made here: the game's footsteps are in its cutscenes' own
//! sound only, so a run has none. A sound is a movement (a heel and a toe, a landing, a hand) on a material: the crunch
//! of many small grains breaking, the brush of the sole, the ring of what is struck and the weight of the body.
use bevy::math::Vec3;
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::sync::{Arc, OnceLock};

use ssx_assets::sfx::SfxEngine;
use ssx_assets::sfx_override::Samples48;
use ssx_physics::foot::{Snowball, Struck};

const RATE: f32 = 48_000.0;
/// How many takes of a sound there are, and how many sounds play at once.
const TAKES: usize = 4;
const MAX_VOICES: usize = 20;
const VOICE: &str = "FE_Button_SFX_Voice";
/// How hard an axe strikes, as the game's sound of it takes a ride's speed (0 to 1000).
const AXE_STRIKE: i32 = 700;
/// The loudest 50 ms of every sound before its gain, so no material is louder than another by accident.
const LOUDNESS: f32 = 0.17;

/// One contact: when, how hard, how long it presses on, how long it takes to come down (seconds).
#[derive(Clone, Copy)]
struct Press(f32, f32, f32, f32);

struct Move {
    tag: &'static str,
    presses: &'static [Press],
    /// How much the sole brushes, the ground rings and the body weighs.
    brush: f32,
    ring: f32,
    weight: f32,
    gain: f32,
}

const MOVES: [Move; 12] = [
    Move {
        tag: "OnFoot_Step",
        presses: &[Press(0.0, 0.75, 0.07, 0.006), Press(0.10, 0.6, 0.12, 0.030)],
        brush: 0.7,
        ring: 0.7,
        weight: 0.5,
        gain: 0.76,
    },
    Move {
        tag: "OnFoot_Run",
        presses: &[Press(0.0, 1.0, 0.07, 0.004), Press(0.055, 0.7, 0.10, 0.016)],
        brush: 0.8,
        ring: 1.0,
        weight: 1.0,
        gain: 1.20,
    },
    Move {
        tag: "OnFoot_Kick",
        presses: &[Press(0.0, 1.0, 0.06, 0.003), Press(0.07, 0.5, 0.17, 0.040)],
        brush: 1.0,
        ring: 0.9,
        weight: 0.7,
        gain: 1.05,
    },
    Move {
        tag: "OnFoot_Reach",
        presses: &[Press(0.0, 0.7, 0.04, 0.008), Press(0.06, 0.5, 0.13, 0.050)],
        brush: 1.3,
        ring: 0.35,
        weight: 0.1,
        gain: 0.60,
    },
    // (an ice axe's pick: hard, at once, no sole behind it; the game's own strikes play on snow, ice and rock)
    Move {
        tag: "OnFoot_Axe",
        presses: &[Press(0.0, 1.0, 0.035, 0.002), Press(0.05, 0.35, 0.09, 0.012)],
        brush: 0.25,
        ring: 1.6,
        weight: 0.35,
        gain: 1.15,
    },
    Move {
        tag: "OnFoot_Jump",
        presses: &[Press(0.0, 0.7, 0.10, 0.030)],
        brush: 1.2,
        ring: 0.4,
        weight: 0.3,
        gain: 0.72,
    },
    Move {
        tag: "OnFoot_Land",
        presses: &[Press(0.0, 1.0, 0.11, 0.003), Press(0.035, 0.9, 0.22, 0.010)],
        brush: 0.8,
        ring: 1.2,
        weight: 1.8,
        gain: 2.10,
    },
    Move {
        tag: "OnFoot_Slam",
        presses: &[Press(0.0, 1.0, 0.16, 0.003), Press(0.03, 1.0, 0.30, 0.008), Press(0.12, 0.5, 0.35, 0.040)],
        brush: 1.0,
        ring: 1.3,
        weight: 2.6,
        gain: 2.60,
    },
    Move {
        tag: "OnFoot_Roll",
        presses: &[
            Press(0.06, 0.6, 0.20, 0.050),
            Press(0.26, 1.0, 0.22, 0.040),
            Press(0.46, 0.8, 0.20, 0.050),
            Press(0.68, 0.9, 0.12, 0.010),
        ],
        brush: 1.5,
        ring: 0.5,
        weight: 1.2,
        gain: 1.05,
    },
    // (heard again and again while the rider slides, each over the end of the last)
    Move {
        tag: "OnFoot_Skid",
        presses: &[Press(0.0, 0.8, 0.75, 0.160)],
        brush: 2.4,
        ring: 0.0,
        weight: 0.0,
        gain: 0.52,
    },
    Move {
        tag: "OnFoot_Burst",
        presses: &[Press(0.0, 1.0, 0.05, 0.002), Press(0.02, 0.7, 0.20, 0.008), Press(0.09, 0.3, 0.30, 0.030)],
        brush: 1.1,
        ring: 0.5,
        weight: 1.3,
        gain: 2.30,
    },
    // (a snowball on a rider's jacket: a dull slap, the snow falling off it)
    Move {
        tag: "OnFoot_Hit",
        presses: &[Press(0.0, 1.0, 0.045, 0.0015), Press(0.012, 0.8, 0.09, 0.004), Press(0.13, 0.25, 0.28, 0.040)],
        brush: 0.7,
        ring: 0.0,
        weight: 3.2,
        gain: 2.70,
    },
];

struct Stuff {
    name: &'static str,
    /// Grains a second at full press, their pitches, and how uneven they are (a crust snaps, powder doesn't).
    grains: f32,
    band: (f32, f32),
    snap: i32,
    crunch: f32,
    /// The sole's brush: how loud, where it lies.
    brush: (f32, f32, f32),
    /// What rings when struck: pitch, time to fade (seconds), loudness.
    ring: &'static [(f32, f32, f32)],
    /// The body's weight: how loud, how deep.
    thud: (f32, f32),
    /// Drops of water.
    drops: f32,
}

const STUFFS: [Stuff; 8] = [
    Stuff {
        name: "Snow",
        grains: 2600.0,
        band: (420.0, 3600.0),
        snap: 3,
        crunch: 1.0,
        brush: (0.34, 350.0, 2600.0),
        ring: &[],
        thud: (0.42, 72.0),
        drops: 0.0,
    },
    Stuff {
        name: "Crust",
        grains: 1500.0,
        band: (650.0, 5200.0),
        snap: 6,
        crunch: 1.15,
        brush: (0.20, 600.0, 3600.0),
        ring: &[(310.0, 0.016, 0.22), (540.0, 0.012, 0.16)],
        thud: (0.40, 82.0),
        drops: 0.0,
    },
    Stuff {
        name: "Wet",
        grains: 1500.0,
        band: (280.0, 2300.0),
        snap: 3,
        crunch: 0.7,
        brush: (0.60, 220.0, 1700.0),
        ring: &[],
        thud: (0.48, 70.0),
        drops: 1.0,
    },
    Stuff {
        name: "Powder",
        grains: 3600.0,
        band: (340.0, 2900.0),
        snap: 3,
        crunch: 0.85,
        brush: (0.55, 200.0, 1800.0),
        ring: &[],
        thud: (0.50, 60.0),
        drops: 0.0,
    },
    Stuff {
        name: "Rock",
        grains: 420.0,
        band: (900.0, 5200.0),
        snap: 4,
        crunch: 0.50,
        brush: (0.24, 700.0, 4200.0),
        ring: &[
            (190.0, 0.018, 0.7),
            (430.0, 0.013, 0.8),
            (910.0, 0.009, 0.6),
            (1740.0, 0.006, 0.4),
            (2900.0, 0.004, 0.2),
        ],
        thud: (0.42, 98.0),
        drops: 0.0,
    },
    Stuff {
        name: "Ice",
        grains: 330.0,
        band: (1500.0, 7500.0),
        snap: 5,
        crunch: 0.50,
        brush: (0.16, 1300.0, 5200.0),
        ring: &[
            (260.0, 0.022, 0.6),
            (720.0, 0.018, 0.5),
            (1580.0, 0.015, 0.35),
            (2730.0, 0.013, 0.24),
            (4350.0, 0.009, 0.14),
        ],
        thud: (0.34, 92.0),
        drops: 0.0,
    },
    Stuff {
        name: "Wood",
        grains: 260.0,
        band: (700.0, 3400.0),
        snap: 4,
        crunch: 0.26,
        brush: (0.15, 450.0, 2400.0),
        ring: &[
            (118.0, 0.060, 0.9),
            (236.0, 0.045, 0.8),
            (415.0, 0.028, 0.55),
            (690.0, 0.018, 0.35),
            (1180.0, 0.010, 0.2),
        ],
        thud: (0.40, 84.0),
        drops: 0.0,
    },
    Stuff {
        name: "Metal",
        grains: 260.0,
        band: (1200.0, 5600.0),
        snap: 4,
        crunch: 0.25,
        brush: (0.14, 900.0, 4200.0),
        ring: &[
            (146.0, 0.085, 0.7),
            (392.0, 0.110, 0.50),
            (623.0, 0.095, 0.36),
            (1087.0, 0.070, 0.22),
            (1712.0, 0.050, 0.14),
            (2840.0, 0.030, 0.08),
        ],
        thud: (0.36, 88.0),
        drops: 0.0,
    },
];

struct Noise(u64);

impl Noise {
    fn new(seed: u64) -> Noise {
        let mut n = Noise(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        for _ in 0..8 {
            n.next();
        }
        n
    }

    /// 0 to 1.
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    fn both(&mut self) -> f32 {
        self.next() * 2.0 - 1.0
    }
}

/// How hard a contact presses at a time.
fn press(t: f32, Press(at, hard, long, rise): Press) -> f32 {
    let t = t - at;
    if t <= 0.0 {
        return 0.0;
    }
    let up = (t / rise).min(1.0);
    hard * up * up * (3.0 - 2.0 * up) * (-(t - rise).max(0.0) * 3.0 / long).exp()
}

/// Adds a tone that fades, struck no harder than a boot's sole can.
fn strike(out: &mut [f32], at: f32, pitch: f32, fade: f32, loud: f32, rise: f32) {
    let from = ((at * RATE) as usize).min(out.len());
    let w = TAU * pitch / RATE;
    for (k, o) in out[from..].iter_mut().take((fade * 7.0 * RATE) as usize).enumerate() {
        let t = k as f32 / RATE;
        *o += loud * (w * k as f32).sin() * (-t / fade).exp() * (t / rise).min(1.0);
    }
}

fn make(m: &Move, s: &Stuff, take: usize) -> Samples48 {
    let seed = m.tag.bytes().chain(s.name.bytes()).fold(7u64, |a, b| a.wrapping_mul(131) + b as u64);
    let mut n = Noise::new(seed.wrapping_mul(16) + take as u64);
    // (no two steps alike: when the toe follows, how hard each part comes down)
    let presses: Vec<Press> = (m.presses.iter().enumerate())
        .map(|(k, p)| {
            let at = if k == 0 { p.0 } else { p.0 * (0.86 + 0.28 * n.next()) };
            Press(at, p.1 * (0.85 + 0.3 * n.next()), p.2 * (0.9 + 0.2 * n.next()), p.3)
        })
        .collect();
    let tail = if m.ring > 0.0 { s.ring.iter().map(|r| r.1 * 5.0).fold(0.0, f32::max) } else { 0.0 };
    let seconds = presses.iter().map(|p| p.0 + p.3 + (p.2 * 1.9).max(tail)).fold(0.15, f32::max);
    let len = (seconds * RATE) as usize;
    let load: Vec<f32> = (0..len).map(|k| presses.iter().map(|p| press(k as f32 / RATE, *p)).sum()).collect();

    // The crunch: grains breaking where the weight grows or lies, many faint and a few loud.
    let mut crunch = vec![0.0f32; len];
    for _ in 0..(s.grains * seconds) as usize {
        let at = n.next() * seconds;
        let pressed = load[((at * RATE) as usize).min(len - 1)];
        let loud = pressed * n.next().powi(s.snap) * n.both().signum();
        if loud.abs() < 1e-3 {
            continue;
        }
        let pitch = s.band.0 * (s.band.1 / s.band.0).powf(n.next());
        let fade = (1.1 + 1.6 * n.next()) / pitch;
        // (the higher grains quieter, as real ones are)
        strike(&mut crunch, at, pitch, fade, loud * (s.band.0 / pitch).powf(0.35), 0.00025);
    }
    // The brush: noise through a band, as uneven as the ground.
    let mut brush = vec![0.0f32; len];
    let (a, b) = (1.0 - (-TAU * s.brush.1 / RATE).exp(), 1.0 - (-TAU * s.brush.2 / RATE).exp());
    let slow = 1.0 - (-TAU * 85.0 / RATE).exp();
    let (mut low, mut high, mut high2, mut rough, mut rough2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for (k, o) in brush.iter_mut().enumerate() {
        high += (n.both() - high) * b;
        high2 += (high - high2) * b;
        low += (high2 - low) * a;
        rough += (n.both() - rough) * slow;
        rough2 += (rough - rough2) * slow;
        *o = (high2 - low) * load[k] * (0.45 + 22.0 * rough2.abs()).min(2.2);
    }
    let mut body = vec![0.0f32; len];
    for (k, p) in presses.iter().enumerate() {
        // Hard contacts ring and weigh; what follows the first, less.
        let hit = p.1 * (0.004 / p.3).min(1.0).sqrt() * if k == 0 { 1.0 } else { 0.55 };
        for &(pitch, fade, loud) in s.ring {
            let pitch = pitch * (0.96 + 0.08 * n.next());
            let loud = loud * (0.75 + 0.5 * n.next());
            strike(&mut body, p.0, pitch, fade, 0.5 * m.ring * hit * loud, 0.0012);
        }
        let deep = s.thud.1 * (0.93 + 0.14 * n.next());
        let from = ((p.0 * RATE) as usize).min(len);
        for (j, o) in body[from..].iter_mut().take((0.22 * RATE) as usize).enumerate() {
            let t = j as f32 / RATE;
            // (falls in pitch as the ground gives)
            let turn = TAU * deep * (t + 0.012 * (1.0 - (-t / 0.018).exp()));
            *o += s.thud.0 * m.weight * hit * turn.sin() * (-t * 24.0).exp() * (t / 0.004).min(1.0);
        }
    }
    for _ in 0..(s.drops * 26.0 * seconds) as usize {
        let at = n.next() * seconds;
        let loud = load[((at * RATE) as usize).min(len - 1)] * (0.06 + 0.2 * n.next());
        let (pitch, fade) = (480.0 + 1500.0 * n.next().powi(2), 0.006 + 0.012 * n.next());
        let from = ((at * RATE) as usize).min(len);
        for (j, o) in body[from..].iter_mut().take((fade * 6.0 * RATE) as usize).enumerate() {
            let t = j as f32 / RATE;
            *o += loud * (TAU * pitch * t * (1.0 + 9.0 * t)).sin() * (-t / fade).exp() * (t / 0.0015).min(1.0);
        }
    }

    let level = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32).sqrt().max(1e-6);
    let (c, r) = (s.crunch * 0.14 / level(&crunch), s.brush.0 * m.brush * 0.14 / level(&brush));
    let mut out: Vec<f32> = (0..len).map(|k| crunch[k] * c + brush[k] * r + body[k]).collect();
    let window = (0.05 * RATE) as usize;
    let loudest = out.chunks(window / 2).map(level).fold(1e-6, f32::max);
    for (k, o) in out.iter_mut().enumerate() {
        let left = ((seconds - k as f32 / RATE) / 0.03).clamp(0.0, 1.0);
        // (its peaks rounded off, not cut)
        *o = (*o * LOUDNESS / loudest * 1.1).tanh() * left;
    }
    Samples48 { file: format!("{}_{} {take}", m.tag, s.name), channels: 1, samples: out }
}

type Takes = HashMap<String, (f32, OnceLock<Vec<Arc<Samples48>>>, usize, usize)>;

fn takes() -> &'static Takes {
    static MADE: OnceLock<Takes> = OnceLock::new();
    MADE.get_or_init(|| {
        let all = (0..MOVES.len()).flat_map(|m| (0..STUFFS.len()).map(move |s| (m, s)));
        all.map(|(m, s)| (format!("{}_{}", MOVES[m].tag, STUFFS[s].name), (MOVES[m].gain, OnceLock::new(), m, s)))
            .collect()
    })
}

fn set((_, made, m, s): &(f32, OnceLock<Vec<Arc<Samples48>>>, usize, usize)) -> &[Arc<Samples48>] {
    made.get_or_init(|| (0..TAKES).map(|k| Arc::new(make(&MOVES[*m], &STUFFS[*s], k))).collect())
}

/// Makes the sounds in the background, so the first step doesn't wait for them.
pub fn warm() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new().name("foot-sounds".into()).spawn(|| {
            whoosh();
            for of in takes().values() {
                set(of);
            }
        });
    });
}

/// Plays a sound by its tag; false when the tag is none of these.
pub fn play(engine: &mut SfxEngine, tag: &str, turn: &mut u32) -> bool {
    if !tag.starts_with("OnFoot_") {
        return false;
    }
    // The game's ice axe strikes by its classes of surface; it has none on wood or metal.
    let class = match tag.strip_prefix("OnFoot_Axe_") {
        Some("Crust") => Some(1),
        Some("Snow" | "Wet" | "Powder") => Some(2),
        Some("Ice") => Some(3),
        Some("Rock") => Some(4),
        _ => None,
    };
    if let Some(class) = class
        && let Some(h) = engine.call("SFX_Ice_Axe_Impact", &[AXE_STRIKE, class])
    {
        engine.stop(h);
        return true;
    }
    if !takes().contains_key(tag) {
        return false;
    }
    start(engine, tag, turn, false);
    true
}

/// Starts one of the sounds made here, to be `placed` somewhere or just heard; the voice it plays on.
fn start(engine: &mut SfxEngine, tag: &str, turn: &mut u32, placed: bool) -> Option<u32> {
    let of = takes().get(tag)?;
    if engine.mixer.released_voices() >= MAX_VOICES {
        return None;
    }
    let (patch, voice) = engine.mixer.voice_table().values().find(|(_, v)| v == VOICE).cloned()?;
    // (never the same take twice running; the pitch and loudness go round on their own)
    *turn = turn.wrapping_add(1);
    let pitch = 0.94 + 0.03 * ((*turn * 7) % 5) as f32;
    let gain = of.0 * (0.88 + 0.06 * ((*turn * 5) % 7) as f32 / 1.5);
    let set = set(of);
    let take = set[*turn as usize % set.len()].clone();
    let take = if placed { both_sides(&take) } else { take };
    let h = engine.mixer.start_package(&patch, &voice, take, pitch, gain, tag.to_string())?;
    engine.mixer.release_when_ended(h);
    Some(h)
}

/// A snowball's whoosh through the air: noise in a band that flutters as the ball turns, at its loudest as it leaves the
/// hand.
fn whoosh() -> &'static Arc<Samples48> {
    static MADE: OnceLock<Arc<Samples48>> = OnceLock::new();
    MADE.get_or_init(|| {
        let mut n = Noise::new(0x50F7_BA11);
        let len = (WHOOSH_TIME * RATE) as usize;
        let keep = |hz: f32| 1.0 - (-TAU * hz / RATE).exp();
        let (mut a, mut b, mut low, mut slow) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let mut out: Vec<f32> = (0..len)
            .map(|k| {
                let t = k as f32 / RATE;
                // (the air's pitch falls from the throw's snap to the flight's)
                let top = keep(900.0 + 2400.0 * (-t * 7.0).exp());
                a += (n.both() - a) * top;
                b += (a - b) * top;
                low += (b - low) * keep(330.0);
                slow += (n.both() - slow) * keep(14.0);
                let flutter = 1.0 + 0.22 * (TAU * 23.0 * t).sin() + 5.0 * slow;
                let level =
                    (t / 0.018).min(1.0) * (0.45 + 0.55 * (-t * 5.0).exp()) * ((WHOOSH_TIME - t) / 0.4).min(1.0);
                (b - low) * flutter.clamp(0.4, 1.7) * level
            })
            .collect();
        let peak = out.iter().fold(1e-6f32, |m, x| m.max(x.abs()));
        out.iter_mut().for_each(|x| *x = (*x / peak * 1.3).tanh() * 0.8);
        both_sides(&Samples48 { file: "OnFoot_Throw".into(), channels: 1, samples: out })
    })
}

const WHOOSH_TIME: f32 = 2.4;
const WHOOSH_GAIN: f32 = 1.5;
const SOUND_SPEED: f32 = 343.0;

/// The snowballs' sounds, each where its ball is: the whoosh that flies with it, the burst where it hits.
#[derive(Default)]
pub struct Snowballs {
    /// The whooshes: the ball's number, the voice.
    flying: Vec<(u32, u32)>,
    /// The last throw and the bursts heard.
    thrown: u32,
    burst: Vec<u32>,
}

/// A sound for both sides, to be moved between them.
fn both_sides(s: &Samples48) -> Arc<Samples48> {
    let samples = s.samples.iter().flat_map(|x| [*x, *x]).collect();
    Arc::new(Samples48 { file: s.file.clone(), channels: 2, samples })
}

/// How loud the left and the right hear something from a camera, and how far off it is (metres). Never quite gone on
/// one side: it is out in the open, not at an ear.
fn heard_at(camera: ([f32; 3], [f32; 3]), at: Vec3) -> ([f32; 2], f32) {
    let (eye, look) = (Vec3::from_array(camera.0), Vec3::from_array(camera.1));
    let d = at - eye;
    let right = look.cross(Vec3::Y).normalize_or(Vec3::X);
    let aside = 0.8 * d.dot(right) / d.length().max(1.0);
    // (as loud altogether wherever it is; heard alike in the middle)
    ([(1.0 - aside).sqrt(), (1.0 + aside).sqrt()], d.length())
}

impl Snowballs {
    pub fn frame(
        &mut self,
        engine: &mut SfxEngine,
        balls: &[Snowball],
        camera: Option<([f32; 3], [f32; 3])>,
        turn: &mut u32,
    ) {
        let Some(camera) = camera else { return };
        // (a rewind takes the throws back)
        let newest = balls.iter().map(|b| b.number).max().unwrap_or(self.thrown);
        self.thrown = self.thrown.min(newest);
        self.burst.retain(|n| balls.iter().any(|b| b.number == *n && b.burst.is_some()));
        for b in balls {
            if b.number > self.thrown && b.burst.is_none() {
                self.start(engine, b.number);
            }
            let (sides, far) = heard_at(camera, b.position);
            if b.burst.is_some_and(|(_, t)| t < 0.2) && !self.burst.contains(&b.number) {
                self.burst.push(b.number);
                let tag = match b.on {
                    Struck::Rider => "OnFoot_Hit_Snow".to_string(),
                    Struck::Ground(g) => format!("OnFoot_Burst_{g:?}"),
                    Struck::Nothing => "OnFoot_Burst_Snow".to_string(),
                };
                // (heard a long way off, or a far throw's hit would be silent)
                let loud = (14.0 / (10.0 + far)).clamp(0.30, 1.0);
                if let Some(h) = start(engine, &tag, turn, true) {
                    engine.mixer.place_pcm(h, sides.map(|s| s * loud), 1.0 - 0.10 * (1.0 - loud));
                }
            }
        }
        self.thrown = self.thrown.max(newest);
        let eye = Vec3::from_array(camera.0);
        self.flying.retain(|&(number, voice)| {
            if engine.mixer.pcm_left(voice).is_none() {
                return false;
            }
            let Some(b) = balls.iter().find(|b| b.number == number && b.burst.is_none()) else {
                engine.mixer.fade_pcm(voice, 0.04);
                return false;
            };
            let (sides, far) = heard_at(camera, b.position);
            let away = b.velocity.dot((b.position - eye).normalize_or_zero());
            let pitch = SOUND_SPEED / (SOUND_SPEED + away);
            engine.mixer.place_pcm(voice, sides.map(|s| s * (7.0 / (5.0 + far)).min(1.0)), pitch);
            true
        });
    }

    fn start(&mut self, engine: &mut SfxEngine, number: u32) {
        let Some((patch, voice)) = engine.mixer.voice_table().values().find(|(_, v)| v == VOICE).cloned() else {
            return;
        };
        let tag = "OnFoot_Throw".to_string();
        let Some(h) = engine.mixer.start_package(&patch, &voice, whoosh().clone(), 1.0, WHOOSH_GAIN, tag) else {
            return;
        };
        engine.mixer.release_when_ended(h);
        self.flying.push((number, h));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sounds_are_short_heard_and_end_in_silence() {
        assert_eq!(takes().len(), MOVES.len() * STUFFS.len());
        for (tag, of) in takes() {
            let set = set(of);
            assert_eq!(set.len(), TAKES);
            for s in set {
                let peak = s.samples.iter().fold(0.0f32, |a, b| a.max(b.abs()));
                assert!((0.25..=1.0).contains(&peak), "{tag}: {peak}");
                assert!(s.samples.len() < 90_000 && s.samples.last().is_some_and(|x| x.abs() < 0.01), "{tag}");
            }
            assert_ne!(set[0].samples, set[1].samples, "{tag}");
        }
        assert!(takes().contains_key("OnFoot_Hit_Snow") && takes().contains_key("OnFoot_Burst_Snow"));
    }

    #[test]
    fn a_snowball_is_heard_on_its_side() {
        let camera = ([0.0, 2.0, 0.0], [0.0, 0.0, -1.0]);
        let (ahead, far) = heard_at(camera, Vec3::new(0.0, 2.0, -20.0));
        assert!((ahead[0] - ahead[1]).abs() < 1e-5 && (far - 20.0).abs() < 1e-4);
        let (right, _) = heard_at(camera, Vec3::new(20.0, 2.0, -2.0));
        assert!(right[1] > 2.5 * right[0] && right[0] > 0.2, "{right:?}");
        let w = whoosh();
        assert!(w.channels == 2 && w.samples.len() == 2 * (WHOOSH_TIME * RATE) as usize);
        assert!(w.samples.last().is_some_and(|x| x.abs() < 0.01));
    }
}
