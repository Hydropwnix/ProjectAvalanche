// PORT(choice): the disc has no sound of a rider off the board, so these are made here (the contributor's synthesis:
// 11 movements × 8 grounds × 4 takes and the whoosh); heard with the board centre's 3-D rules (`SCRIPT_EMITTER`:
// attribdb.vlt 0x137F962D, no Doppler) on buses that copy `Board_Center_BUS`, so the in-game sound volume and the
// launcher's sound trim apply as to the board. The contributor's version played them on the menus' bus (the menu /
// HUD volume) with a pan and a Doppler of its own.

use std::collections::HashMap;
use std::f32::consts::TAU;
use std::sync::{Arc, OnceLock};

use ssx_assets::sfx::{SCRIPT_EMITTER, SfxEngine};
use ssx_assets::sfx_dsp::sound3d::Emitter;
use ssx_assets::sfx_game::SurfaceWeights;
use ssx_assets::sfx_mixer::Mixer;
use ssx_assets::sfx_override::Samples48;
use ssx_physics::foot::{MAX_BALLS, Snowball, Struck};

const RATE: f32 = 48_000.0;
const TAKES: usize = 4;
const MAX_VOICES: usize = 20;
const VOICE: &str = "FE_Button_SFX_Voice";
const AXE_STRIKE: i32 = 700;
const LOUDNESS: f32 = 0.17;

pub const FOOT_BUSES: [&str; 1 + MAX_BALLS] = [
    "OnFoot_Feet_BUS",
    "OnFoot_Ball_0_BUS",
    "OnFoot_Ball_1_BUS",
    "OnFoot_Ball_2_BUS",
    "OnFoot_Ball_3_BUS",
    "OnFoot_Ball_4_BUS",
    "OnFoot_Ball_5_BUS",
    "OnFoot_Ball_6_BUS",
    "OnFoot_Ball_7_BUS",
];

#[derive(Clone, Copy)]
struct Press(f32, f32, f32, f32);

struct Move {
    tag: &'static str,
    presses: &'static [Press],
    brush: f32,
    ring: f32,
    weight: f32,
    gain: f32,
}

const MOVES: [Move; 11] = [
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
    grains: f32,
    band: (f32, f32),
    snap: i32,
    crunch: f32,
    brush: (f32, f32, f32),
    ring: &'static [(f32, f32, f32)],
    thud: (f32, f32),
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

fn press(t: f32, Press(at, hard, long, rise): Press) -> f32 {
    let t = t - at;
    if t <= 0.0 {
        return 0.0;
    }
    let up = (t / rise).min(1.0);
    hard * up * up * (3.0 - 2.0 * up) * (-(t - rise).max(0.0) * 3.0 / long).exp()
}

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
        strike(&mut crunch, at, pitch, fade, loud * (s.band.0 / pitch).powf(0.35), 0.00025);
    }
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

pub fn warm() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let made = std::thread::Builder::new().name("foot-sounds".into()).spawn(|| {
            whoosh();
            for of in takes().values() {
                set(of);
            }
        });
        if let Err(e) = made {
            ssx_core::eprintln!("sfx: the sounds on foot are made at their first use (no thread: {e})");
        }
    });
}

const WHOOSH_TIME: f32 = 2.4;
const WHOOSH_GAIN: f32 = 1.5;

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
        Arc::new(Samples48 { file: "OnFoot_Throw".into(), channels: 1, samples: out })
    })
}

#[derive(Clone, Copy, Debug)]
pub struct FootFrame {
    pub feet: [f32; 3],
    pub balls: [Option<Snowball>; MAX_BALLS],
    pub rewinding: bool,
}

#[derive(Clone, Copy, Debug)]
struct BallSound {
    number: u32,
    whoosh: Option<u32>,
    burst: bool,
}

#[derive(Default)]
pub struct FootSounds {
    turn: u32,
    buses: Option<bool>,
    balls: [Option<BallSound>; MAX_BALLS],
    placed: [Option<[f32; 3]>; MAX_BALLS],
    fading: Vec<u32>,
    paused: bool,
}

const BURST_HEARD: f32 = 0.2;
const WHOOSH_FADE: f32 = 0.04;

trait Voices {
    fn voice(&self) -> Option<(String, String)>;
    fn start(
        &mut self,
        at: &(String, String),
        sample: Arc<Samples48>,
        pitch: f32,
        gain: f32,
        label: &str,
    ) -> Option<u32>;
    fn route(&mut self, h: u32, bus: &str) -> bool;
    fn hand_over(&mut self, h: u32);
    fn handed_over(&self) -> usize;
    fn remaining(&mut self, h: u32) -> Option<f32>;
    fn fade(&mut self, h: u32, secs: f32);
    fn pause(&mut self, h: u32, paused: bool);
}

impl Voices for Mixer {
    fn voice(&self) -> Option<(String, String)> {
        self.voice_table().values().find(|(_, v)| v == VOICE).cloned()
    }
    fn start(
        &mut self,
        at: &(String, String),
        sample: Arc<Samples48>,
        pitch: f32,
        gain: f32,
        label: &str,
    ) -> Option<u32> {
        self.start_package(&at.0, &at.1, sample, pitch, gain, label.to_string())
    }
    fn route(&mut self, h: u32, bus: &str) -> bool {
        self.route_pcm(h, bus)
    }
    fn hand_over(&mut self, h: u32) {
        self.release_when_ended(h);
    }
    fn handed_over(&self) -> usize {
        self.released_voices()
    }
    fn remaining(&mut self, h: u32) -> Option<f32> {
        self.pcm_remaining(h)
    }
    fn fade(&mut self, h: u32, secs: f32) {
        self.fade_pcm(h, secs);
    }
    fn pause(&mut self, h: u32, paused: bool) {
        self.pause_pcm(h, paused);
    }
}

impl FootSounds {
    pub fn play(&mut self, engine: &mut SfxEngine, tag: &str, weights: &SurfaceWeights) -> bool {
        if tag.starts_with("OnFoot_Axe") {
            let class = ssx_assets::sfx_game::SurfaceSummary::new(weights).class(0, &engine.tuning).clamp(1, 4);
            if let Some(h) = engine.call("SFX_Ice_Axe_Impact", &[AXE_STRIKE, class]) {
                engine.stop(h);
            }
            return true;
        }
        if !tag.starts_with("OnFoot_") || !takes().contains_key(tag) {
            return false;
        }
        if self.buses == Some(true) {
            self.start(&mut engine.mixer, tag, 0);
        }
        true
    }

    fn start(&mut self, v: &mut impl Voices, tag: &str, bus: usize) {
        let Some(of) = takes().get(tag) else { return };
        if v.handed_over() >= MAX_VOICES {
            return;
        }
        let Some(at) = v.voice() else { return };
        self.turn = self.turn.wrapping_add(1);
        let pitch = 0.94 + 0.03 * (self.turn.wrapping_mul(7) % 5) as f32;
        let gain = of.0 * (0.88 + 0.06 * (self.turn.wrapping_mul(5) % 7) as f32 / 1.5);
        let takes = set(of);
        let take = takes[self.turn as usize % takes.len()].clone();
        let Some(h) = v.start(&at, take, pitch, gain, tag) else { return };
        v.route(h, FOOT_BUSES[bus]);
        v.hand_over(h);
    }

    fn whoosh(v: &mut impl Voices, slot: usize) -> Option<u32> {
        let at = v.voice()?;
        let h = v.start(&at, whoosh().clone(), 1.0, WHOOSH_GAIN, "OnFoot_Throw")?;
        v.route(h, FOOT_BUSES[1 + slot]);
        Some(h)
    }

    fn fade(&mut self, v: &mut impl Voices, h: u32) {
        v.fade(h, WHOOSH_FADE);
        v.pause(h, false);
        self.fading.push(h);
    }

    pub fn frame(
        &mut self,
        engine: &mut SfxEngine,
        f: Option<&FootFrame>,
        camera: Option<([f32; 3], [f32; 3])>,
        (paused, dt): (bool, f32),
    ) {
        let f = f.filter(|_| !paused && self.ready(engine));
        self.voices(&mut engine.mixer, f, paused);
        let Some(f) = f else { return };
        let mut emitters = Vec::with_capacity(FOOT_BUSES.len());
        emitters.push(emitter(FOOT_BUSES[0], f.feet));
        for (k, ball) in f.balls.iter().enumerate() {
            if let Some(b) = ball {
                self.placed[k] = Some(b.position.to_array());
            } else if self.placed[k].is_some() && engine.bus_senders(FOOT_BUSES[1 + k]) == 0 {
                self.placed[k] = None;
            }
            if let Some(at) = self.placed[k] {
                emitters.push(emitter(FOOT_BUSES[1 + k], at));
            }
        }
        engine.sound3d_frame_scripts(camera, &emitters, dt);
    }

    fn ready(&mut self, engine: &mut SfxEngine) -> bool {
        if self.buses.is_none() {
            let made = engine.mixer.graph.add_bus_copies("Board_Center_BUS", &FOOT_BUSES);
            self.buses = Some(made == FOOT_BUSES.len());
            if made != FOOT_BUSES.len() {
                ssx_core::eprintln!("sfx: no copies of Board_Center_BUS for the sounds on foot ({made}): none plays");
            }
        }
        self.buses == Some(true)
    }

    fn voices(&mut self, v: &mut impl Voices, f: Option<&FootFrame>, paused: bool) {
        if !self.fading.is_empty() {
            self.fading.retain(|&h| v.remaining(h).is_some());
        }
        if paused != self.paused {
            self.paused = paused;
            for h in self.balls.iter().flatten().filter_map(|b| b.whoosh) {
                v.pause(h, paused);
            }
        }
        let Some(f) = f else { return };
        for (k, ball) in f.balls.iter().enumerate() {
            let mut sound = self.balls[k];
            if sound.is_some_and(|s| ball.is_none_or(|b| b.number != s.number))
                && let Some(h) = sound.take().and_then(|s| s.whoosh)
            {
                self.fade(v, h);
            }
            if let Some(b) = ball {
                let s = sound.get_or_insert_with(|| BallSound {
                    number: b.number,
                    whoosh: if b.burst.is_none() && !f.rewinding { Self::whoosh(v, k) } else { None },
                    burst: b.burst.is_some(),
                });
                if let (Some((_, t)), false) = (b.burst, s.burst) {
                    s.burst = true;
                    if let Some(h) = s.whoosh.take() {
                        self.fade(v, h);
                    }
                    if t < BURST_HEARD && !f.rewinding {
                        let tag = match b.on {
                            Struck::Rider => "OnFoot_Hit_Snow".to_string(),
                            Struck::Ground(g) => format!("OnFoot_Burst_{g:?}"),
                            Struck::Nothing => "OnFoot_Burst_Snow".to_string(),
                        };
                        self.start(v, &tag, 1 + k);
                    }
                }
                if let Some(h) = s.whoosh
                    && v.remaining(h).is_none()
                {
                    s.whoosh = None;
                }
            }
            self.balls[k] = sound;
        }
    }

    pub fn respawn(&mut self, engine: &mut SfxEngine) {
        self.let_go(&mut engine.mixer);
    }

    fn let_go(&mut self, v: &mut impl Voices) {
        for k in 0..MAX_BALLS {
            if let Some(h) = self.balls[k].take().and_then(|b| b.whoosh) {
                self.fade(v, h);
            }
        }
    }
}

fn emitter(bus: &'static str, at: [f32; 3]) -> Emitter {
    Emitter { bus, settings: SCRIPT_EMITTER, base: at, rotation: [0.0, 0.0, 0.0, 1.0], velocity: [0.0; 3] }
}

#[cfg(test)]
mod tests;
