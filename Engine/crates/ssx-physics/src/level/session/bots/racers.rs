//! The racers manager's side of the racers (`Docs/research/bots.md` §16): which racers hold a pool entity
//! (`Racers_Activate` 0x82501438 / `Racers_Deactivate` 0x82501990), their fades (`Racers_UpdateFade` 0x82501BA0),
//! the leaderboard's presence (0x824FDE78) and the end of a playback (0x8253A620): a kind-1 racer kept idling, any other
//! faded out and dropped. One [`BotRace::update_racers`] per execution of the simulation phase (`FUN_82502958` from
//! 0x823D1A98 → 0x824BB788 → 0x824B52B0, after the ghost recorder, before `ScoreManager_Update`), in a pause too. The
//! alpha each update hands `Racer_SetTint` 0x824FD6A0 also colours and shows the racer's ribbon trail ([`super::ribbon`]).

use glam::Vec3;

use super::spawner::{self, RacerCandidate};
use super::{Bot, BotRace};

/// The racers manager's list of active racers (+0x18) and its pool of `ghost%d` entities (+0x30): the constructor
/// 0x824FFA18 reserves both to the config's +0 (0x824FFB34…0x824FFB44), which `GhostManager_Config` 0x824BB948 sets
/// to 4; an activation takes a free entity only while the list is below its capacity (0x8250273C…0x82502760).
pub const RACER_POOL: usize = 4;

/// The fade waits this many updates after the activation (+0x40 > 4, 0x82501D7C).
pub const FADE_WAIT_UPDATES: u32 = 4;
/// `Racers_Activate`'s target +0x48 = 1 and rate +0x4C = 2/3 per second (0x82501610…).
pub const FADE_IN_RATE: f32 = 2.0 / 3.0;
/// The fade-out (0x82501F98…0x82501F9C): target 0, rate `[0x82036324]` = −2/3 per second.
pub const FADE_OUT_RATE: f32 = f32::from_bits(0xBF2A_AAAB);
/// The fade is at its target within `[0x82035EC4]` = 2⁻¹⁶ (0x82501DD0…0x82501DDC).
pub const FADE_AT_TARGET: f32 = f32::from_bits(0x3780_0000);
/// A target within ±`[0x82035EFC]` = 2⁻²³ is 0 (0x82501DF0…0x82501E0C).
pub const FADE_TARGET_ZERO: f32 = f32::from_bits(0x3400_0000);

/// The seconds one racers update fades by.
// PORT(choice): one simulation step, 1/SIM_HZ s, per update; the console fades by the time its racers manager's
// stopwatch measured since the previous update (`FUN_82FEE260`, read at 0x82501BC8 and restarted from the time base at
// 0x82501BD8…0x82501BE8; `fmadds` with +0x4C at 0x82501D8C), one update per simulation step, so the step's period while
// the console keeps its rate. The port's fixed steps run in catch-up batches inside one rendered frame, where a
// measured interval would not be the simulated one.
pub const FADE_STEP_S: f32 = 1.0 / crate::SIM_HZ;

/// The racers' view (`FUN_824FD540`, each racers update): the game camera's (`GameCameraManager_Update` 0x82EE7758)
/// eye pulled back along its forward by `[0x820361E0]` = 10 m, its forward and up (+0x20 / +0x30), the camera's aspect
/// (+0x8) to 1/10000 (`fctiwz` of ·10000 at 0x824FD5D0, `FUN_82EE93D8` divides by 10000), a vertical field of
/// `[0x820BE90C]` 0.75 · the display's +0x10 / that aspect (0x82EE9490…0x82EE94C4), the display's near plane +0x18 and
/// the far plane `[0x82036310]` = 110 m (0x824FD610); the display object (`[0x8390B910]`, made by 0x82EEB350) keeps
/// its constructor's values, +0x10 = `[0x82189418]` π/3 and +0x18 = 0.5 (only 0x82EE93D8, 0x82EE9F20 and 0x82EEAF80
/// read the pointer; nothing writes the fields). `Frustum_Build` 0x829E9AC0 makes the six planes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RacersView {
    pub eye: Vec3,
    pub forward: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub tan_half_v: f32,
    pub aspect: f32,
}

/// The racers' view's eye behind the camera (m, `[0x820361E0]`).
pub const RACERS_VIEW_PULL_BACK: f32 = 10.0;
/// Its far plane (m, `[0x82036310]`) and the display's near plane (m, 0x82EEB438).
pub const RACERS_VIEW_FAR: f32 = 110.0;
pub const RACERS_VIEW_NEAR: f32 = 0.5;
/// The sphere the on-screen test puts at a racer's entity (`[0x820361DC]` = 1 m, 0x82501EC0).
pub const RACER_SPHERE_RADIUS: f32 = 1.0;

impl RacersView {
    /// The view of a camera at `position` looking along `forward` with `up`, on a display of `aspect`.
    pub fn of_camera(position: Vec3, forward: Vec3, up: Vec3, aspect: f32) -> Self {
        let forward = forward.normalize_or_zero();
        let right = forward.cross(up).normalize_or_zero();
        let up = right.cross(forward);
        // the aspect to 1/10000 (0x824FD5CC…0x824FD5D8, 0x82EE93F8…0x82EE9420)
        let aspect = ((aspect * 10_000.0).trunc() / 10_000.0).max(f32::MIN_POSITIVE);
        let vfov = 0.75 * std::f32::consts::FRAC_PI_3 / aspect;
        Self {
            eye: position - RACERS_VIEW_PULL_BACK * forward,
            forward,
            right,
            up,
            tan_half_v: (0.5 * vfov).tan(),
            aspect,
        }
    }

    /// The on-screen test (0x829E97E8 → 0x829E90D8): the sphere at `centre` of `radius` is behind none of the six
    /// planes by more than its radius (each plane's dot4 with the centre and w = `[0x838F87A0]`.w, the static
    /// initialiser 0x8378C6C8's (1, 1, 1, 1); `Frustum_Build` normalises the planes, 0x829EA098…).
    pub fn sees(&self, centre: Vec3, radius: f32) -> bool {
        let d = centre - self.eye;
        let (x, y, z) = (d.dot(self.right), d.dot(self.up), d.dot(self.forward));
        let side = |offset: f32, tan_half: f32| (z * tan_half - offset.abs()) / tan_half.mul_add(tan_half, 1.0).sqrt();
        z - RACERS_VIEW_NEAR >= -radius
            && RACERS_VIEW_FAR - z >= -radius
            && side(x, self.tan_half_v * self.aspect) >= -radius
            && side(y, self.tan_half_v) >= -radius
    }
}

/// A racer's entry while it holds a pool entity (record flag 0x2): the update count +0x40, the fade +0x44, its
/// target +0x48 and rate +0x4C.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RacerEntry {
    pub updates: u32,
    pub fade: f32,
    pub target: f32,
    pub rate: f32,
    /// The racer's `IRaceInterface` +0x28 (`crate::event::RacerProgress::clock_ms`) as the last racers update read it
    /// for the alpha (`crate::session::bots::racer_alpha`), not as the score manager left it after that update: 0 until
    /// an update has read it (`Racers_Activate` runs after the fades, so the activating update reads none). See
    /// [`BotRace::update_racers`] for the order.
    pub race_clock_ms: u32,
}

impl RacerEntry {
    /// `Racers_Activate` 0x82501438: +0x40 = 0, +0x44 = 0, +0x48 = 1, +0x4C = 2/3 (0x82501610…0x82501648).
    pub fn activated() -> Self {
        Self { updates: 0, fade: 0.0, target: 1.0, rate: FADE_IN_RATE, race_clock_ms: 0 }
    }

    /// One update's fade (0x82501D6C…0x82501EA4, 0x82501F50…0x82501F9C): after 4 updates the fade moves by
    /// `rate · dt_s` in [0, 1]; at its target (within 2⁻¹⁶) it takes it and stops, and at a target of 0 the entry
    /// leaves when record flag 0x10 (dropped: a network record's), 0x8 (removed) or not 0x40 (the `GMPY` window holds
    /// more than one sample, `ssx_assets::ghosts::GhostPlayback::gmpy_held`; read at 0x82501DA4…0x82501DC0) holds
    /// (0x82501E20…0x82501E6C) — only a removed racer's target is 0, so it leaves whatever the other flags. Then a
    /// removed racer fades out; the other test (no 0x40 and a key other than −1) never holds for a request with the
    /// start-slot flag (+0x84 = 1 → key −1, 0x824B70C0…0x824B712C), which every builder sets. Returns whether the
    /// entry leaves.
    pub fn update(&mut self, dt_s: f32, removed: bool) -> bool {
        self.update_flags(dt_s, removed, true)
    }

    /// [`Self::update`] with the two tests on the record's flags as `Racers_UpdateFade` reads them for any record: `leave`
    /// the release test at a target of 0 (0x82501E20…0x82501E6C: flag 0x10, 0x8 or no 0x40), `out` the fade-out test
    /// (0x82501F50…0x82501F9C: flag 0x8, or no 0x40 and a key other than −1). A network record (key 1) fades out as soon
    /// as its `GMPY` window holds fewer than two samples and leaves once faded out.
    pub fn update_flags(&mut self, dt_s: f32, out: bool, leave: bool) -> bool {
        self.updates = self.updates.saturating_add(1);
        if self.updates > FADE_WAIT_UPDATES {
            self.fade = (self.fade + self.rate * dt_s).clamp(0.0, 1.0);
        }
        let mut leaves = false;
        if (self.target - self.fade).abs() < FADE_AT_TARGET {
            (self.rate, self.fade) = (0.0, self.target);
            leaves = leave && (-FADE_TARGET_ZERO..=FADE_TARGET_ZERO).contains(&self.target);
        }
        if out {
            (self.target, self.rate) = (0.0, FADE_OUT_RATE);
        }
        leaves
    }
}

/// Where a kept racer idles: its trajectory as the last update of its playback left it, which the idle's
/// `PinTrajectoryTag`s hold (`VEC_PrevPosition` / `QUAT_PrevOrientation`, cached by `CacheTrajectorySceneOp_Execute`
/// 0x82D01BC8 before the update that left the playback; the driver 0x82D02340 writes the trajectory element's position
/// and orientation, 0x82D02460…0x82D02480).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeptPin {
    pub position: Vec3,
    /// `x, y, z, w`.
    pub rotation: [f32; 4],
}

impl Bot {
    /// The replay is still fed: neither removed (flag 0x8) nor kept.
    pub fn playing(&self) -> bool {
        !self.removed && self.kept.is_none()
    }

    /// The block of [`Bot::pose`] with the recorded rider's own velocity word
    /// (`ssx_assets::ghosts::GhostPlayback::recorded_pose`), for a camera that follows the racer and the spray a watcher
    /// sees; none before the first block and for a racer that idles after its playback.
    pub fn recorded_pose(&self) -> Option<ssx_assets::ghosts::GhostPose> {
        self.pose.as_ref().filter(|_| self.kept.is_none())?;
        self.playback.recorded_pose(&self.replay)
    }

    /// The recording from its first samples: the playback only ever goes forward through them, so a time before the
    /// last one is reached from the start.
    pub(super) fn play_again(&mut self) {
        self.playback = ssx_assets::ghosts::GhostPlayback::new();
        self.playback.start();
        self.playback.activate(&self.replay);
    }

    /// The end of the playback (0x8253A620, from `GhostManager_FeedPlayback` 0x824B5E50 when a stream passed its last
    /// sample): a racer of kind 1 (record +0x1888 = request +0x80) that holds a pool entity (0x824B53C8 → the map
    /// lookup 0x824FDD20) is kept — its `BLN_RewindActive` cleared (0xB651B7C8 vt+0x14 with 0), so `SF_GameLoop` leaves
    /// `state_rewind` for `state_gameloop_gameplay`'s `sf_ghost_idle` — pinned at the trajectory the rewind playback
    /// last wrote ([`Bot::pose`], at the clock `before` this update; none written: where it was spawned); any other is
    /// removed (flag 0x8, 0x8253A6B8). `BLN_RewindActive` is game state 0x117 (vt+0x14 = 0x82ABCCD0 →
    /// `GameState_SetBool` 0x82AAB860 with id 0x117).
    pub(super) fn end_playback(&mut self, before: f32) {
        self.ended = Some(before);
        if self.request.racer_kind == 1 && self.entry.is_some() {
            self.kept = Some(self.pose.as_ref().map(|p| KeptPin {
                position: Vec3::from_array(p.trajectory_position),
                rotation: p.trajectory_rotation,
            }));
        } else {
            self.removed = true;
        }
    }
}

impl BotRace {
    /// `GhostManager_StartPlayback` 0x824B5D98 from the race start's handler 0x824B62C0 (`MsgTriggerRaceStart`, in the
    /// physics step before this execution's racers update): per slot not yet playing, every channel flushed (0x825392E8
    /// clears record flag 0x20; `GhostPlayback::start`), record flag 0x8 cleared (0x825391E0) and the slot playing; the
    /// clocks start at the next frame's head ([`Self::step`]). The `GMPY` channel's flush (`GhostChannelGmpy_Reset`
    /// 0x824BE300) hands an active racer's element vt+0x10(1) (0x82ABCC80): its ring cleared (0x82C65170) and its
    /// `BLN_RewindActive` (game state 0x117, 0x82AAB860) set, so a kept racer leaves its idle for the playback again.
    pub fn on_race_start(&mut self) {
        for b in self.bots.iter_mut().filter(|b| !b.playback.playing()) {
            b.playback.start();
            b.removed = false;
            b.ended = None;
            if b.entry.is_some() {
                b.kept = None;
            }
        }
    }

    /// The racers manager's update (`FUN_82502958`) on `dt_s` ([`FADE_STEP_S`]): the fades
    /// (`Racers_UpdateFade` 0x82501BA0) and the entries that leave (0x82502274 → `Racers_Deactivate`), each active
    /// racer's presence (0x824FDE78: entity +0x454 = record flag 0x20), then the stream masks (0x824FDF60), the choice
    /// (0x825022D0, [`Self::choice`]) and the far drop (0x824FDA48), the spawner's parts for a network session's
    /// records (flag 0x1): the swaps of the choice take only records whose key is not −1, none of the race's racers.
    ///
    /// `clocks` are the score manager's racers (`crate::event::EventManager::racers`, bot `i` its racer `i`) as they
    /// stand when this update runs: each active entry takes its racer's +0x28 for the alpha
    /// ([`RacerEntry::race_clock_ms`]).
    pub fn update_racers(&mut self, dt_s: f32, clocks: &[crate::event::RacerProgress]) {
        // the entries the notified players' records hold come first in the map (their keys are the smaller)
        if let Some(sp) = self.spawner.as_mut() {
            sp.set_ring_times();
            sp.fade_records(dt_s);
        }
        let mut leaving = Vec::new();
        for (i, b) in self.bots.iter_mut().enumerate() {
            let removed = b.removed;
            if let Some(e) = b.entry.as_mut() {
                if e.update(dt_s, removed) {
                    leaving.push(i);
                }
                // `FSGameSimulationBE_Step` 0x823D2DF0 runs `GhostManager_Update` (0x823D314C), then 0x823D1B10, whose
                // simulation phase `FUN_823D18B8` (called at 0x823D1BAC) runs, with no branch between them: this update
                // at 0x823D1A98 (→ 0x824BB788 → 0x824B52B0 → `FUN_82502958` → `Racers_UpdateFade` at 0x8250298C), which
                // reads +0x28 through vt+0x24 (0x82ACDA50) at 0x82502204 and hands the alpha to `Racer_SetTint`
                // 0x824FD6A0 at 0x82502244 (the render interface's slot 0x14); `RenderObjStateMgr_UpdateAllSlot14`
                // 0x829E68E0 at 0x823D1AB4; then the score manager at 0x823D1AD0 (→ 0x824CE910, which writes +0x28
                // through vt+0x20 at 0x824CC520…0x824CC534). The race start's execution, whose score manager writes
                // the first clock, so draws an Explore racer with the 0 read before it: hidden at its start slot.
                e.race_clock_ms = clocks.get(i).map_or(0, |r| r.clock_ms);
            }
        }
        for i in leaving {
            if let Some(b) = self.bots.get_mut(i) {
                b.entry = None;
                b.playback.deactivate();
                if let Some(sp) = self.spawner.as_mut() {
                    sp.release_racer(b.slot);
                }
            }
        }
        for b in self.bots.iter_mut().filter(|b| b.entry.is_some()) {
            b.present = b.playback.fed();
        }
        // (the same pass over the map for the entries the notified players' records hold)
        if let Some(sp) = self.spawner.as_mut() {
            sp.record_presence();
        }
        if let Some(sp) = self.spawner.as_mut() {
            sp.update_masks();
        }
        self.choice();
        if let Some(sp) = self.spawner.as_mut() {
            sp.far_drop();
        }
    }

    /// 0x825022D0, the choice (each racers update; and at a slot's creation, [`Self::slot_made`]): the spawner's
    /// ([`spawner::Spawner::choose`]) over its records and the racers, or, in a race without one, its part for racers
    /// alone — the candidates are the racers with a slot, inactive and not removed, sorted by key (0x82504878 → the
    /// insertion sort 0x82503A58, stable): with every key −1 (the start-slot flag), the records' order, which is the
    /// slots' (their keys); one takes a free entity while the active list is below its capacity (0x8250273C…0x82502760)
    /// and the pass ends at the first activation (0x82502778). An activation (`Racers_Activate` 0x82501438 at
    /// 0x8250276C) resets the racer's points and hands its record's held samples to the handlers
    /// (`GhostPlayback::activate`).
    pub(super) fn choice(&mut self) {
        let mut candidates: Vec<RacerCandidate> = (self.bots.iter().enumerate())
            .filter(|(_, b)| b.slot != 0 && b.entry.is_none() && !b.removed)
            .map(|(index, b)| RacerCandidate {
                index,
                slot: b.slot,
                racer_type: b.request.racer_type,
                character: b.request.character,
            })
            .collect();
        candidates.sort_by_key(|c| c.slot);
        let bound = match self.spawner.as_mut() {
            Some(sp) => sp.choose(&candidates),
            None => {
                let active = self.bots.iter().filter(|b| b.entry.is_some()).count();
                candidates.first().filter(|_| active < RACER_POOL).map(|c| c.index).into_iter().collect()
            }
        };
        for index in bound {
            if let Some(b) = self.bots.get_mut(index) {
                b.entry = Some(RacerEntry::activated());
                b.playback.activate(&b.replay);
            }
        }
    }
}

impl BotRace {
    /// The racers `keep` refuses taken out of the race; one that held an entry of the spawner gives it back
    /// (`Racers_Deactivate` 0x82501990) — its slot went with the ghosts module or its request.
    pub(super) fn forget_racers(&mut self, mut keep: impl FnMut(&Bot) -> bool) {
        let mut spawner = self.spawner.take();
        self.bots.retain(|b| {
            let kept = keep(b);
            if !kept
                && b.entry.is_some()
                && let Some(sp) = spawner.as_mut()
            {
                sp.release_racer(b.slot);
            }
            kept
        });
        self.spawner = spawner;
    }

    /// The slot of racer `index` made (`GhostManager_CreateGhostSlot` 0x824B7050): its key the next count of
    /// [`Self::slots_made`] + 0x40000000 (0x824B70A4…0x824B70B4, [`Bot::slot`]); then, for a request with the start-slot
    /// flag (+0x84 = 1 → the info's bit 0x10 → r21 = −1, `cmpwi r21,-1` at 0x824B72B8; every builder sets it),
    /// 0x82503A00 at 0x824B72C4: `Racers_SpawnEntities` 0x82503940 (0x82503A14: the spawner's missing entities) and
    /// one choice (0x825022D0 at 0x82503A40, [`Self::choice`]; its float argument f1 = 0 is never read), on the racers'
    /// view of the game camera (`FUN_824FD540` at 0x82503A2C). The racer binds at its slot's creation, before the
    /// level's first racers update.
    pub(super) fn slot_made(&mut self, index: usize) {
        let Some(b) = self.bots.get_mut(index) else { return };
        self.slots_made = self.slots_made.wrapping_add(1);
        b.slot = self.slots_made.wrapping_add(0x4000_0000);
        if let Some(sp) = self.spawner.as_mut() {
            sp.spawn_entities();
        }
        self.choice();
    }

    /// A Global Event ride's spawner made for the race ([`Self::spawner`]), with `game_objects` the characters' game
    /// objects. The console's spawner is the ghost controller's from its constructor (0x824FFA18 at 0x824B6F2C), before
    /// any slot; the port's ride attaches it once the race is built, so the racers the level made before it are unbound
    /// here and each slot's creation runs again through it in the slots' order (0x82503A00: the entities made, one
    /// choice). The k-th pass binds what the k-th creation bound: the racers before it are bound or fail again first,
    /// as they did (a failed bind with nothing to evict ends the walk, 0x8250277C…0x8250278C).
    pub fn attach_spawner(&mut self, game_objects: std::collections::BTreeMap<u32, u32>) {
        let mut sp = spawner::Spawner::new();
        sp.game_objects = game_objects;
        self.spawner = Some(sp);
        for b in self.bots.iter_mut().filter(|b| b.entry.is_some()) {
            b.entry = None;
            b.playback.deactivate();
        }
        let made = self.bots.iter().filter(|b| b.slot != 0).count();
        for _ in 0..made {
            if let Some(sp) = self.spawner.as_mut() {
                sp.spawn_entities();
            }
            self.choice();
        }
    }
}

#[cfg(test)]
mod tests;
