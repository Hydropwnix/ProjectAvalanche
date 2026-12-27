use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

use anyhow::{Result, ensure};

pub const RATE: u32 = 48_000;
pub const SPLIT: u32 = 171_360;
pub const LOOP: u32 = 432_000;
pub const END: u32 = 1_584_000;
pub const ORIGINAL_END: u32 = 336_000;
pub const RELEASE: u32 = 72_000;
pub const RELEASE_FROM: u32 = 264_000;

pub const PATH_UNDECIDED: u8 = 0;
pub const PATH_SHORT: u8 = 1;
pub const PATH_LONG: u8 = 2;

// PORT(choice): the intro's two mixes are its author's finished WAVs (`Avalanche/Avalanche_V28.wav` and
// `Avalanche_Load.wav` of the intro's source, 48 kHz stereo PCM16) stored losslessly as FLAC (flac 1.5.0, `-8
// --no-padding --no-seektable`: 384 466 and 1 828 710 bytes for 1 344 044 and 6 336 044 bytes of WAV), decoded by the
// FLAC decoder the packages' sounds already use (symphonia, its MD5 of the audio checked) to the same samples; the
// console has no intro of the port's.
pub const ORIGINAL_FLAC: &[u8] = include_bytes!("../../../../../assets/branding/intro/avalanche-v28.flac");
pub const EXTENDED_FLAC: &[u8] = include_bytes!("../../../../../assets/branding/intro/avalanche-load.flac");

#[derive(Clone)]
pub struct Mixes {
    pub original: Arc<[f32]>,
    pub extended: Arc<[f32]>,
}

impl Mixes {
    pub fn decode() -> Result<Self> {
        let original = decode_flac("avalanche-v28.flac", ORIGINAL_FLAC, ORIGINAL_END)?;
        let extended = decode_flac("avalanche-load.flac", EXTENDED_FLAC, END)?;
        let shared = 2 * SPLIT as usize;
        ensure!(original[..shared] == extended[..shared], "the two mixes differ before frame {SPLIT}");
        Ok(Self { original: original.into(), extended: extended.into() })
    }
}

fn decode_flac(name: &str, bytes: &'static [u8], frames: u32) -> Result<Vec<f32>> {
    let limits = ssx_content::audio::Limits::sound();
    let pcm = ssx_content::audio::decode_file(name, Arc::from(bytes), &limits)?;
    ensure!(
        (pcm.channels, pcm.rate) == (2, RATE),
        "{name}: {} channels at {} Hz, not stereo at {RATE}",
        pcm.channels,
        pcm.rate
    );
    ensure!(pcm.frames() == frames as usize, "{name}: {} frames, not {frames}", pcm.frames());
    Ok(pcm.samples)
}

#[derive(Debug)]
pub struct Shared {
    ready: AtomicBool,
    done: AtomicBool,
    path: AtomicU8,
    release_at: AtomicU64,
    origin_ns: AtomicU64,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            ready: AtomicBool::new(false),
            done: AtomicBool::new(false),
            path: AtomicU8::new(PATH_UNDECIDED),
            release_at: AtomicU64::new(u64::MAX),
            origin_ns: AtomicU64::new(0),
        }
    }
}

impl Shared {
    pub fn loaded(&self) {
        self.ready.store(true, Ordering::Release);
    }

    pub fn is_loaded(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    pub fn done(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }

    pub fn path(&self) -> u8 {
        self.path.load(Ordering::Acquire)
    }

    pub fn release_at(&self) -> Option<u64> {
        Some(self.release_at.load(Ordering::Acquire)).filter(|&f| f != u64::MAX)
    }

    // PORT(choice): the intro's picture runs on this clock, the sound's own: after each block the mixer thread takes
    // when that block's last frame will be heard (`output::heard_after`: the lead's frames after what the device still
    // holds, from the host's playback timestamp or the device buffer's model) less the frames the player has rendered
    // since its start; the loop does not reset it, and a device of another rate is fed the 48 kHz mix resampled after
    // the mix, its delay counted on the device's side. The console has no intro of the port's.
    pub fn heard_seconds(&self, now_ns: u64) -> Option<f64> {
        match self.origin_ns.load(Ordering::Acquire) {
            0 => None,
            origin => Some(now_ns.saturating_sub(origin) as f64 / 1e9),
        }
    }

    pub fn publish(&self, heard_end_ns: u64, timeline: &Timeline) {
        let rendered = timeline.rendered;
        if heard_end_ns > 0 {
            let played_ns = u64::try_from(u128::from(rendered) * 1_000_000_000 / u128::from(RATE)).unwrap_or(u64::MAX);
            self.origin_ns.store(heard_end_ns.saturating_sub(played_ns).max(1), Ordering::Release);
        }
        if timeline.frame > SPLIT || timeline.done {
            let path = if timeline.short_path { PATH_SHORT } else { PATH_LONG };
            self.path.store(path, Ordering::Release);
        }
        if let Some(at) = timeline.release_at {
            self.release_at.store(at, Ordering::Release);
        }
        if timeline.done {
            self.done.store(true, Ordering::Release);
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Timeline {
    frame: u32,
    fade: u32,
    short_path: bool,
    done: bool,
    rendered: u64,
    release_at: Option<u64>,
}

impl Timeline {
    pub fn step(&mut self, ok: bool) -> Option<(bool, u32, f32)> {
        self.rendered += 1;
        if self.done {
            return None;
        }
        if self.frame == SPLIT {
            self.short_path = ok;
        }
        let mut gain = 1.0f32;
        if !self.short_path && ok && self.frame >= RELEASE_FROM {
            if self.fade == 0 {
                self.release_at = Some(self.rendered - 1);
            }
            let u = self.fade as f32 / (RELEASE - 1) as f32;
            self.fade += 1;
            gain = 1.0 - u * u * (3.0 - 2.0 * u);
        }
        let read = (self.short_path, self.frame, gain);
        self.frame += 1;
        if (self.short_path && self.frame == ORIGINAL_END) || self.fade == RELEASE {
            self.done = true;
        }
        if self.frame == END {
            self.frame = LOOP;
        }
        Some(read)
    }

    pub fn advance(&mut self, frames: usize, ok: bool) {
        for _ in 0..frames {
            self.step(ok);
        }
    }

    pub fn is_done(&self) -> bool {
        self.done
    }

    pub fn rendered(&self) -> u64 {
        self.rendered
    }
}

// PORT(choice): the intro's sound is played by its author's own player (`Avalanche/AvalanchePlayer.hpp` of the intro's
// source, ported line for line: [`Timeline::step`] and the reads here; its `test.cpp` cases are the tests): the
// composed mix when the game is ready by frame 171 360 (3.57 s), else the long mix looped from 1 584 000 back to
// 432 000 and released with a 1.5 s smoothstep from 5.5 s at the earliest once the game is ready; the ready flag is read
// at each block's start (a block: the mixer's 256 frames). The console has no intro of the port's.
pub struct Player {
    original: Arc<[f32]>,
    extended: Arc<[f32]>,
    shared: Arc<Shared>,
    timeline: Timeline,
}

impl Player {
    pub fn new(mixes: &Mixes, shared: Arc<Shared>) -> Self {
        let (original, extended) = (mixes.original.clone(), mixes.extended.clone());
        Self { original, extended, shared, timeline: Timeline::default() }
    }

    pub fn render(&mut self, dst: &mut [f32]) {
        let ok = self.shared.ready.load(Ordering::Acquire);
        for out in dst.as_chunks_mut::<2>().0 {
            let Some((short, frame, gain)) = self.timeline.step(ok) else {
                *out = [0.0; 2];
                continue;
            };
            let p = if short { &self.original } else { &self.extended };
            let at = 2 * frame as usize;
            out[0] = gain * p.get(at).copied().unwrap_or(0.0);
            out[1] = gain * p.get(at + 1).copied().unwrap_or(0.0);
        }
    }

    pub fn is_done(&self) -> bool {
        self.timeline.done
    }
}

// PORT(choice): the intro's sound is added to the output after the game's whole mix (its buses, their faders and the
// port's volume trims), at unity gain, on the front pair, before the output's clip to ±1 and its resampling to a device
// of another rate: what the device is handed is the author's mix sample for sample while nothing else sounds (the
// front end's music and its held UI sound wait for the intro's end, `ssx_ui::game::fe::ava::intro`); the console has
// no intro of the port's, and the movie voice of `Cinematic_BUS` the intro used before (×0.501) is not in its path.
pub struct Playback {
    player: Player,
    shared: Arc<Shared>,
    scratch: Box<[f32]>,
}

impl Playback {
    pub fn new(mixes: &Mixes, shared: Arc<Shared>, block: usize) -> Self {
        let player = Player::new(mixes, shared.clone());
        Self { player, shared, scratch: vec![0.0; 2 * block.max(1)].into_boxed_slice() }
    }

    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    pub fn mix_into(&mut self, out: &mut [f32], channels: usize, heard_after: impl Fn(usize) -> u64) {
        let channels = channels.max(1);
        let frames = out.len() / channels;
        let mut done = 0;
        while done < frames {
            let n = (frames - done).min(self.scratch.len() / 2);
            let block = &mut self.scratch[..2 * n];
            self.player.render(block);
            let dst = out[done * channels..(done + n) * channels].chunks_exact_mut(channels);
            for (o, lr) in dst.zip(block.as_chunks::<2>().0) {
                match o {
                    [only] => *only += 0.5 * (lr[0] + lr[1]),
                    [l, r, ..] => {
                        *l += lr[0];
                        *r += lr[1];
                    }
                    [] => {}
                }
            }
            done += n;
        }
        self.shared.publish(heard_after(frames), &self.player.timeline);
    }
}

pub fn now_ns() -> u64 {
    u64::try_from(super::output::stats::epoch().elapsed().as_nanos()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests;
