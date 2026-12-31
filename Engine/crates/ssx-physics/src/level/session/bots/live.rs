//! Live racers: riders whose pose comes from the network (port feature, multiplayer phase 2; `Docs/architecture/
//! multiplayer.md` §5.4, §5.5, `Docs/research/pose-rate.md` §5, §6). A live racer is a racer slot like a bot's, but its
//! pose source is a buffer of the owner's samples instead of a replay on a catch-up clock: no catch-up, no replay end,
//! never moved by the bots' step, no collision with the player.
//!
//! The view at a time (this client's view time in ticks — the server's network time as this client estimates it, run on
//! with real time — on which its caller puts each sample's sender's view time): the joints and the flags as the game
//! plays a ghost (the bracket and the blend 0x82C763E8, `GhostReplay`'s rule) one send interval behind the newest
//! sample's arrival; the root extrapolated linearly from the
//! newest sample by its age and its `VEC_Velocity`, the trajectory rotation by its age at the turn rate of the newest
//! two samples, the age capped by the racer's own arrivals (the largest recent arrival delay and two send intervals:
//! one lost sample) and held beyond, and the jump when a sample arrives blended out over one send interval. A teleport
//! or respawn flag, the start of a rewind or a newer warp epoch snaps; a sample of an older epoch is dropped. Within an
//! epoch the samples are ordered by the owner's execution count, by their times only where the counts tie (before the
//! GO), and timed by their times no closer than the counts allow (round net3c: the stamps alone jumped back after a
//! stall of the server's process; since protocol 8 the times are the owner's view time, which does not, and the rule
//! bounds a liar's). No network type appears here: the caller hands decoded values. A live racer leaves no ribbon trail
//! ([`super::ribbon`]: the console hides a networked record's).

use std::collections::VecDeque;

use glam::{Quat, Vec3};
use ssx_assets::ghosts::{GhostPose, trajectory_point};

/// Spike S0.2's fixed extrapolation cap (s; `pose-rate.md` §5: ground p95 2.0 m at 200 ms), phase 2's: a measurement
/// compares it with the cap from the arrivals ([`LivePose::cap_ticks`]).
pub const S02_EXTRAPOLATION_S: f64 = 0.2;

/// The send intervals the extrapolation's cap allows beyond the largest recent arrival delay: the newest sample's age
/// runs from its arrival delay to the delay plus one interval when the next arrives, plus one more when that one is
/// lost; beyond, the owner's samples have stopped coming (a stall, a hitch) and the racer holds.
// PORT(choice): two intervals (one lost sample), measured over 8 network bots at 50 ms ± 20 ms per hop and 2 % loss
// (round net3): the drawn root's mean error near / middle / far 0.92 / 1.90 / 3.05 m, against 0.94 / 1.98 / 3.07 m with
// one interval, 1.18 / 4.84 / 5.73 m with phase 2's fixed 200 ms and 0.91 / 1.90 / 3.04 m with a fixed 550 ms; tuning:
// the arrival gaps of real links over the internet (bursts of loss longer than one sample); the original has no live
// racers.
pub const CAP_INTERVALS: f64 = 2.0;

/// Samples a live racer keeps.
// PORT(choice): 64 (4 s at the near tier's 15 Hz, 22 s at the far tier's 2.86 Hz): the bracket needs the samples of one
// send interval plus the arrival delay; tuning: the arrival delays of phase 2's sessions on real links; the original
// has no live racers.
pub const MAX_SAMPLES: usize = 64;

/// The arrival delays kept for the interpolation delay (`LivePose::delay_ticks`).
// PORT(choice): the largest of the last 30 arrivals (2 s at 15 Hz) — a buffer deep enough for the jitter of the newest
// arrivals; tuning: the arrival jitter of real links over the internet; the original has no live racers.
const DELAY_WINDOW: usize = 30;

// PORT(choice): the interpolated racer's playhead gains at most a tenth of real time on its samples and gives up at most
// a quarter: the wanted delay moves with every late arrival, and a playhead that took it at once would throw the rider
// back or on by a tick (0.7 m at 20 m/s); tuning: the arrival jitter of real links; the original has no live racers.
const DELAY_SHRINKS: f64 = 0.1;
const DELAY_GROWS: f64 = 0.25;
// PORT(choice): past the newest sample the interpolated racer runs on for a near-tier interval and a lost sample.
const PLAY_ON_TICKS: f64 = 4.0;

/// Network ticks per second and 1/60-s ticks per network tick (`VEC_Velocity` is per 1/60-s tick).
const TICK_HZ: f64 = 30.0;
const VELOCITY_TICKS_PER_TICK: f32 = 2.0;

/// How a live racer's root is drawn: the game uses [`LiveMode::Extrapolate`] for a rider's opponents and
/// [`LiveMode::Interpolate`] for a watcher (the measurement of `pose-rate.md` §5 compares the two).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LiveMode {
    /// The root extrapolated from the newest sample (the §5.5 mitigation): where the racer is by now, for the riders it
    /// races against.
    #[default]
    Extrapolate,
    /// The root at the joints' instant, one interval and the delay late, on the way the racer took (the game's ghost
    /// playback: `LivePose::way_at`): for a watcher.
    Interpolate,
}

/// What became of a sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Push {
    Accepted,
    /// The racer's view starts over at it (a teleport, a respawn, a rewind's start, a newer epoch).
    Snapped,
    /// Not newer than the newest.
    Stale,
    /// Of an older warp epoch.
    OlderEpoch,
}

/// A sample's flags the view needs (the network's flags word decoded by the caller).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SampleFlags {
    pub teleport: bool,
    pub respawn: bool,
    pub rewind: bool,
    /// The warp epoch (bumped by the owner on a respawn, a warp or a rewind's end; wraps at 256).
    pub epoch: u8,
}

/// Where a sample lies in its owner's run: its time on this client's view (its owner's view time put on this client's,
/// ticks; `ssx_net::ViewMap`) and its execution count (protocol 6: since the GO in a round, since the session's start
/// in freeride).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stamp {
    pub tick: f64,
    pub execution: u32,
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    /// The view's time of the sample (ticks): its stamp, the earlier samples moved back where the stamps advanced less
    /// than the executions between them (the owner's estimate jumped back), so that the samples lie apart by their
    /// executions at least.
    tick: f64,
    stamp: Stamp,
    pose: GhostPose,
    rewind: bool,
}

/// One live racer's pose source.
#[derive(Clone, Debug)]
pub struct LivePose {
    samples: VecDeque<Sample>,
    epoch: Option<u8>,
    /// The arrival delays (the receiver's tick at arrival minus the sample's tick) of the newest arrivals.
    delays: VecDeque<f64>,
    /// The root's and the trajectory rotation's correction: the jumps at an arrival, from `since`, blended out over
    /// `over` ticks.
    correction: Option<Correction>,
    play: Option<Play>,
    pub mode: LiveMode,
    /// A fixed extrapolation cap (s) instead of the arrivals' ([`LivePose::cap_ticks`]): a measurement's comparison.
    pub fixed_cap_s: Option<f64>,
    /// The send intervals of the arrivals' cap ([`CAP_INTERVALS`]); a measurement compares others.
    pub cap_intervals: f64,
}

/// The jump at an arrival: the root's offset and the rotation's, blended out from `since` over `over` ticks.
#[derive(Clone, Copy, Debug)]
struct Correction {
    offset: Vec3,
    turn: Quat,
    since: f64,
    over: f64,
}

/// The interpolated racer's delay behind `now`: `delay` at `since`, on its way to `wanted`.
#[derive(Clone, Copy, Debug)]
struct Play {
    delay: f64,
    wanted: f64,
    since: f64,
}

impl Play {
    fn at(self, now: f64) -> f64 {
        let ticks = (now - self.since).max(0.0);
        self.delay + (self.wanted - self.delay).clamp(-DELAY_SHRINKS * ticks, DELAY_GROWS * ticks)
    }
}

impl Default for LivePose {
    fn default() -> Self {
        Self {
            samples: VecDeque::new(),
            epoch: None,
            delays: VecDeque::new(),
            correction: None,
            play: None,
            mode: LiveMode::default(),
            fixed_cap_s: None,
            cap_intervals: CAP_INTERVALS,
        }
    }
}

/// A live racer at a time.
#[derive(Clone, Copy, Debug)]
pub struct LiveView {
    /// The joints, the trajectory rotation, the flags, the velocity: the bracket's blend, one interval late.
    pub pose: GhostPose,
    /// The drawn root (the trajectory point).
    pub root: Vec3,
    /// The drawn trajectory rotation (`x, y, z, w`): extrapolated with the root ([`LiveMode::Extrapolate`]), else the
    /// bracket's.
    pub rotation: [f32; 4],
    /// The newest sample's age at the view's time (ticks).
    pub age_ticks: f64,
}

/// Whether epoch `a` is newer than `b` (newer by 1…127, wrapping).
fn epoch_newer(a: u8, b: u8) -> bool {
    (1..=127).contains(&a.wrapping_sub(b))
}

impl LivePose {
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// The newest sample's time on the view's axis.
    pub fn newest_tick(&self) -> Option<f64> {
        self.samples.back().map(|s| s.tick)
    }

    /// A sample at `at` (its time on this client's view and its count), arriving at this client's view time `now`.
    pub fn push(&mut self, at: Stamp, flags: SampleFlags, pose: GhostPose, now: f64) -> Push {
        let newer_epoch = match self.epoch {
            Some(e) if e == flags.epoch => false,
            Some(e) if !epoch_newer(flags.epoch, e) => return Push::OlderEpoch,
            _ => true,
        };
        // within an epoch: a later count, or a later stamp of the same count
        let newest = self.samples.back().map(|s| s.stamp);
        if !newer_epoch
            && newest.is_some_and(|n| at.execution < n.execution || (at.execution == n.execution && at.tick <= n.tick))
        {
            return Push::Stale;
        }
        // its time: its stamp; the samples before it move back where the stamp lies closer to the newest than the
        // executions between them (one network tick each at most: the owner's steps never run ahead of real time)
        let tick = at.tick;
        let back = match (newest, self.newest_tick()) {
            (Some(n), Some(last)) if !newer_epoch && at.execution > n.execution => {
                (last + f64::from(at.execution - n.execution) - tick).max(0.0)
            }
            _ => 0.0,
        };
        let rewind_starts = flags.rewind && !self.samples.back().is_some_and(|s| s.rewind);
        let snap = newer_epoch || flags.teleport || flags.respawn || rewind_starts || self.samples.is_empty();
        if snap {
            self.samples.clear();
            self.correction = None;
        } else {
            // the root and rotation drawn now (with what is left of an earlier correction), against the new sample's
            let (before, before_q) = self.drawn(now);
            for s in &mut self.samples {
                s.tick -= back;
            }
            let interval = self.newest_tick().map_or(1.0, |newest| (tick - newest).clamp(1.0, TICK_HZ));
            self.samples.push_back(Sample { tick, stamp: at, pose, rewind: flags.rewind });
            let (after, after_q) = (self.root_at(now), self.rotation_at(now));
            let turn = (before_q * after_q.conjugate()).normalize();
            self.correction = Some(Correction { offset: before - after, turn, since: now, over: interval });
        }
        if snap {
            self.samples.push_back(Sample { tick, stamp: at, pose, rewind: flags.rewind });
        }
        self.epoch = Some(flags.epoch);
        while self.samples.len() > MAX_SAMPLES {
            self.samples.pop_front();
        }
        if self.delays.len() == DELAY_WINDOW {
            self.delays.pop_front();
        }
        self.delays.push_back((now - tick).max(0.0));
        let wanted = self.delay_ticks();
        let delay = self.play.filter(|_| !snap).map_or(wanted, |p| p.at(now));
        self.play = Some(Play { delay, wanted, since: now });
        if snap { Push::Snapped } else { Push::Accepted }
    }

    /// The send interval between the newest two samples (ticks; one tick with fewer).
    fn interval(&self) -> f64 {
        let n = self.samples.len();
        if n < 2 { 1.0 } else { (self.samples[n - 1].tick - self.samples[n - 2].tick).max(1.0) }
    }

    /// How far behind this client's time the joints are drawn: the largest recent arrival delay plus one interval.
    pub fn delay_ticks(&self) -> f64 {
        self.delays.iter().copied().fold(0.0, f64::max) + self.interval()
    }

    /// The extrapolation's age cap (ticks): the largest recent arrival delay plus [`Self::cap_intervals`] send
    /// intervals — a cap per tier, from this racer's own arrivals (its tier sets the interval, the link the delay) —
    /// or the fixed cap a measurement sets.
    pub fn cap_ticks(&self) -> f64 {
        match self.fixed_cap_s {
            Some(s) => s * TICK_HZ,
            None => self.delays.iter().copied().fold(0.0, f64::max) + self.cap_intervals * self.interval(),
        }
    }

    /// The newest sample's age at `now`, capped (ticks).
    fn capped_age(&self, newest: f64, now: f64) -> f64 {
        (now - newest).clamp(0.0, self.cap_ticks().max(0.0))
    }

    /// The bracket's blend at tick `t` (`GhostReplay::pose`'s rule: the first sample at or after `t` and the one
    /// before, held at both ends).
    fn blend_at(&self, t: f64) -> Option<GhostPose> {
        let i = self.samples.partition_point(|s| s.tick < t);
        let n = self.samples.len();
        if n == 0 {
            return None;
        }
        if i == 0 {
            return Some(self.samples[0].pose);
        }
        if i == n {
            return Some(self.samples[n - 1].pose);
        }
        let (a, b) = (&self.samples[i - 1], &self.samples[i]);
        let u = ((t - a.tick) / (b.tick - a.tick)) as f32;
        Some(GhostPose::blend(&a.pose, &b.pose, u))
    }

    /// The way between the samples: the console's own curve for a replay's trajectory (`trajectory_point`), which goes
    /// by their velocities and bends where a jump or a landing lies between them.
    fn way_at(&self, t: f64) -> Option<Vec3> {
        let place = |s: &Sample| Vec3::from_array(s.pose.trajectory_position);
        let n = self.samples.len();
        let newest = self.samples.back()?;
        let i = self.samples.partition_point(|s| s.tick < t);
        if i == 0 {
            return self.samples.front().map(place);
        }
        if i == n {
            if newest.rewind {
                return Some(place(newest));
            }
            let past = (t - newest.tick).min(PLAY_ON_TICKS) as f32;
            return Some(place(newest) + Vec3::from_array(newest.pose.velocity) * VELOCITY_TICKS_PER_TICK * past);
        }
        let (a, b) = (&self.samples[i - 1], &self.samples[i]);
        let span = b.tick - a.tick;
        let u = ((t - a.tick) / span) as f32;
        if a.rewind || b.rewind {
            return Some(place(a).lerp(place(b), u));
        }
        let [x, y, z, _] = trajectory_point(&a.pose, 0.0, &b.pose, (span / TICK_HZ) as f32, u);
        Some(Vec3::new(x, y, z))
    }

    /// The bracket of the view at `now` (the joints' time, one interval and the delay late): the ticks between its two
    /// samples, or none when the time lies beyond the newest (or before the oldest) and the pose holds there.
    pub fn bracket_span(&self, now: f64) -> Option<f64> {
        let t = now - self.delay_ticks();
        let i = self.samples.partition_point(|s| s.tick < t);
        (i > 0 && i < self.samples.len()).then(|| self.samples[i].tick - self.samples[i - 1].tick)
    }

    /// The root without the correction: the newest sample extrapolated by its age (capped), or held while a rewind
    /// plays (its recorded velocity points the other way).
    fn root_at(&self, now: f64) -> Vec3 {
        let Some(newest) = self.samples.back() else { return Vec3::ZERO };
        let p = Vec3::from_array(newest.pose.trajectory_position);
        if newest.rewind {
            return p;
        }
        let age = self.capped_age(newest.tick, now);
        p + Vec3::from_array(newest.pose.velocity) * VELOCITY_TICKS_PER_TICK * age as f32
    }

    /// The trajectory rotation without the correction: the newest sample's turned on by its capped age at the turn
    /// rate between the newest two samples (the shorter way), or held while a rewind plays or with one sample.
    // PORT(choice): the turn rate of the newest two samples, measured over 8 network bots at 50 ms ± 20 ms per hop and
    // 2 % loss (round net3): the drawn rotation's mean error near / middle / far 13.4 / 24.2 / 53.4° against 24.0 /
    // 30.6 / 53.1° for the bracket's (phase 2's, one interval late) and 20.7 / 27.9 / 49.9° for the newest sample's not
    // turned; tuning: the trajectory rotation's own predictability at the samples' ages on recorded rides (a carve's
    // turn reverses within the far tier's interval); the game has no live racers.
    fn rotation_at(&self, now: f64) -> Quat {
        let n = self.samples.len();
        let Some(newest) = self.samples.back() else { return Quat::IDENTITY };
        let q = quat(newest.pose.trajectory_rotation);
        if newest.rewind || n < 2 {
            return q;
        }
        let before = &self.samples[n - 2];
        let span = newest.tick - before.tick;
        if span <= 0.0 {
            return q;
        }
        let mut step = q * quat(before.pose.trajectory_rotation).conjugate();
        if step.w < 0.0 {
            step = -step;
        }
        let (axis, angle) = step.normalize().to_axis_angle();
        let turned = angle * (self.capped_age(newest.tick, now) / span) as f32;
        if !turned.is_finite() || !axis.is_finite() {
            return q;
        }
        (Quat::from_axis_angle(axis, turned) * q).normalize()
    }

    /// The extrapolated root and rotation with what is left of the correction at `now` (blended out linearly over its
    /// interval).
    fn drawn(&self, now: f64) -> (Vec3, Quat) {
        let (mut root, mut rotation) = (self.root_at(now), self.rotation_at(now));
        if let Some(c) = self.correction {
            let k = (1.0 - (now - c.since) / c.over).clamp(0.0, 1.0) as f32;
            root += c.offset * k;
            rotation = (Quat::IDENTITY.slerp(c.turn, k) * rotation).normalize();
        }
        (root, rotation)
    }

    /// The root extrapolated from the newest sample alone, without what is left of the arrival's correction: what
    /// `pose-rate.md` §5 measured by age (the network measurement's comparison).
    pub fn extrapolated_root(&self, now: f64) -> Option<Vec3> {
        (!self.samples.is_empty()).then(|| self.root_at(now))
    }

    /// The racer at this client's tick `now` (the fixed step's tick, or a drawn frame's between two).
    pub fn view(&self, now: f64) -> Option<LiveView> {
        let newest = self.samples.back()?;
        let late = match self.mode {
            LiveMode::Interpolate => now - self.play.map_or(0.0, |p| p.at(now)),
            LiveMode::Extrapolate => now - self.delay_ticks(),
        };
        let pose = self.blend_at(late)?;
        let (root, rotation) = match self.mode {
            LiveMode::Interpolate => (self.way_at(late)?, pose.trajectory_rotation),
            LiveMode::Extrapolate => {
                let (root, q) = self.drawn(now);
                (root, q.to_array())
            }
        };
        Some(LiveView { pose, root, rotation, age_ticks: (now - newest.tick).max(0.0) })
    }
}

/// A sample's rotation (`x, y, z, w`) as a unit quaternion (a zero one as the identity).
fn quat(q: [f32; 4]) -> Quat {
    let q = Quat::from_array(q);
    if q.length_squared() > 0.0 && q.is_finite() { q.normalize() } else { Quat::IDENTITY }
}

/// A live racer: the server's rider number, its pose source, and the root and in-air flag of its view at the last
/// [`super::BotRace::update_live`] (the score manager's inputs).
#[derive(Clone, Debug)]
pub struct LiveRacer {
    pub id: u16,
    pub pose: LivePose,
    pub position: Vec3,
    pub in_air: bool,
}

/// The racer slots (`EventInputs::racers`, `MAX_RACERS`) the bots leave free, held by the live racers nearest the
/// player — in a round (multiplayer phase 3) the riders nearest it in the HUD boards' ranking of every rider, in that
/// order (the caller's [`super::BotRace::set_live_order`]), else the nearest by distance: contiguous after the bots
/// (the score manager stops at the first empty slot), re-chosen at most once a second and at once when an occupant
/// leaves.
#[derive(Clone, Debug, Default)]
pub struct LiveSlots {
    slots: [Option<u16>; crate::event::MAX_RACERS],
    chosen_at: Option<f64>,
    stale: bool,
    /// The round's riders nearest the player in the HUD boards' ranking of every rider, nearest first (none outside a
    /// round).
    order: Option<Vec<u16>>,
}

/// Ticks between two choices of the slots' occupants (one second).
// PORT(choice): the occupants re-chosen at most once a second (the ranking's neighbours in a round, else the nearest
// live racers): the HUD's race leaderboard reorders its rows with an animation (`MovingUp` / `MovingDown`) that a
// faster choice would restart; tuning: the leaderboard's rows watched over a window's round with 16 riders; the game's
// events have at most six rivals and no live riders.
const RECHOOSE_TICKS: f64 = TICK_HZ;

impl LiveSlots {
    /// The occupied slots: (slot, rider).
    pub fn occupants(&self) -> impl Iterator<Item = (usize, u16)> + '_ {
        self.slots.iter().enumerate().filter_map(|(k, s)| s.map(|id| (k, id)))
    }
}

impl super::BotRace {
    /// A live racer joins (nothing if one of its number is there).
    pub fn add_live(&mut self, id: u16) {
        if !self.live.iter().any(|r| r.id == id) {
            self.live.push(LiveRacer { id, pose: LivePose::default(), position: Vec3::ZERO, in_air: false });
        }
    }

    /// The order of the slots' occupants in a round (the riders nearest the player in the ranking, nearest first);
    /// `None` outside a round (the nearest by distance). A changed order is taken at the next choice.
    pub fn set_live_order(&mut self, order: Option<Vec<u16>>) {
        self.live_slots.order = order;
    }

    /// A live racer leaves; its slot is chosen again at the next update.
    pub fn remove_live(&mut self, id: u16) {
        self.live.retain(|r| r.id != id);
        if self.live_slots.slots.contains(&Some(id)) {
            self.live_slots.stale = true;
        }
    }

    pub fn live_mut(&mut self, id: u16) -> Option<&mut LiveRacer> {
        self.live.iter_mut().find(|r| r.id == id)
    }

    /// Each live racer's view at this client's tick `now` (its root and in-air flag), then the slots after the bots'
    /// for the nearest to `player` (racers without a sample yet are not chosen). Returns the slots whose occupant
    /// changed: their racer progress starts over.
    pub fn update_live(&mut self, now: f64, player: Vec3) -> Vec<usize> {
        for r in &mut self.live {
            if let Some(v) = r.pose.view(now) {
                r.position = v.root;
                r.in_air = v.pose.flags & ssx_formats::ghost::FLAG_IN_AIR != 0;
            }
        }
        let slots = &mut self.live_slots;
        let due = slots.stale || slots.chosen_at.is_none_or(|at| now - at >= RECHOOSE_TICKS || now < at);
        if !due {
            return Vec::new();
        }
        slots.chosen_at = Some(now);
        slots.stale = false;
        let first = self.bots.len().min(crate::event::MAX_RACERS);
        let free = crate::event::MAX_RACERS - first;
        let shown = |id: u16| self.live.iter().any(|r| r.id == id && !r.pose.is_empty());
        let chosen: Vec<u16> = match &slots.order {
            // the round's ranking around the player, in its order
            Some(order) => order.iter().copied().filter(|&id| shown(id)).take(free).collect(),
            None => {
                let mut near: Vec<(f32, u16)> = self
                    .live
                    .iter()
                    .filter(|r| !r.pose.is_empty())
                    .map(|r| (r.position.distance_squared(player), r.id))
                    .collect();
                near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                near.iter().take(free).map(|&(_, id)| id).collect()
            }
        };
        let end = first + chosen.len();
        let mut next = [None; crate::event::MAX_RACERS];
        // occupants still chosen keep their slot when it stays within the contiguous run
        for (slot, kept) in slots.slots[first..end].iter().zip(&mut next[first..end]) {
            if let Some(id) = slot.filter(|id| chosen.contains(id)) {
                *kept = Some(id);
            }
        }
        for &id in &chosen {
            if next.contains(&Some(id)) {
                continue;
            }
            if let Some(k) = (first..end).find(|&k| next[k].is_none()) {
                next[k] = Some(id);
            }
        }
        let changed = (0..crate::event::MAX_RACERS).filter(|&k| next[k] != slots.slots[k]).collect();
        slots.slots = next;
        changed
    }
}

#[cfg(test)]
mod tests;
