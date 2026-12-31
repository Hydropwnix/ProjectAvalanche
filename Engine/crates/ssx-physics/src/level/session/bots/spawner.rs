//! The `GhostSpawner` (GhostController+0x1C8, made by 0x824FFA18) of a Global Event ride: its four `ghost%d` entries,
//! the map +0x18 of the records they hold, the free ones in their order (+0x30), the racers' pool rows (+0x94: the
//! roster 0x82425150 installs them, 0x82500DA8 copies them into the entries), the entities (`Racers_SpawnEntities`
//! 0x82503940) and, in each racers update ([`super::BotRace::update_racers`], `FUN_82502958`), its part for the players
//! BigWorld streams: their fades and releases (`Racers_UpdateFade` 0x82501BA0), the stream masks (0x824FDF60), the
//! choice (0x825022D0, binding with `Racers_Activate` 0x82501438 and evicting with `Racers_Deactivate` 0x82501990) and
//! the far drop (0x824FDA48). The race's own racers (the leader's ghost, the event's bots) bind through the same
//! choice: one map, one pool.
//!
//! The network's records are the replication owner's (`ssx_ui::game::liveevents::bigworld::records`): the session
//! hands their state in before the frame's steps ([`Spawner::records`]) and takes the spawner's writes back after
//! them ([`Spawner::take_effects`] and the flags of [`Spawner::records`]).
// Docs/research/ridernet/r12f-x37-bigworld-stream-choice.md §2 with ridernet.md §6.4's corrections

use glam::Vec3;
use ssx_assets::ghosts::GhostPose;
use ssx_assets::ghosts::playback::{GhostRing, PoseEntry};

use super::racers::{FADE_IN_RATE, RACER_SPHERE_RADIUS, RacerEntry, RacersView};

/// The entries (`GhostManager_Config` +0x14 = 4, 0x824BB978 / 0x824BB9C0; 3.02 TU2 0x824858C8 / 0x82485910): the
/// constructor reserves the map and the pool to it (0x824FFB34…0x824FFB44) and makes that many (0x824FFBCC…0x824FFC98).
pub const ENTRIES: usize = 4;
/// The candidate list's room (config +0x20 = 8, 0x824BB994): the constructor reserves +0x44 to it (0x824FFB48…
/// 0x824FFB50) and a pass appends only while there is room (0x82502634…0x82502654), so the sort 0x82504878 always
/// takes its insertion sort (28 elements and fewer, 0x825048D4): equal priorities keep the record order.
pub const CANDIDATES: usize = 8;
/// The records the stream masks keep at 3 (the same config +0x20, read through +0xA8 → +0xC at 0x824FE1E4).
pub const STREAMED_POSES: usize = 8;
/// Squared distances from the player (config +0x24 / +0x28 / +0x2C through +0xA8 → +0x10 / +0x14 / +0x18): the far
/// drop's (0x824FDB3C, 225 m), the masks' far one (0x824FE078, 170 m) and near one (0x824FE0F4, 100 m).
pub const DROP_D2: f32 = 50625.0;
pub const FAR_D2: f32 = 28900.0;
pub const NEAR_D2: f32 = 10000.0;
/// A bound record may be evicted after more than this many updates of its entry (`cmplwi r11,0x1e` at 0x82502448).
pub const EVICT_AFTER: u32 = 30;
/// … when it was off screen for more than this many seconds (`[0x8200740C]` = 2.0, 0x82502400) or is faded out.
pub const EVICT_OFF_SCREEN_S: f32 = 2.0;
/// A fade within this of 0 is 0 for the eviction (`[0x82035EFC]`, `fabs` at 0x82502410: 2⁻²³).
const FADE_ZERO: f32 = f32::from_bits(0x3400_0000);

/// The record's flags (+0x1878) the spawner reads and writes: bit 0x01 a notified player's (the stream), 0x02 bound,
/// 0x04 in view (0x82502604 / 0x82501F18), 0x08 refused, 0x10 gone, 0x20 fed, 0x40 its `GMPY` window holds two samples,
/// 0x100 marked for eviction (0x82502468), 0x200 a candidate (0x82502650).
pub const FLAG_STREAMED: u64 = 0x01;
pub const FLAG_BOUND: u64 = 0x02;
pub const FLAG_IN_VIEW: u64 = 0x04;
pub const FLAG_REFUSED: u64 = 0x08;
pub const FLAG_GONE: u64 = 0x10;
pub const FLAG_FED: u64 = 0x20;
pub const FLAG_GMPY_HELD: u64 = 0x40;
pub const FLAG_EVICTING: u64 = 0x100;
pub const FLAG_CANDIDATE: u64 = 0x200;
/// The flags the spawner owns ([`Spawner::records`]' writes back).
pub const SPAWNER_FLAGS: u64 = FLAG_BOUND | FLAG_IN_VIEW | FLAG_EVICTING | FLAG_CANDIDATE;

/// A notified player's record: +0x1880 = 1 (player-data+0xC, 0x824B649C → 0x8253A140), +0x1884 = 2 (0x8253A148),
/// +0x1888 = 2 (0x8253A150).
pub const NOTIFIED_PRIORITY: i32 = 1;
pub const NOTIFIED_RACER_TYPE: u32 = 2;
pub const NOTIFIED_KIND: u32 = 2;

/// `[0x838C9C50]`: the hash of "ghost_gameobject" (its static initialiser 0x836AA148 hashes the string 0x82036258 with
/// 0x82B95CF0 into word 0; word 1 stays 0): the hologram's style, the racers' pool's base row.
pub const fn ghost_gameobject() -> u32 {
    ssx_formats::attrib::fnv1(b"ghost_gameobject")
}

/// `[0x838FBABC]`: the hash of "" (0x837917B0 → 0x82B95CF0, the basis 0x811C9DC5), a new entry's style
/// (0x82503E98…0x82503EA4).
pub const fn no_style() -> u32 {
    ssx_formats::attrib::fnv1(b"")
}

/// A pool row (0x10 bytes): the style (`+0`, `+4`), `+8`, the character (`+0xC`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub style: u32,
    pub style_flag: u32,
    pub unk_08: u32,
    pub character: u32,
}

impl Row {
    /// The row 0x82504EA0 fills a short list with (0x82500E5C…0x82500E8C): `{[0x838C9C50], [0x838C9C54], 0, 0}`.
    pub const fn ghost() -> Self {
        Self { style: ghost_gameobject(), style_flag: 0, unk_08: 0, character: 0 }
    }
}

/// The entity `Racers_SpawnEntities` makes for an entry (`Racers_CreateEntity` 0x82503600 with the template chosen at
/// 0x8250398C…0x825039A0): "GhostSnowboarderRef" (0x820362E8) for the `ghost_gameobject` style, else
/// "BotSnowboarderRef" (0x820362D4) with the entry's character +0x3C.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Template {
    Ghost,
    Bot { character: u32 },
}

/// A notified player's record as the spawner reads it (the replication owner's, X36 §3.1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NetRecord {
    /// +0x000.
    pub key: u32,
    /// +0x1864: the player's `SNDR`, the id of the command 4 pairs.
    pub sender: u32,
    /// +0x1878.
    pub flags: u64,
    /// +0x1880 / +0x1884 / +0x1888 ([`NOTIFIED_PRIORITY`] …).
    pub priority: i32,
    pub racer_type: u32,
    pub kind: u32,
    /// +0x188C: `BIGD` word 1, the player's character.
    pub character: u32,
    /// +0x1850: the position the owner's last read wrote.
    pub position: Vec3,
    /// +0x1898: the stream mask.
    pub mask: u32,
}

/// Who holds a bound entry, by the key the map +0x18 holds: a notified player's record (`GC+0x1E4`'s count) or one of
/// the race's racers (its slot's key, `GC+0x1E0`'s count + 0x40000000, 0x824B70A4…0x824B70B4: [`super::Bot::slot`]),
/// which sorts after every notified key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Holder {
    Record(u32),
    Racer(u32),
}

/// What the session does for the spawner's writes, in their order ([`Spawner::take_effects`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// The record's mask (`record+0x1898`) set (0x824FE0D4, 0x824FE2C4, 0x824FE390, 0x824FE444).
    Mask { key: u32, mask: u32 },
    /// 0x825392E8 on the record's `GMPY` store (0x824FE0E0, 0x824FE39C): bits 0x20 and 0x40 cleared, the store
    /// emptied.
    ResetGmpy { key: u32 },
    /// Command 4 with the pass's `{SNDR, mask}` pairs (0x824FE4A4…0x824FE4C8, while the session is there).
    Streams(Vec<(u32, u32)>),
    /// 0x82539938 (3.02's TU2 0x82504440 with 0) for a record far away (0x824FDB54).
    Silent { key: u32 },
    /// The record bound to `entry` (0x82539458 at 0x82501904): the `GMPY` store's held samples handed to the entry's
    /// ring through the record object's +8 (the handler 0x824BE230 → the entry's +0x20 slot +8).
    Bound { key: u32, entry: usize },
}

/// A `ghost%d` entry (0x54 bytes, 0x82503E28; X37 §2.2).
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// +0x24: `ghost<i>` (0x820362CC "ghost%d", 0x824FFBD8); 0x82500DA8 builds the entity's name anew from it
    /// (0x8296B4E8 at 0x82500F3C), which the port does not draw.
    pub name: String,
    /// +0x30 / +0x34: the style the pool search compares (a row's words 0 and 1).
    pub style: u32,
    pub style_flag: u32,
    /// +0x3C: the row's character (0x82500F40…0x82500F48).
    pub character: u32,
    /// +0x00: the entity, once made.
    pub entity: Option<Template>,
    /// The entities `Racers_SpawnEntities` made for the entry so far: each is a new game object (0x82503600 →
    /// 0x82D40358, its pointer stored at +0x00 by 0x825039BC) with components of its own, its snow spray's emitters
    /// among them, which the teardown destroys with it ([`Self::teardown`]). A new count is a new entity.
    pub entity_serial: u32,
    /// +0x40…+0x4C while a notified player's record holds it: the update count, the fade, its target and rate.
    pub fade: RacerEntry,
    /// +0x50: the seconds off screen (0x82501F10…0x82501F28).
    pub off_screen_s: f32,
    /// The entity's rewind playback ring (the ghost interface +0x20: push +8 → 0x82C65040, the time +0xC, the clear
    /// +0x10 → 0x82C65170).
    pub ring: GhostRing<PoseEntry>,
    /// The ring's time at the step before: a watcher's frames are drawn between the two.
    before: f32,
    /// How far behind the session's clock a watcher sees the record: as late as its newest samples came.
    late: f32,
    /// What a watcher added to the newest sample's time ([`Entry::even_time`]).
    shift: f32,
}

// PORT(choice): what a Global Event's watcher sees of a record, which the console (no spectator) read at the session's
// clock once a step: the port's frames come between the steps, and a sample that is late over the internet had the
// record run on straight and jump back. The watcher sees it later by what its samples were late, at most this much, and
// that delay changes slowly, as a direct session's does (`live::DELAY_SHRINKS`); tuning: the lateness on real links.
const LATE_MOST_S: f32 = 0.6;
/// Kept between the drawn time and the newest sample.
const LATE_SPARE_S: f32 = 0.04;
/// The lateness forgotten in a step without a late sample.
const LATE_FORGOTTEN_S: f32 = 0.0007;
/// The part of its error the record's time takes back in a step, and the most, in parts of the step.
const TIME_GAIN: f32 = 0.05;
const TIME_SLEWS: (f32, f32) = (-0.25, 0.1);
/// Past this error the time is set, not brought there.
const TIME_SET_S: f32 = 0.75;
/// How far a watched record runs on past its newest sample.
const RUN_ON_S: f32 = 0.15;

// PORT(choice): a watcher takes a sample at the time its place fits, not at the one it was stamped with
// ([`Entry::even_time`]). The console's sender stamps the session's clock at its frame (slot +0x14, 0x8289EC08) on the
// place of its last step, and its receiver takes the stamp as it is: at 30 frames a second the two fall together, at a
// PC's frame rate they do not. The most a time is moved is a little over a step (1/30 s), below 3 m/s none is.
const SHIFT_MOST_S: f32 = 0.04;
/// The part of the shift that stays from sample to sample.
const SHIFT_KEPT: f32 = 0.9;
const SHIFT_MIN_SPEED: f32 = 3.0;

impl Entry {
    /// A sample's time for a watcher. A sender stamps the place of its last step with the time of its frame, so a
    /// rider at an even speed came at 25 % more in one interval and less in the next: the time goes by the way between
    /// the samples and their speeds, and back to the stamps' over the next ones. None: no newer sample.
    fn even_time(&mut self, sample: &PoseEntry) -> Option<f32> {
        let Some(newest) = self.ring.len().checked_sub(1).and_then(|k| self.ring.get(k)) else {
            self.shift = 0.0;
            return Some(sample.time);
        };
        let stamped = sample.time - (newest.time - self.shift);
        if stamped.is_nan() || stamped <= 0.0 {
            return None;
        }
        // (`VEC_Velocity`: metres per 1/60 s)
        let speed = |p: &GhostPose| Vec3::from_array(p.velocity).length() * 60.0;
        let way = Vec3::from_array(sample.pose.trajectory_position)
            .distance(Vec3::from_array(newest.pose.trajectory_position));
        let mean = (speed(&sample.pose) + speed(&newest.pose)) * 0.5;
        let off = way / mean - stamped;
        let known = mean > SHIFT_MIN_SPEED && off.abs() < 2.0 * SHIFT_MOST_S;
        let shift = (self.shift + if known { off } else { 0.0 }) * SHIFT_KEPT;
        self.shift = shift.clamp(-SHIFT_MOST_S, SHIFT_MOST_S);
        let time = (sample.time + self.shift).max(newest.time + 0.25 * stamped);
        self.shift = time - sample.time;
        Some(time)
    }

    /// A step of the record's time for a watcher, `clock` the session's: even steps, whenever the frame came.
    fn watch_step(&mut self, clock: f32) {
        let step = super::FADE_STEP_S;
        let Some(newest) = self.ring.len().checked_sub(1).and_then(|k| self.ring.get(k)).map(|e| e.time) else {
            (self.ring.time, self.before, self.late) = (clock, clock, 0.0);
            return;
        };
        self.late = (self.late - LATE_FORGOTTEN_S).max(clock - newest + LATE_SPARE_S).clamp(0.0, LATE_MOST_S);
        let (was, wanted) = (self.ring.time, clock - self.late);
        let error = wanted - (was + step);
        let set = error.is_nan() || error.abs() >= TIME_SET_S;
        let time =
            if set { wanted } else { was + step + (error * TIME_GAIN).clamp(TIME_SLEWS.0 * step, TIME_SLEWS.1 * step) };
        self.ring.time = time.min(newest + RUN_ON_S);
        self.before = if set { self.ring.time } else { was.min(self.ring.time) };
    }

    /// The record as drawn: a watcher's between its last two steps (`part` 0 to 1), another's as of the step.
    pub fn drawn_pose(&self, part: f32) -> Option<GhostPose> {
        self.ring.pose_at(self.before + (self.ring.time - self.before) * part)
    }

    fn new(index: usize) -> Self {
        Self {
            name: format!("ghost{index}"),
            style: no_style(),
            style_flag: 0,
            character: 0,
            entity: None,
            entity_serial: 0,
            fade: RacerEntry { target: 0.0, rate: 0.0, ..RacerEntry::activated() },
            off_screen_s: 0.0,
            ring: GhostRing::default(),
            before: 0.0,
            late: 0.0,
            shift: 0.0,
        }
    }

    /// The pose the entity is drawn in: its ring read at the ring's time ([`GhostRing::pose_at`]); `None` below two
    /// samples.
    pub fn pose(&self) -> Option<GhostPose> {
        self.ring.pose_at(self.ring.time)
    }

    /// [`Self::pose`] with the rider's own velocity word, for a watcher's camera and the spray it sees
    /// ([`GhostRing::recorded_at`]).
    pub fn recorded_pose(&self) -> Option<GhostPose> {
        self.ring.recorded_at(self.ring.time)
    }

    /// Where the entity stands (its interface's slot +0x14, read by the screen test 0x82501EA8): its pose's
    /// trajectory point, when it has one with finite coordinates.
    pub fn position(&self) -> Option<Vec3> {
        let p = Vec3::from_array(self.pose()?.trajectory_position);
        p.is_finite().then_some(p)
    }
}

// PORT(choice): a Global Event's watcher (the port's spectator; the console's game has none) measures the records'
// distances from where it looks, not from its own rider waiting at the start, and keeps the watched rider's record bound
// whether seen or not (the priority -1 of the console's own pinned racers).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Watch {
    pub reference: Vec3,
    pub record: Option<u32>,
}

/// The spawner (module docs).
#[derive(Clone, Debug, PartialEq)]
pub struct Spawner {
    pub watch: Option<Watch>,
    pub entries: Vec<Entry>,
    /// +0x18: the bound entries by holder, sorted (the map's order).
    map: Vec<(Holder, usize)>,
    /// +0x30: the free entries' list as its storage holds it, `pool_len` of them in use. A bind erases its entry and
    /// moves the later ones down (the slot past the new end keeps its old index), a release appends at the end, and
    /// the rows' copy writes through the storage's first four slots whatever the length (0x82500EC0 `lwzu` once per
    /// row).
    pool: [usize; ENTRIES],
    pool_len: usize,
    /// +0x94: the rows (0x82435B28's, [`Self::install_rows`]).
    pub rows: Vec<Row>,
    /// The character's game object (the `character` collection's field 0x030BB788, a RefSpec whose word +4 the bind
    /// reads, 0x825014B8…0x82501504): the style of a racer type 1 or 2. A character without one has 0 (3.02's null
    /// test, TU2 0x824CC034).
    pub game_objects: std::collections::BTreeMap<u32, u32>,
    /// The notified players' records, sorted by key, as the session handed them in; the spawner's flags written.
    pub records: Vec<NetRecord>,
    /// The racers' view of the game camera this frame (`FUN_824FD540`); `None`: nothing is in view.
    pub view: Option<RacersView>,
    /// The player's trajectory point (0x824B5380 → GC+0x1D8 vt+0x14) at the update.
    pub reference: Vec3,
    /// The session's clock (s), the rings' time for a notified player (0x824FDBE0: the record's bit 0x01).
    pub clock: f32,
    /// 3.02's head-to-head byte (session +0x10E0): no far drop in a heat (TU2 0x824C85A8…0x824C85C4).
    pub head_to_head: bool,
    /// The session is there (GC+0x1F0): the masks' command 4 is sent.
    pub session: bool,
    /// The live event manager's roster installs and copies this spawner has taken (the manager's calls reach the
    /// level's spawner through the level each frame).
    pub roster_taken: (u64, u64),
    effects: Vec<Effect>,
    /// The entity group "ghost" (key 0x838C9BE0, the one `ScoreManager_CollectRivals` walks) by the entries whose
    /// entities it holds, in its order: `Racers_Activate` appends the bound entry's entity (0x82501970 → 0x82D3D858:
    /// the group found by key in the manager's table, `array[count] = entity`, `count + 1`), `Racers_Deactivate` takes it
    /// out (0x82501B90 → 0x82D3D6B0: the last element moved into its place, `count − 1`) — [`Self::take`] and
    /// [`Self::give_back`].
    group: Vec<usize>,
    /// The entities' presence flag +0x454 by entry (the 0xD6FEE28B interface's vt+0x28, which the race leaderboard
    /// 0x824CC8B8 asks): [`Self::record_presence`] writes it for the entries the records hold; an entry the race's racers
    /// hold has its racer's ([`super::Bot::present`]). An entry keeps the last value written while nothing holds it.
    present: [bool; ENTRIES],
}

impl Default for Spawner {
    fn default() -> Self {
        Self::new()
    }
}

/// A candidate of the choice: a record's key or a racer's index, its priority as the sort's float.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Candidate {
    Record(u32),
    Racer(usize),
}

impl Spawner {
    /// The step's reference: the local rider's place, or a watcher's ([`Watch`]).
    pub fn set_reference(&mut self, rider: Vec3) {
        self.reference = self.watch.map_or(rider, |w| w.reference);
    }

    /// 0x824FFA18: four entries, all free in their order, no rows.
    pub fn new() -> Self {
        Self {
            watch: None,
            entries: (0..ENTRIES).map(Entry::new).collect(),
            map: Vec::with_capacity(ENTRIES),
            pool: std::array::from_fn(|i| i),
            pool_len: ENTRIES,
            rows: Vec::new(),
            game_objects: std::collections::BTreeMap::new(),
            records: Vec::new(),
            view: None,
            reference: Vec3::ZERO,
            clock: 0.0,
            head_to_head: false,
            session: false,
            roster_taken: (0, 0),
            effects: Vec::new(),
            group: Vec::with_capacity(ENTRIES),
            present: [false; ENTRIES],
        }
    }

    /// The free entries in their order.
    pub fn free(&self) -> &[usize] {
        &self.pool[..self.pool_len]
    }

    /// The bound entries in the map's order.
    pub fn bound(&self) -> impl Iterator<Item = (Holder, usize)> + '_ {
        self.map.iter().copied()
    }

    /// The entry `holder` holds.
    pub fn entry_of(&self, holder: Holder) -> Option<usize> {
        self.map.iter().find(|(h, _)| *h == holder).map(|&(_, e)| e)
    }

    /// Who holds `entry` now, if it is bound.
    pub fn holder_of(&self, entry: usize) -> Option<Holder> {
        self.map.iter().find(|&&(_, e)| e == entry).map(|&(h, _)| h)
    }

    /// The entity group "ghost" by entry, in its order: the bound entries' entities by their binds, a release's place
    /// taken by the last.
    pub fn group(&self) -> &[usize] {
        &self.group
    }

    /// The presence flag +0x454 of `entry`'s entity as last written ([`Self::record_presence`]).
    pub fn present(&self, entry: usize) -> bool {
        self.present.get(entry).copied().unwrap_or(false)
    }

    /// The record `key` as the session handed it in.
    pub fn record(&self, key: u32) -> Option<&NetRecord> {
        let i = self.records.binary_search_by_key(&key, |r| r.key).ok()?;
        self.records.get(i)
    }

    /// `FUN_824FDE78` (the racers update's, 0x82502994: after `Racers_UpdateFade` and its releases, before the choice)
    /// for the entries the records hold: over the map +0x18, each holder's record looked up in the replication owner
    /// (+0xB0's records by key, 0x18B0 bytes each) and its flag 0x20 (`rlwinm …,0x1a,0x1a` at 0x824FDF1C) handed to the
    /// entry's +0x14 vt+0x24 (0x824FDF30…0x824FDF40): the entity's presence +0x454. The racers' holders are
    /// [`super::Bot::present`].
    pub fn record_presence(&mut self) {
        for &(h, e) in &self.map {
            let Holder::Record(key) = h else { continue };
            let fed = self.records.binary_search_by_key(&key, |r| r.key).ok().and_then(|i| self.records.get(i));
            if let (Some(r), Some(p)) = (fed, self.present.get_mut(e)) {
                *p = r.flags & FLAG_FED != 0;
            }
        }
    }

    /// The writes since the last call, in their order.
    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    /// 0x82435B28: the rows emptied and `rows` appended.
    pub fn install_rows(&mut self, rows: &[Row]) {
        self.rows.clear();
        self.rows.extend_from_slice(rows);
    }

    /// 0x82500DA8: the rows resized to four (0x82504EA0 with config+0x14, filling with [`Row::ghost`]) and each copied
    /// into the entry the pool's storage names at its place (0x82500EC0…0x82500F58): the style (+0x30, +0x34), the
    /// character (+0x3C), the fade, its target and rate 0 (+0x44…+0x4C).
    pub fn copy_rows(&mut self) {
        self.rows.resize(ENTRIES, Row::ghost());
        for (slot, row) in self.pool.iter().zip(&self.rows) {
            let Some(e) = self.entries.get_mut(*slot) else { continue };
            (e.fade.fade, e.fade.target, e.fade.rate) = (0.0, 0.0, 0.0);
            (e.style, e.style_flag, e.character) = (row.style, row.style_flag, row.character);
        }
    }

    /// `Racers_SpawnEntities` 0x82503940: each free entry without an entity gets one (0x8250397C…0x825039B0), by its
    /// style ([`Template`]).
    pub fn spawn_entities(&mut self) {
        let ghost = ghost_gameobject();
        for &i in &self.pool[..self.pool_len] {
            let Some(e) = self.entries.get_mut(i) else { continue };
            if e.entity.is_none() {
                e.entity =
                    Some(if e.style == ghost { Template::Ghost } else { Template::Bot { character: e.character } });
                e.entity_serial = e.entity_serial.wrapping_add(1);
            }
        }
    }

    /// The style a holder of `racer_type` and `character` searches for (0x82501488…0x82501504): `ghost_gameobject`
    /// for the types 0 and 3 and above, the character's game object for 1 and 2.
    pub fn style_of(&self, racer_type: u32, character: u32) -> u32 {
        match racer_type {
            1 | 2 => self.game_objects.get(&character).copied().unwrap_or(0),
            _ => ghost_gameobject(),
        }
    }

    /// The pool search of `Racers_Activate` (0x82501538…0x825015D0): the first free entry of `style`, else the first
    /// whose style is not `ghost_gameobject` (`bne` at 0x825015B4; TU2 0x824CC114); 3.02 refuses one without its entity
    /// (TU2 0x824CC138…0x824CC144). The pool's place of the entry found.
    fn search(&self, style: u32) -> Option<usize> {
        let free = &self.pool[..self.pool_len];
        let ghost = ghost_gameobject();
        let at = free
            .iter()
            .position(|&i| self.entries.get(i).is_some_and(|e| e.style == style))
            .or_else(|| free.iter().position(|&i| self.entries.get(i).is_some_and(|e| e.style != ghost)))?;
        // PORT(choice): every build refuses an entry without its entity, as 3.02 does (TU2 0x824CC138…0x824CC144); the
        // disc's bind goes on and calls through the entry's +0x14 (0 from its constructor, 0x82503E58), loaded at
        // 0x82501670 and dereferenced at 0x82501678: a fault on the console.
        self.entries.get(free[at])?.entity.is_some().then_some(at)
    }

    /// The bind's part on the entry: erased from the pool (its order kept), into the map, its entity appended to the
    /// group "ghost". The entry.
    fn take(&mut self, at: usize, holder: Holder) -> usize {
        let entry = self.pool[at];
        self.pool.copy_within(at + 1..self.pool_len, at);
        self.pool_len -= 1;
        let place = self.map.partition_point(|(h, _)| *h < holder);
        self.map.insert(place, (holder, entry));
        self.group.push(entry);
        entry
    }

    /// The release's part: out of the map, its entity out of the group "ghost", appended to the pool. The entry.
    fn give_back(&mut self, holder: Holder) -> Option<usize> {
        let place = self.map.iter().position(|(h, _)| *h == holder)?;
        let (_, entry) = self.map.remove(place);
        if let Some(at) = self.group.iter().position(|&e| e == entry) {
            self.group.swap_remove(at);
        }
        if self.pool_len < ENTRIES {
            self.pool[self.pool_len] = entry;
            self.pool_len += 1;
        }
        Some(entry)
    }

    fn record_mut(&mut self, key: u32) -> Option<&mut NetRecord> {
        let i = self.records.binary_search_by_key(&key, |r| r.key).ok()?;
        self.records.get_mut(i)
    }

    /// `Racers_Activate` 0x82501438 for the racer of slot key `slot` of `racer_type` / `character`: the map's room
    /// (0x82502740), the pool search, the entry taken. Whether it bound.
    pub fn bind_racer(&mut self, slot: u32, racer_type: u32, character: u32) -> bool {
        if self.map.len() >= ENTRIES {
            return false;
        }
        let Some(at) = self.search(self.style_of(racer_type, character)) else { return false };
        self.take(at, Holder::Racer(slot));
        true
    }

    /// `Racers_Deactivate` 0x82501990 for the entry of the racer of slot key `slot` (the entity kept, 0x82D3D6B0 takes
    /// it out of the group "ghost").
    pub fn release_racer(&mut self, slot: u32) {
        if let Some(e) = self.give_back(Holder::Racer(slot)).and_then(|e| self.entries.get_mut(e)) {
            (e.fade.fade, e.fade.target, e.fade.rate) = (0.0, 0.0, 0.0);
        }
    }

    /// `Racers_Activate` 0x82501438 for the record `key`: the map's room, the pool search with the record's style, the
    /// entry taken (the map's insert 0x8253AD18), its counters reset (+0x40, +0x44, +0x50 0; target 1, rate 2/3:
    /// 0x82501608…0x8250163C), the record's bit 0x02 set and 0x100 / 0x200 cleared (0x82501644…0x8250166C); with its
    /// bit 0x01 the ring cleared (the interface's +0x10 with 1, 0x825018B8) and the held samples handed to it
    /// ([`Effect::Bound`]). Whether it bound.
    pub fn bind_record(&mut self, key: u32) -> bool {
        if self.map.len() >= ENTRIES {
            return false;
        }
        let Some(r) = self.records.iter().find(|r| r.key == key).copied() else { return false };
        let Some(at) = self.search(self.style_of(r.racer_type, r.character)) else { return false };
        let entry = self.take(at, Holder::Record(key));
        if let Some(e) = self.entries.get_mut(entry) {
            e.fade = RacerEntry { updates: 0, fade: 0.0, target: 1.0, rate: FADE_IN_RATE, ..e.fade };
            e.off_screen_s = 0.0;
            if r.flags & FLAG_STREAMED != 0 {
                e.ring.clear();
            }
        }
        if let Some(rec) = self.record_mut(key) {
            rec.flags = (rec.flags | FLAG_BOUND) & !(FLAG_EVICTING | FLAG_CANDIDATE);
        }
        self.effects.push(Effect::Bound { key, entry });
        true
    }

    /// `Racers_Deactivate` 0x82501990 for the record `key`: the entry back in the pool, its fade, target and rate 0
    /// (0x82501A6C…0x82501A80), the record's bits 0x02, 0x100 and 0x200 cleared (0x82501ACC…0x82501AE4), with bit 0x01
    /// the interface's +0x14 with 1 (0x82501B18); the entity kept.
    pub fn release_record(&mut self, key: u32) {
        if let Some(e) = self.give_back(Holder::Record(key)).and_then(|e| self.entries.get_mut(e)) {
            (e.fade.fade, e.fade.target, e.fade.rate) = (0.0, 0.0, 0.0);
        }
        if let Some(rec) = self.record_mut(key) {
            rec.flags &= !(FLAG_BOUND | FLAG_EVICTING | FLAG_CANDIDATE);
        }
    }

    /// 0x82502878 (the module's teardowns 0x824B6BB0 / 0x825029E8; `MsgGameReset`, which nothing posts): every bound
    /// entry released, in the map's order.
    pub fn release_all(&mut self) {
        while let Some(&(holder, _)) = self.map.first() {
            match holder {
                Holder::Record(key) => self.release_record(key),
                Holder::Racer(slot) => self.release_racer(slot),
            }
        }
    }

    /// 0x825029E8, the spawner's part of the ghost controller's shutdown (0x824B6CD8 at 0x824B6D04: a restart's and the
    /// level's end): +0xB8 cleared (the caller's [`super::BotRace::ready_gate`]), every bound entry released (0x82502878
    /// at 0x82502A04), then each entry of the pool's list (all four now, in its order) with an entity (0x825027D8):
    /// taken out of the group "ghost" (0x82D3D6B0) and destroyed by the game object manager (0x82D3D9F8: out of its
    /// lists +0x14, +0x24 and +0x04, then its destructor 0x82D45460 → 0x82D44668 and its allocator's free,
    /// 0x82D3DB40…0x82D3DB78), its name's service entry destroyed (0x8296B640 on the service 0x231533BF), its entity and
    /// eight services cleared (+0x00…+0x20, 0x82502A94…0x82502AB8) and its fade, target and rate 0 (+0x44…+0x4C). The
    /// game object's destructor detaches its components (0x82D44688 → 0x82D444A8, each one's vt+0x1C at 0x82D44560)
    /// and destroys them (vt+0x2C and the component pool's vt+8, 0x82D44788…0x82D447BC): the rewind playback's ring (the
    /// service +0x20, 0x82504F60) goes with it, so the next entity's starts empty, and so does its snow spray
    /// (`particles.md` §6.5). The style, the character, the count +0x40 and the seconds off screen +0x50 stay: the next
    /// `Racers_SpawnEntities` makes the entities again by the styles the entries then hold.
    pub fn teardown(&mut self) {
        self.release_all();
        for &i in &self.pool[..self.pool_len] {
            if let Some(e) = self.entries.get_mut(i) {
                e.entity = None;
                e.ring = GhostRing::default();
                (e.fade.fade, e.fade.target, e.fade.rate) = (0.0, 0.0, 0.0);
            }
        }
    }

    /// The `GMPY` handler 0x824BE230 for the record `key`'s sample: pushed into the ring of the entry it holds
    /// (0x82C65040: only a newer sample; the oldest goes when full); nothing for a record without one.
    pub fn push_pose(&mut self, key: u32, sample: PoseEntry) -> bool {
        let watcher = self.watch.is_some();
        let Some(e) = self.entry_of(Holder::Record(key)).and_then(|e| self.entries.get_mut(e)) else { return false };
        if !watcher {
            return e.ring.push(sample);
        }
        e.even_time(&sample).is_some_and(|time| e.ring.push(PoseEntry { time, ..sample }))
    }

    /// 0x824FDBE0: each record-held entry's ring at the session's clock (a notified player's record reads at it).
    pub fn set_ring_times(&mut self) {
        let (clock, watcher) = (self.clock, self.watch.is_some());
        for &(h, e) in &self.map {
            if let (Holder::Record(_), Some(entry)) = (h, self.entries.get_mut(e)) {
                if watcher {
                    entry.watch_step(clock);
                } else {
                    (entry.ring.time, entry.before) = (clock, clock);
                }
            }
        }
    }
}

/// A racer the choice may bind: one of the race's racers with its slot, without an entry and not removed, in its
/// records' order (the slots' keys: the owner appends a slot's records as `GhostManager_CreateGhostSlot` makes them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RacerCandidate {
    pub index: usize,
    /// Its slot's key ([`super::Bot::slot`]), the key its entry is held by.
    pub slot: u32,
    pub racer_type: u32,
    pub character: u32,
}

impl Spawner {
    /// `Racers_UpdateFade` 0x82501BA0 for the entries the records hold, in the map's order, on `dt_s`: the count +0x40,
    /// the fade (0x82501CF0…0x82501DE0, [`RacerEntry::update_flags`]), the release test at a target of 0 (the record's
    /// bit 0x10 or 0x08, or no 0x40: 0x82501E20…0x82501E6C), the screen test of the entity (0x82501EA8…0x82501F4C: in
    /// view → bit 0x04; out of view → +0x50 = 0 after a frame in view, else + `dt_s`, and bit 0x04 cleared), the
    /// fade-out (bit 0x08, or no 0x40 and a priority other than −1: 0x82501F50…0x82501FB8). The records released after
    /// the pass (0x82502274), in their order.
    pub fn fade_records(&mut self, dt_s: f32) {
        let mut leaving = Vec::new();
        for &(h, e) in &self.map {
            let Holder::Record(key) = h else { continue };
            let Some(i) = self.records.binary_search_by_key(&key, |r| r.key).ok() else { continue };
            let (Some(rec), Some(entry)) = (self.records.get_mut(i), self.entries.get_mut(e)) else { continue };
            let f = rec.flags;
            let held = f & FLAG_GMPY_HELD != 0;
            let leave = f & (FLAG_GONE | FLAG_REFUSED) != 0 || !held;
            let out = f & FLAG_REFUSED != 0 || (!held && rec.priority != -1);
            // the screen test reads the entity's position before the fade-out test writes the target
            let seen = match (self.view, entry.position()) {
                (Some(v), Some(p)) => v.sees(p, RACER_SPHERE_RADIUS),
                _ => false,
            };
            if entry.fade.update_flags(dt_s, out, leave) {
                leaving.push(key);
            }
            if seen {
                rec.flags |= FLAG_IN_VIEW;
            } else {
                entry.off_screen_s = if f & FLAG_IN_VIEW != 0 { 0.0 } else { entry.off_screen_s + dt_s };
                rec.flags &= !FLAG_IN_VIEW;
            }
        }
        for key in leaving {
            self.release_record(key);
        }
    }

    /// `FUN_824FDF60`, the stream masks: for each record with the bits 0x01 and 0x20, by its squared distance from the
    /// player — beyond [`FAR_D2`] a mask above 1 of a record no entry holds goes to 1 with its `GMPY` reset; beyond
    /// [`NEAR_D2`] such a record is a downgrade; nearer, a record with a mask of 1 or less an upgrade. Both lists sorted
    /// by priority (ascending, stable), the upgrades walked: below [`STREAMED_POSES`] masks of 3 the record goes to 3;
    /// at the cap, the last downgrade (the highest priority) gives its 3 to an upgrade of a higher priority (`ble` at
    /// 0x824FE2F0: an equal one waits). Command 4 with the pass's pairs when there are any and a session.
    pub fn update_masks(&mut self) {
        let mut pairs = Vec::new();
        let mut count = self
            .records
            .iter()
            .filter(|r| r.flags & (FLAG_STREAMED | FLAG_FED) == FLAG_STREAMED | FLAG_FED && r.mask > 1)
            .count();
        let (mut up, mut down) = (Vec::new(), Vec::new());
        let reference = self.reference;
        for r in self.records.iter_mut().filter(|r| r.flags & (FLAG_STREAMED | FLAG_FED) == FLAG_STREAMED | FLAG_FED) {
            let d2 = r.position.distance_squared(reference);
            let bound = r.flags & FLAG_BOUND != 0;
            if d2 > FAR_D2 {
                if r.mask > 1 && !bound {
                    r.mask = 1;
                    pairs.push((r.sender, 1));
                    self.effects.push(Effect::Mask { key: r.key, mask: 1 });
                    self.effects.push(Effect::ResetGmpy { key: r.key });
                    r.flags &= !(FLAG_FED | FLAG_GMPY_HELD);
                    count = count.saturating_sub(1);
                }
            } else if d2 > NEAR_D2 {
                if r.mask > 1 && !bound {
                    down.push((r.key, r.priority));
                }
            } else if r.mask <= 1 {
                up.push((r.key, r.priority));
            }
        }
        up.sort_by_key(|&(_, p)| p);
        down.sort_by_key(|&(_, p)| p);
        for &(key, priority) in &up {
            if count < STREAMED_POSES {
                self.set_mask(key, 3, &mut pairs);
                count += 1;
                continue;
            }
            let Some(&(last, last_priority)) = down.last() else { break };
            if priority <= last_priority {
                continue;
            }
            self.set_mask(last, 1, &mut pairs);
            self.effects.push(Effect::ResetGmpy { key: last });
            if let Some(r) = self.record_mut(last) {
                r.flags &= !(FLAG_FED | FLAG_GMPY_HELD);
            }
            self.set_mask(key, 3, &mut pairs);
            down.pop();
        }
        if !pairs.is_empty() && self.session {
            self.effects.push(Effect::Streams(pairs));
        }
    }

    fn set_mask(&mut self, key: u32, mask: u32, pairs: &mut Vec<(u32, u32)>) {
        if let Some(r) = self.record_mut(key) {
            r.mask = mask;
            pairs.push((r.sender, mask));
            self.effects.push(Effect::Mask { key, mask });
        }
    }

    /// 0x824FDA48 (3.02's TU2 0x824C8570): outside a heat, each record with the bits 0x01 and 0x20, without 0x10 and
    /// 0x02, beyond [`DROP_D2`] from the player is silent ([`Effect::Silent`]).
    pub fn far_drop(&mut self) {
        if self.head_to_head {
            return;
        }
        let reference = self.reference;
        for r in &self.records {
            let f = r.flags;
            let candidate =
                f & (FLAG_STREAMED | FLAG_FED) == FLAG_STREAMED | FLAG_FED && f & (FLAG_GONE | FLAG_BOUND) == 0;
            if candidate && r.position.distance_squared(reference) > DROP_D2 {
                self.effects.push(Effect::Silent { key: r.key });
            }
        }
    }
}

impl Spawner {
    /// The record object's +0x10 for `key` (0x825392E8 → the `GMPY` handler → the entry's +0x20 slot +0x10): the ring of
    /// the entry the record holds emptied.
    pub fn clear_ring(&mut self, key: u32) {
        if let Some(e) = self.entry_of(Holder::Record(key)).and_then(|e| self.entries.get_mut(e)) {
            e.ring.clear();
        }
    }

    /// 0x825022D0, the choice, with `racers` the race's racers that may bind (every one priority −1: the start-slot
    /// flag, 0x824B712C). Phase 2 marks the bound records it may evict (bits 0x100 / 0x200 cleared first): off screen
    /// for more than [`EVICT_OFF_SCREEN_S`] without bit 0x04, or faded out, a priority other than −1 and more than
    /// [`EVICT_AFTER`] updates (0x825023B4…0x82502470). Phase 3 lists the candidates (bit 0x200 cleared first) in the
    /// records' order — the notified ones (small keys), then the racers (`GC+0x1E0` + 0x40000000) — while there is room:
    /// a record neither refused nor bound and either fed and not gone with its `GMPY` window held, or of priority −1; the
    /// view test (0x829E97E8 on +0x1850 with 1 m) sets or clears bit 0x04; one in view or of priority −1 is listed with
    /// bit 0x200. They are sorted by priority (stable). Phase 4 walks them from the first: past the fourth, or bound, it
    /// ends; a failed bind with no eviction left ends; else the last eviction is released, the bind tried again
    /// (its result not read) and the next candidate taken (0x8250268C…0x825027B8). The racers that bound (their
    /// indices), each holding its entry by its slot's key (`Holder::Racer`).
    pub fn choose(&mut self, racers: &[RacerCandidate]) -> Vec<usize> {
        let mut evict = Vec::with_capacity(ENTRIES);
        for &(h, e) in &self.map {
            let Holder::Record(key) = h else { continue };
            let Some(i) = self.records.binary_search_by_key(&key, |r| r.key).ok() else { continue };
            let (Some(rec), Some(entry)) = (self.records.get_mut(i), self.entries.get(e)) else { continue };
            rec.flags &= !(FLAG_EVICTING | FLAG_CANDIDATE);
            let off = rec.flags & FLAG_IN_VIEW == 0 && entry.off_screen_s > EVICT_OFF_SCREEN_S;
            let faded = (-FADE_ZERO..=FADE_ZERO).contains(&entry.fade.fade);
            if (off || faded) && rec.priority != -1 && entry.fade.updates > EVICT_AFTER {
                evict.push(key);
                rec.flags |= FLAG_EVICTING;
            }
        }
        let mut candidates: Vec<(Candidate, i32)> = Vec::with_capacity(CANDIDATES);
        let view = self.view;
        for r in &mut self.records {
            r.flags &= !FLAG_CANDIDATE;
            let f = r.flags;
            let fed = f & FLAG_GONE == 0 && f & FLAG_GMPY_HELD != 0;
            if f & (FLAG_REFUSED | FLAG_BOUND) != 0 || !(fed || r.priority == -1) {
                continue;
            }
            let seen = view.is_some_and(|v| v.sees(r.position, RACER_SPHERE_RADIUS));
            if seen {
                r.flags |= FLAG_IN_VIEW;
            } else {
                r.flags &= !FLAG_IN_VIEW;
            }
            if candidates.len() < CANDIDATES && (seen || r.priority == -1) {
                candidates.push((Candidate::Record(r.key), r.priority));
                r.flags |= FLAG_CANDIDATE;
            }
        }
        for c in racers {
            if candidates.len() < CANDIDATES {
                candidates.push((Candidate::Racer(c.index), -1));
            }
        }
        // the sort's float keys (0x825026A0 `fcfid` of the priority): every priority is a small integer, exact
        candidates.sort_by_key(|&(_, p)| p);
        let mut bound = Vec::new();
        for &(c, _) in candidates.iter().take(ENTRIES) {
            let mut bind = |s: &mut Self| match c {
                Candidate::Record(key) => s.bind_record(key),
                Candidate::Racer(index) => {
                    let r = racers.iter().find(|r| r.index == index);
                    let ok = r.is_some_and(|r| s.bind_racer(r.slot, r.racer_type, r.character));
                    if ok {
                        bound.push(index);
                    }
                    ok
                }
            };
            if bind(self) {
                break;
            }
            let Some(key) = evict.pop() else { break };
            self.release_record(key);
            bind(self);
        }
        bound
    }
}

#[cfg(test)]
mod tests;
