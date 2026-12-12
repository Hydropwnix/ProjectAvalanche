//! The boots' and the snowballs' sounds of the On-foot mod, made here: the game's snow footsteps are in its cutscenes'
//! own sound only, so a run has none. A sound is a crunch of many short grains of noise, some with a low thud under it.
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::sync::{Arc, OnceLock};

use ssx_assets::sfx::SfxEngine;
use ssx_assets::sfx_override::Samples48;

const RATE: f32 = 48_000.0;
/// How many takes of a sound there are, and how many sounds play at once.
const TAKES: usize = 5;
const MAX_VOICES: usize = 16;
const VOICE: &str = "FE_Button_SFX_Voice";

struct Crunch {
    tag: &'static str,
    /// When the boot presses in, how hard and for how long (seconds): a heel, then a toe.
    presses: &'static [(f32, f32, f32)],
    grains: f32,
    /// The grains' pitch, low to high.
    band: (f32, f32),
    thud: f32,
    gain: f32,
}

const CRUNCHES: [Crunch; 8] = [
    Crunch {
        tag: "OnFoot_Step",
        presses: &[(0.0, 0.8, 0.10), (0.11, 0.6, 0.12)],
        grains: 1500.0,
        band: (900.0, 4200.0),
        thud: 0.16,
        gain: 0.75,
    },
    Crunch {
        tag: "OnFoot_Run",
        presses: &[(0.0, 1.0, 0.09), (0.06, 0.7, 0.10)],
        grains: 1900.0,
        band: (800.0, 4600.0),
        thud: 0.34,
        gain: 0.97,
    },
    Crunch {
        tag: "OnFoot_Jump",
        presses: &[(0.0, 0.7, 0.08)],
        grains: 1700.0,
        band: (1000.0, 5000.0),
        thud: 0.10,
        gain: 0.79,
    },
    Crunch {
        tag: "OnFoot_Land",
        presses: &[(0.0, 1.0, 0.16), (0.03, 0.9, 0.22)],
        grains: 2200.0,
        band: (600.0, 3800.0),
        thud: 0.75,
        gain: 1.36,
    },
    Crunch {
        tag: "OnFoot_Slam",
        presses: &[(0.0, 1.0, 0.20), (0.02, 1.0, 0.30), (0.09, 0.5, 0.35)],
        grains: 2600.0,
        band: (380.0, 3200.0),
        thud: 1.0,
        gain: 1.75,
    },
    Crunch {
        tag: "OnFoot_Roll",
        presses: &[(0.10, 0.7, 0.22), (0.27, 1.0, 0.26), (0.44, 0.8, 0.24), (0.62, 0.9, 0.16)],
        grains: 2300.0,
        band: (450.0, 3600.0),
        thud: 0.25,
        gain: 1.25,
    },
    Crunch {
        tag: "OnFoot_Burst",
        presses: &[(0.0, 1.0, 0.05), (0.02, 0.5, 0.24)],
        grains: 1800.0,
        band: (1200.0, 6500.0),
        thud: 0.45,
        gain: 1.01,
    },
    Crunch {
        tag: "OnFoot_Skid",
        presses: &[(0.0, 0.7, 0.35), (0.12, 0.6, 0.45)],
        grains: 2600.0,
        band: (1200.0, 5200.0),
        thud: 0.0,
        gain: 0.66,
    },
];

struct Noise(u64);

impl Noise {
    /// 0 to 1.
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

fn press(t: f32, (at, hard, long): (f32, f32, f32)) -> f32 {
    let t = t - at;
    if t <= 0.0 { 0.0 } else { hard * (t / 0.006).min(1.0) * (-t * 3.2 / long).exp() }
}

fn make(c: &Crunch, take: usize) -> Samples48 {
    let mut n = Noise(0x9E37_79B9_7F4A_7C15 ^ ((take as u64 + 1) * 0x1_0001) ^ (c.grains.to_bits() as u64) << 20);
    for _ in 0..8 {
        n.next();
    }
    let seconds = c.presses.iter().map(|p| p.0 + p.2 * 1.9).fold(0.12, f32::max);
    let len = (seconds * RATE) as usize;
    let mut out = vec![0.0f32; len];
    let count = (c.grains * seconds) as usize;
    for _ in 0..count {
        let at = n.next() * seconds;
        let loud = c.presses.iter().map(|p| press(at, *p)).sum::<f32>();
        // Few grains are loud: a crust breaking, not a hiss.
        let loud = loud * n.next().powi(4) * if n.next() < 0.5 { -1.0 } else { 1.0 };
        let pitch = c.band.0 * (c.band.1 / c.band.0).powf(n.next());
        let long = 0.0012 + 0.0045 * n.next() * (1500.0 / pitch).min(1.5);
        let (from, w) = ((at * RATE) as usize, TAU * pitch / RATE);
        for (k, o) in out[from.min(len)..].iter_mut().take((long * 5.0 * RATE) as usize).enumerate() {
            let t = k as f32 / RATE;
            *o += loud * (w * k as f32 + n.next() * 0.9).sin() * (-t / long).exp();
        }
    }
    let peak = out.iter().fold(1e-6f32, |a, b| a.max(b.abs()));
    let low = 74.0 + 14.0 * n.next();
    for (k, o) in out.iter_mut().enumerate() {
        let t = k as f32 / RATE;
        let thud = c.thud * (TAU * low * t * (1.0 - t)).sin() * (-t * 26.0).exp() * (t / 0.003).min(1.0);
        let end = ((seconds - t) / 0.02).clamp(0.0, 1.0);
        *o = (*o / peak * 0.8 + thud).clamp(-1.0, 1.0) * end;
    }
    Samples48 { file: format!("{} {take}", c.tag), channels: 1, samples: out }
}

type Takes = HashMap<&'static str, (f32, Vec<Arc<Samples48>>)>;

fn takes() -> &'static Takes {
    static MADE: OnceLock<Takes> = OnceLock::new();
    MADE.get_or_init(|| {
        CRUNCHES.iter().map(|c| (c.tag, (c.gain, (0..TAKES).map(|k| Arc::new(make(c, k))).collect()))).collect()
    })
}

/// Makes the sounds in the background, so the first step doesn't wait for them.
pub fn warm() {
    let _ = std::thread::Builder::new().name("foot-sounds".into()).spawn(|| _ = takes());
}

/// Plays a sound by its tag; false when the tag is none of these.
pub fn play(engine: &mut SfxEngine, tag: &str, turn: &mut u32) -> bool {
    if !tag.starts_with("OnFoot_") {
        return false;
    }
    let Some((gain, set)) = takes().get(tag) else { return false };
    if engine.mixer.released_voices() >= MAX_VOICES {
        return true;
    }
    let Some((patch, voice)) = engine.mixer.voice_table().values().find(|(_, v)| v == VOICE).cloned() else {
        return true;
    };
    // (never the same take twice running; the pitch goes round with it)
    *turn = turn.wrapping_add(1);
    let pitch = 0.92 + 0.04 * ((*turn * 7) % 5) as f32;
    let take = set[(*turn as usize * 2) % set.len()].clone();
    if let Some(h) = engine.mixer.start_package(&patch, &voice, take, pitch, *gain, tag.to_string()) {
        engine.mixer.release_when_ended(h);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sounds_are_short_heard_and_end_in_silence() {
        for (tag, (_, set)) in takes() {
            assert_eq!(set.len(), TAKES);
            for s in set {
                let peak = s.samples.iter().fold(0.0f32, |a, b| a.max(b.abs()));
                assert!((0.5..=1.0).contains(&peak), "{tag}: {peak}");
                assert!(s.samples.len() < 60_000 && s.samples.last().is_some_and(|x| x.abs() < 0.01), "{tag}");
            }
            assert_ne!(set[0].samples, set[1].samples, "{tag}");
        }
    }
}
