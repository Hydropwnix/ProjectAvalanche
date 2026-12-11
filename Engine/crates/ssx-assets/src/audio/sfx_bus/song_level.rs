//! PORT(choice): a script's song (a player's own) through the music remix (Harmony), kept at its own level. The remix's
//! effects raise the music (carving by 4 dB, its plain path by 1.7 dB); the music bus's compressor holds the game's
//! songs under that, but a script's song takes a fixed gain there instead (`Graph::script_song`), so it would come up
//! over the game's sounds. Where the remix's output comes together, such a song is held to the level it has with the
//! remix off. Both levels are the song's own, followed the same way, so its loud and quiet parts pass as they are; the
//! game's songs, and every other sound, are not touched.

use super::BLOCK;
use crate::sfx_dsp::{self as dsp, RATE};

/// The voice the music goes into the remix by, and the one its output comes together in.
const INTO: &str = "Remix On Off Submix";
const OUT_OF: &str = "FinalMerge";
/// The level out over the level in with the remix off (measured: 0.2173 / 0.2898).
const OFF_RATIO: f32 = 0.75;

/// The levels' rise and fall (seconds), and the gain's.
const RISE: f32 = 0.01;
const FALL: f32 = 0.3;
const GAIN_DOWN: f32 = 0.02;
const GAIN_UP: f32 = 0.15;
const SILENT: f32 = 1e-9;

fn toward(from: f32, to: f32, secs: f32) -> f32 {
    from + (to - from) * (1.0 - (-(BLOCK as f32) / (secs * RATE)).exp())
}

fn follow(level: &mut f32, buf: &[Vec<f32>]) {
    let p = buf.iter().flatten().map(|x| x * x).sum::<f32>() / BLOCK as f32;
    *level = toward(*level, p, if p > *level { RISE } else { FALL });
}

#[derive(Debug)]
pub(super) struct SongLevel {
    dry: f32,
    wet: f32,
    gain: f32,
}

impl SongLevel {
    pub(super) fn new() -> Self {
        Self { dry: 0.0, wet: 0.0, gain: 1.0 }
    }

    /// A submix's input, as the voice `name` starts on it.
    pub(super) fn submix(&mut self, name: &str, song: bool, buf: &mut [Vec<f32>]) {
        if !song && self.gain == 1.0 {
            return;
        }
        if name == INTO {
            follow(&mut self.dry, buf);
        } else if name == OUT_OF {
            follow(&mut self.wet, buf);
            self.hold(song, buf);
        }
    }

    fn hold(&mut self, song: bool, buf: &mut [Vec<f32>]) {
        let want = if !song {
            1.0
        } else if self.wet > SILENT && self.dry > SILENT {
            (OFF_RATIO * (self.dry / self.wet).sqrt()).min(1.0)
        } else {
            self.gain
        };
        let last = self.gain;
        self.gain = toward(last, want, if want < last { GAIN_DOWN } else { GAIN_UP });
        // (all the way back: the bus exactly as the game has it)
        if want == 1.0 && self.gain > 0.999 {
            self.gain = 1.0;
        }
        if last != 1.0 || self.gain != 1.0 {
            buf.iter_mut().for_each(|c| dsp::apply_gain(c, last, self.gain));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocks(secs: f32) -> usize {
        (secs * RATE) as usize / BLOCK
    }

    /// The song's level in and the remix's gain on it: the level out, at the end.
    fn run(l: &mut SongLevel, song: bool, level: impl Fn(usize) -> f32, remix: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|k| {
                let mut dry = vec![vec![level(k); BLOCK]; 2];
                l.submix(INTO, song, &mut dry);
                let mut wet = vec![vec![level(k) * remix; BLOCK]; 2];
                l.submix(OUT_OF, song, &mut wet);
                wet[0][BLOCK - 1]
            })
            .collect()
    }

    #[test]
    fn a_songs_level_is_held_while_the_remix_raises_it() {
        let mut l = SongLevel::new();
        let out = run(&mut l, true, |_| 0.1, 1.5, blocks(1.0));
        assert!((out.last().unwrap() - 0.075).abs() < 0.001, "{:?}", out.last());
        // an effect that takes the music down is left alone
        let mut l = SongLevel::new();
        let out = run(&mut l, true, |_| 0.1, 0.3, blocks(1.0));
        assert!(out.iter().all(|x| (x - 0.03).abs() < 1e-6));
    }

    #[test]
    fn a_songs_own_beats_do_not_move_the_gain() {
        let mut l = SongLevel::new();
        let beat = |k: usize| if k % 94 < 20 { 0.4 } else { 0.05 };
        run(&mut l, true, beat, 1.2, blocks(2.0));
        let out = run(&mut l, true, beat, 1.2, 94);
        for (k, x) in out.iter().enumerate() {
            assert!((x / beat(k) - OFF_RATIO).abs() < 0.01, "{k}: {}", x / beat(k));
        }
    }

    #[test]
    fn the_games_songs_are_untouched() {
        let mut l = SongLevel::new();
        let out = run(&mut l, false, |_| 0.1, 1.5, blocks(1.0));
        assert!(out.iter().all(|&x| x == 0.1 * 1.5));
        // and so again after a script's song
        run(&mut l, true, |_| 0.1, 1.5, blocks(1.0));
        run(&mut l, false, |_| 0.1, 1.5, blocks(6.0));
        let out = run(&mut l, false, |_| 0.1, 1.5, 4);
        assert!(out.iter().all(|&x| x == 0.1 * 1.5), "{out:?}");
    }
}
