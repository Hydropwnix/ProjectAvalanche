use glam::Vec3;
use ssx_assets::ghosts::GhostPose;
use ssx_assets::ghosts::playback::{GhostRing, PoseEntry};

use super::racers::{FADE_IN_RATE, RACER_SPHERE_RADIUS, RacerEntry, RacersView};

pub const ENTRIES: usize = 4;
pub const CANDIDATES: usize = 8;
pub const STREAMED_POSES: usize = 8;
pub const DROP_D2: f32 = 50625.0;
pub const FAR_D2: f32 = 28900.0;
pub const NEAR_D2: f32 = 10000.0;
pub const EVICT_AFTER: u32 = 30;
pub const EVICT_OFF_SCREEN_S: f32 = 2.0;
const FADE_ZERO: f32 = f32::from_bits(0x3400_0000);

pub const FLAG_STREAMED: u64 = 0x01;
pub const FLAG_BOUND: u64 = 0x02;
pub const FLAG_IN_VIEW: u64 = 0x04;
pub const FLAG_REFUSED: u64 = 0x08;
pub const FLAG_GONE: u64 = 0x10;
pub const FLAG_FED: u64 = 0x20;
pub const FLAG_GMPY_HELD: u64 = 0x40;
pub const FLAG_EVICTING: u64 = 0x100;
pub const FLAG_CANDIDATE: u64 = 0x200;
pub const SPAWNER_FLAGS: u64 = FLAG_BOUND | FLAG_IN_VIEW | FLAG_EVICTING | FLAG_CANDIDATE;

pub const NOTIFIED_PRIORITY: i32 = 1;
pub const NOTIFIED_RACER_TYPE: u32 = 2;
pub const NOTIFIED_KIND: u32 = 2;

pub const fn ghost_gameobject() -> u32 {
    ssx_formats::attrib::fnv1(b"ghost_gameobject")
}

pub const fn no_style() -> u32 {
    ssx_formats::attrib::fnv1(b"")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub style: u32,
    pub style_flag: u32,
    pub unk_08: u32,
    pub character: u32,
}

impl Row {
    pub const fn ghost() -> Self {
        Self { style: ghost_gameobject(), style_flag: 0, unk_08: 0, character: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Template {
    Ghost,
    Bot { character: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NetRecord {
    pub key: u32,
    pub sender: u32,
    pub flags: u64,
    pub priority: i32,
    pub racer_type: u32,
    pub kind: u32,
    pub character: u32,
    pub position: Vec3,
    pub mask: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Holder {
    Record(u32),
    Racer(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Mask { key: u32, mask: u32 },
    ResetGmpy { key: u32 },
    Streams(Vec<(u32, u32)>),
    Silent { key: u32 },
    Bound { key: u32, entry: usize },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub style: u32,
    pub style_flag: u32,
    pub character: u32,
    pub entity: Option<Template>,
    pub entity_serial: u32,
    pub fade: RacerEntry,
    pub off_screen_s: f32,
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

/// The most a sample's time is moved: a little over the sender's step, whose place it holds, not its frame's.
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

    pub fn pose(&self) -> Option<GhostPose> {
        self.ring.pose_at(self.ring.time)
    }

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

#[derive(Clone, Debug, PartialEq)]
pub struct Spawner {
    pub watch: Option<Watch>,
    pub entries: Vec<Entry>,
    map: Vec<(Holder, usize)>,
    pool: [usize; ENTRIES],
    pool_len: usize,
    pub rows: Vec<Row>,
    pub game_objects: std::collections::BTreeMap<u32, u32>,
    pub records: Vec<NetRecord>,
    pub view: Option<RacersView>,
    pub reference: Vec3,
    pub clock: f32,
    pub head_to_head: bool,
    pub session: bool,
    pub roster_taken: (u64, u64),
    effects: Vec<Effect>,
    group: Vec<usize>,
    present: [bool; ENTRIES],
}

impl Default for Spawner {
    fn default() -> Self {
        Self::new()
    }
}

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

    pub fn free(&self) -> &[usize] {
        &self.pool[..self.pool_len]
    }

    pub fn bound(&self) -> impl Iterator<Item = (Holder, usize)> + '_ {
        self.map.iter().copied()
    }

    pub fn entry_of(&self, holder: Holder) -> Option<usize> {
        self.map.iter().find(|(h, _)| *h == holder).map(|&(_, e)| e)
    }

    pub fn holder_of(&self, entry: usize) -> Option<Holder> {
        self.map.iter().find(|&&(_, e)| e == entry).map(|&(h, _)| h)
    }

    pub fn group(&self) -> &[usize] {
        &self.group
    }

    pub fn present(&self, entry: usize) -> bool {
        self.present.get(entry).copied().unwrap_or(false)
    }

    pub fn record(&self, key: u32) -> Option<&NetRecord> {
        let i = self.records.binary_search_by_key(&key, |r| r.key).ok()?;
        self.records.get(i)
    }

    pub fn record_presence(&mut self) {
        for &(h, e) in &self.map {
            let Holder::Record(key) = h else { continue };
            let fed = self.records.binary_search_by_key(&key, |r| r.key).ok().and_then(|i| self.records.get(i));
            if let (Some(r), Some(p)) = (fed, self.present.get_mut(e)) {
                *p = r.flags & FLAG_FED != 0;
            }
        }
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    pub fn install_rows(&mut self, rows: &[Row]) {
        self.rows.clear();
        self.rows.extend_from_slice(rows);
    }

    pub fn copy_rows(&mut self) {
        self.rows.resize(ENTRIES, Row::ghost());
        for (slot, row) in self.pool.iter().zip(&self.rows) {
            let Some(e) = self.entries.get_mut(*slot) else { continue };
            (e.fade.fade, e.fade.target, e.fade.rate) = (0.0, 0.0, 0.0);
            (e.style, e.style_flag, e.character) = (row.style, row.style_flag, row.character);
        }
    }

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

    pub fn style_of(&self, racer_type: u32, character: u32) -> u32 {
        match racer_type {
            1 | 2 => self.game_objects.get(&character).copied().unwrap_or(0),
            _ => ghost_gameobject(),
        }
    }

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

    fn take(&mut self, at: usize, holder: Holder) -> usize {
        let entry = self.pool[at];
        self.pool.copy_within(at + 1..self.pool_len, at);
        self.pool_len -= 1;
        let place = self.map.partition_point(|(h, _)| *h < holder);
        self.map.insert(place, (holder, entry));
        self.group.push(entry);
        entry
    }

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

    pub fn bind_racer(&mut self, slot: u32, racer_type: u32, character: u32) -> bool {
        if self.map.len() >= ENTRIES {
            return false;
        }
        let Some(at) = self.search(self.style_of(racer_type, character)) else { return false };
        self.take(at, Holder::Racer(slot));
        true
    }

    pub fn release_racer(&mut self, slot: u32) {
        if let Some(e) = self.give_back(Holder::Racer(slot)).and_then(|e| self.entries.get_mut(e)) {
            (e.fade.fade, e.fade.target, e.fade.rate) = (0.0, 0.0, 0.0);
        }
    }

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

    pub fn release_record(&mut self, key: u32) {
        if let Some(e) = self.give_back(Holder::Record(key)).and_then(|e| self.entries.get_mut(e)) {
            (e.fade.fade, e.fade.target, e.fade.rate) = (0.0, 0.0, 0.0);
        }
        if let Some(rec) = self.record_mut(key) {
            rec.flags &= !(FLAG_BOUND | FLAG_EVICTING | FLAG_CANDIDATE);
        }
    }

    pub fn release_all(&mut self) {
        while let Some(&(holder, _)) = self.map.first() {
            match holder {
                Holder::Record(key) => self.release_record(key),
                Holder::Racer(slot) => self.release_racer(slot),
            }
        }
    }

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

    pub fn push_pose(&mut self, key: u32, sample: PoseEntry) -> bool {
        let watcher = self.watch.is_some();
        let Some(e) = self.entry_of(Holder::Record(key)).and_then(|e| self.entries.get_mut(e)) else { return false };
        if !watcher {
            return e.ring.push(sample);
        }
        e.even_time(&sample).is_some_and(|time| e.ring.push(PoseEntry { time, ..sample }))
    }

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RacerCandidate {
    pub index: usize,
    pub slot: u32,
    pub racer_type: u32,
    pub character: u32,
}

impl Spawner {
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
    pub fn clear_ring(&mut self, key: u32) {
        if let Some(e) = self.entry_of(Holder::Record(key)).and_then(|e| self.entries.get_mut(e)) {
            e.ring.clear();
        }
    }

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
