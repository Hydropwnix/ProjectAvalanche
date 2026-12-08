use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use ssx_assets::content::audio::stream::MusicStream;
use ssx_assets::musicbox::MUSIC_SUBMIX_LEVEL;

use super::discard;

const RATE: f32 = ssx_assets::content::audio::stream::MUSIC_RATE as f32;
const VOLUME_RAMP: f32 = 0.02;
// (the game's own music faded out and in over this long for another app's: music.quietGame)
const QUIET_FADE: f32 = 0.8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owner {
    None,
    FrontEnd,
    Level,
}

pub(crate) struct Slot {
    pub owner: Owner,
    pub song: Option<ScriptSong>,
    pub outgoing: Option<ScriptSong>,
    /// The game's own music's level under another app's (1 none of it quieted, 0 all; music.quietGame).
    pub quiet_gain: f32,
    /// Another app's sound taken in and played here (media.listen), over the song and the game's music.
    pub live: Option<LiveSong>,
}

impl Slot {
    pub fn play(&mut self, song: ScriptSong, fade: f32) {
        if let Some(mut old) = self.song.replace(song)
            && fade > 0.0
            && !old.done()
        {
            old.stop(fade);
            discard(self.outgoing.replace(old));
        } else {
            discard(self.outgoing.take());
        }
    }

    pub fn clear(&mut self) {
        if let Some(s) = &self.song {
            s.status.serial.store(0, Relaxed);
        }
        discard((self.song.take(), self.outgoing.take(), self.live.take()));
    }
}

pub(crate) type ScriptSlot = Arc<Mutex<Slot>>;

#[derive(Clone)]
pub(crate) struct Player {
    pub slot: ScriptSlot,
    pub status: Arc<SongStatus>,
}

impl Player {
    pub fn new() -> Self {
        let slot = Slot { owner: Owner::None, song: None, outgoing: None, quiet_gain: 1.0, live: None };
        Self { slot: Arc::new(Mutex::new(slot)), status: Arc::default() }
    }

    pub fn own(&self, bus: Owner) {
        if let Ok(mut s) = self.slot.lock() {
            s.owner = bus;
            if bus == Owner::None
                && let Some(song) = &s.song
            {
                song.report(true);
            }
        }
    }
}

pub(crate) const PLAYING: u8 = 1;
pub(crate) const HELD: u8 = 2;

#[derive(Default)]
pub(crate) struct SongStatus {
    pub serial: AtomicU64,
    pub position: AtomicU64,
    pub flags: AtomicU8,
    pub ended: AtomicU64,
}

pub(crate) struct ScriptSong {
    pub serial: u64,
    stream: MusicStream,
    paused: bool,
    volume: f32,
    target: f32,
    blend: f32,
    step: f32,
    stopping: bool,
    position: u64,
    status: Arc<SongStatus>,
    tmp: Vec<f32>,
}

fn step(fade: f32) -> f32 {
    if fade > 0.0 { 1.0 / (fade * RATE) } else { 1.0 }
}

impl ScriptSong {
    pub fn new(serial: u64, stream: MusicStream, from: u64, fade: f32, status: Arc<SongStatus>) -> Self {
        status.serial.store(serial, Relaxed);
        status.position.store(from, Relaxed);
        let s = step(fade);
        Self {
            serial,
            stream,
            paused: false,
            volume: 1.0,
            target: 1.0,
            blend: s.min(1.0),
            step: s,
            stopping: false,
            position: from,
            status,
            tmp: Vec::new(),
        }
    }

    pub fn seek(&mut self, stream: MusicStream, at: u64) {
        (self.stream, self.position) = (stream, at);
    }

    pub fn pause(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub fn set_volume(&mut self, v: f32) {
        self.target = v.clamp(0.0, 1.0);
    }

    pub fn stop(&mut self, fade: f32) {
        (self.stopping, self.step) = (true, step(fade));
    }

    pub fn covers(&self) -> bool {
        self.blend >= 1.0 && !self.stopping
    }

    pub fn done(&self) -> bool {
        (self.stopping && self.blend <= 0.0) || self.stream.ended().is_some()
    }

    pub fn render(&mut self, out: &mut [f32]) {
        self.tmp.resize(out.len(), 0.0);
        if self.paused {
            self.tmp.fill(0.0);
        } else {
            self.position += self.stream.render(&mut self.tmp) as u64;
        }
        let ramp = 1.0 / (VOLUME_RAMP * RATE);
        for (o, s) in out.as_chunks_mut::<2>().0.iter_mut().zip(self.tmp.as_chunks::<2>().0) {
            self.volume += (self.target - self.volume).clamp(-ramp, ramp);
            self.blend = if self.stopping { self.blend - self.step } else { self.blend + self.step }.clamp(0.0, 1.0);
            let (g, k) = (1.0 - self.blend, self.blend * self.volume * MUSIC_SUBMIX_LEVEL);
            o[0] = o[0] * g + s[0] * k;
            o[1] = o[1] * g + s[1] * k;
        }
        self.report(false);
    }

    pub fn report(&self, held: bool) {
        let mut flags = if held { HELD } else { 0 };
        if !self.paused && !held && !self.stopping {
            flags |= PLAYING;
        }
        self.status.position.store(self.position, Relaxed);
        self.status.flags.store(flags, Relaxed);
    }

    pub fn failure(&self) -> Option<String> {
        self.stream.ended().and_then(|e| e.as_ref().err().cloned())
    }
}

pub(crate) fn game_gain(slot: &ScriptSlot, bus: Owner, held: bool) -> f32 {
    let Ok(s) = slot.lock() else { return 1.0 };
    if s.owner != bus || held {
        return 1.0;
    }
    if s.song.as_ref().is_some_and(ScriptSong::covers) || s.live.as_ref().is_some_and(LiveSong::covers) {
        return 0.0;
    }
    let live = s.live.as_ref().map_or(1.0, |l| 1.0 - l.blend);
    s.song.iter().chain(s.outgoing.iter()).map(|sg| 1.0 - sg.blend).product::<f32>() * s.quiet_gain * live
}

/// Frames held back before another app's sound starts (and again after it ran dry): the game pulls its music in
/// blocks of up to 2048 frames while the app's comes in every 10 ms or so.
const LIVE_LEAD: usize = 4096;
/// Past this many frames waiting, the oldest go (the app's clock running ahead of the game's), back to the lead.
const LIVE_MOST: usize = 3 * LIVE_LEAD;
/// Another app's sound raised (+18 dB) over a song of the player's: it takes the same music mix (MUSIC_SUBMIX_LEVEL and
/// the music buses' fixed -11 dB for a player's song), which left a finished, loud track about 22 dB under the app
/// played on its own (measured on the game's output); raised, it peaks about 4 dB under it, the player's volume
/// setting the rest.
const LIVE_GAIN: f32 = 8.0;

/// Another app's sound, as it plays (media.listen): blocks of stereo frames at the music's rate from the thread taking
/// it in, played over the slot's song and the game's music, faded in and out.
pub(crate) struct LiveSong {
    rx: std::sync::mpsc::Receiver<Vec<f32>>,
    buf: std::collections::VecDeque<f32>,
    filling: bool,
    volume: f32,
    target: f32,
    blend: f32,
    step: f32,
    stopping: bool,
}

impl LiveSong {
    pub fn new(rx: std::sync::mpsc::Receiver<Vec<f32>>, fade: f32, volume: f32) -> Self {
        let v = volume.clamp(0.0, 1.0);
        Self {
            rx,
            buf: std::collections::VecDeque::with_capacity(2 * (LIVE_MOST + 8192)),
            filling: true,
            volume: v,
            target: v,
            blend: 0.0,
            step: step(fade),
            stopping: false,
        }
    }

    pub fn set_volume(&mut self, v: f32) {
        self.target = v.clamp(0.0, 1.0);
    }

    pub fn stop(&mut self, fade: f32) {
        (self.stopping, self.step) = (true, step(fade));
    }

    pub fn covers(&self) -> bool {
        self.blend >= 1.0 && !self.stopping
    }

    pub fn done(&self) -> bool {
        self.stopping && self.blend <= 0.0
    }

    /// Not played this pull (its bus held, or another's): what came in is let go, so it doesn't pile up.
    pub fn idle(&mut self) {
        while let Ok(b) = self.rx.try_recv() {
            discard(b);
        }
        self.buf.clear();
        self.filling = true;
    }

    pub fn render(&mut self, out: &mut [f32]) {
        while let Ok(b) = self.rx.try_recv() {
            self.buf.extend(b.iter().copied());
            discard(b);
        }
        if self.buf.len() > 2 * LIVE_MOST {
            let cut = self.buf.len() - 2 * LIVE_LEAD;
            self.buf.drain(..cut);
        }
        if self.filling && self.buf.len() >= 2 * LIVE_LEAD {
            self.filling = false;
        }
        let ramp = 1.0 / (VOLUME_RAMP * RATE);
        for o in out.as_chunks_mut::<2>().0 {
            let (l, r) = if self.filling {
                (0.0, 0.0)
            } else {
                match (self.buf.pop_front(), self.buf.pop_front()) {
                    (Some(l), Some(r)) => (l, r),
                    _ => {
                        self.filling = true;
                        (0.0, 0.0)
                    }
                }
            };
            self.volume += (self.target - self.volume).clamp(-ramp, ramp);
            self.blend = if self.stopping { self.blend - self.step } else { self.blend + self.step }.clamp(0.0, 1.0);
            let (g, k) = (1.0 - self.blend, self.blend * self.volume * MUSIC_SUBMIX_LEVEL * LIVE_GAIN);
            o[0] = o[0] * g + l * k;
            o[1] = o[1] * g + r * k;
        }
    }
}

// The game's own music faded toward silence while another app's plays (music.quietGame), and back: the level from
// before this pull and after it.
fn quiet_step(slot: &ScriptSlot, frames: usize) -> (f32, f32) {
    let Ok(mut s) = slot.lock() else { return (1.0, 1.0) };
    let to = if ssx_assets::musicbox::game_music_quiet() { 0.0 } else { 1.0 };
    let from = s.quiet_gain;
    let step = frames as f32 / (QUIET_FADE * RATE);
    s.quiet_gain = if from < to { (from + step).min(to) } else { (from - step).max(to) };
    (from, s.quiet_gain)
}

fn quieted(out: &mut [f32], from: f32, to: f32) {
    if from >= 1.0 && to >= 1.0 {
        return;
    }
    let (frames, _) = out.as_chunks_mut::<2>();
    let n = frames.len().max(1) as f32;
    for (k, f) in frames.iter_mut().enumerate() {
        let g = from + (to - from) * (k + 1) as f32 / n;
        f[0] *= g;
        f[1] *= g;
    }
}

// PORT(choice): Pathfinder's part of a bus (the menu music) is pulled by its own voice (`Pathfinder_BUS`, apart from
// the MusicBox's `MusicSubmix`), so it takes a script song's crossfade as the song's last render left it, ramped over
// its own pull of 2048 frames (46 ms) instead of sample by sample with the song; the console has no script songs.
pub(crate) fn ramp_gain(out: &mut [f32], last: &mut Option<f32>, to: f32) {
    let from = last.unwrap_or(to);
    *last = Some(to);
    let (frames, _) = out.as_chunks_mut::<2>();
    let n = frames.len().max(1) as f32;
    for (k, f) in frames.iter_mut().enumerate() {
        let g = from + (to - from) * (k + 1) as f32 / n;
        f[0] *= g;
        f[1] *= g;
    }
}

pub(crate) fn render_bus(
    slot: &ScriptSlot,
    bus: Owner,
    held: bool,
    out: &mut [f32],
    render_game: &mut dyn FnMut(&mut [f32]),
) -> bool {
    let (qa, qb) = quiet_step(slot, out.len() / 2);
    let render_game = &mut |o: &mut [f32]| {
        render_game(o);
        quieted(o, qa, qb);
    };
    let Ok(mut s) = slot.lock() else {
        render_game(out);
        return false;
    };
    let owned = s.owner == bus;
    if !owned || (s.song.is_none() && s.outgoing.is_none() && s.live.is_none()) {
        if owned && let Some(l) = s.live.as_mut() {
            l.idle();
        }
        drop(s);
        render_game(out);
        return false;
    }
    if held {
        if let Some(song) = &s.song {
            song.report(true);
        }
        if let Some(l) = s.live.as_mut() {
            l.idle();
        }
        drop(s);
        render_game(out);
        return false;
    }
    let Slot { song, outgoing, live, .. } = &mut *s;
    if song.as_ref().is_some_and(ScriptSong::covers) || live.as_ref().is_some_and(LiveSong::covers) {
        out.fill(0.0);
        discard(outgoing.take());
    } else {
        render_game(out);
        if let Some(o) = outgoing {
            o.render(out);
        }
    }
    if let Some(sg) = song {
        sg.render(out);
    }
    if let Some(l) = live {
        l.render(out);
    }
    if live.as_ref().is_some_and(LiveSong::done) {
        discard(live.take());
    }
    if outgoing.as_ref().is_some_and(ScriptSong::done) {
        discard(outgoing.take());
    }
    if song.as_ref().is_some_and(ScriptSong::done)
        && let Some(sg) = song.take()
    {
        if let Some(why) = sg.failure() {
            ssx_core::eprintln!("warning: scripts: the music player's song: {why}");
        }
        if !sg.stopping {
            sg.status.ended.store(sg.serial, Relaxed);
        }
        sg.status.serial.store(0, Relaxed);
        discard(sg);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use ssx_assets::content::audio::stream::FrameSource;

    struct Silence(u64);

    impl FrameSource for Silence {
        fn rate(&self) -> u32 {
            44_100
        }
        fn channels(&self) -> u16 {
            2
        }
        fn frames(&self) -> u64 {
            self.0
        }
        fn next(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
            let n = self.0.min(1024);
            self.0 -= n;
            out.extend(std::iter::repeat_n(0.0, 2 * n as usize));
            Ok(n > 0)
        }
    }

    fn song(fade: f32) -> ScriptSong {
        let stream = MusicStream::play("test".into(), Box::new(Silence(441_000)));
        ScriptSong::new(1, stream, 0, fade, Arc::default())
    }

    #[test]
    fn the_menu_music_takes_the_script_songs_crossfade() {
        let player = Player::new();
        assert_eq!(game_gain(&player.slot, Owner::FrontEnd, false), 1.0, "no song");
        player.own(Owner::FrontEnd);
        player.slot.lock().unwrap().play(song(1.0), 0.0);
        let g = game_gain(&player.slot, Owner::FrontEnd, false);
        assert!(g > 0.99 && g < 1.0, "a song fading in over 1 s: {g}");
        assert_eq!(game_gain(&player.slot, Owner::Level, false), 1.0, "another bus's song");
        assert_eq!(game_gain(&player.slot, Owner::FrontEnd, true), 1.0, "a bus that holds its music");
        player.slot.lock().unwrap().play(song(0.0), 0.0);
        assert_eq!(game_gain(&player.slot, Owner::FrontEnd, false), 0.0, "a song that covers the bus");
    }

    #[test]
    fn a_change_of_the_gain_ramps_over_the_pull() {
        let mut last = None;
        let mut out = vec![1.0f32; 8];
        ramp_gain(&mut out, &mut last, 0.5);
        assert!(out.iter().all(|&x| x == 0.5), "no ramp before the first pull: {out:?}");
        let mut out = vec![1.0f32; 8];
        ramp_gain(&mut out, &mut last, 0.0);
        assert_eq!(out, [0.375, 0.375, 0.25, 0.25, 0.125, 0.125, 0.0, 0.0]);
    }
}
