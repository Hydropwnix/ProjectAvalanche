//! BigWorld's side of the level's `GhostSpawner` (`ssx_physics::session::bots::spawner`): the replication owner's
//! records handed to it before the ride's steps ([`BigWorld::spawner_sync`]) with the `GMPY` samples its entries'
//! rings take, and its writes taken back after them ([`BigWorld::spawner_apply`]): the stream masks and their command 4,
//! the `GMPY` resets, the far drop's silence, an entry's held samples at its bind and the spawner's flags.
// Docs/architecture/ridernet.md §6.4

use ssx_assets::ghosts::GhostPose;
use ssx_assets::ghosts::playback::PoseEntry;
use ssx_physics::Vec3;
use ssx_physics::session::bots::spawner::{
    Effect, NOTIFIED_KIND, NOTIFIED_PRIORITY, NOTIFIED_RACER_TYPE, NetRecord, SPAWNER_FLAGS, Spawner,
};

use super::records::{self, Ask, Tag};
use super::{BigWorld, Online};

/// A `GMPY` sample as its entry's ring takes it: the pose block unpacked at its time (the handler 0x824BE230 → the
/// entry's +0x20 slot +8 → 0x82C65040); `None` for a payload that is no pose block.
fn pose_entry(time: f32, payload: &[u8]) -> Option<PoseEntry> {
    let block = records::pose_block(payload)?;
    Some(PoseEntry { time, pose: GhostPose::of(&block) })
}

impl BigWorld {
    /// Before the ride's steps: the owner's records with the bit 0x01 (the notified players') into `sp` (+0x1880 /
    /// +0x1884 / +0x1888 as the notification made them: 1, 2, 2), the session's clock and head-to-head byte, the
    /// entries' rings cleared for the owner's `GMPY` resets and pushed with the samples taken since. A new controller's
    /// records are a new level's: every entry is released first (the teardown 0x825029E8 → 0x82502878).
    pub fn spawner_sync(&mut self, sp: &mut Spawner) {
        if self.spawner_controller.replace(self.controller) != Some(self.controller) {
            sp.release_all();
        }
        self.synced = true;
        for key in self.owner.take_gmpy_resets() {
            sp.clear_ring(key);
        }
        let pinned = sp.watch.and_then(|w| w.record);
        sp.records = (self.owner.records().iter())
            .filter(|r| r.flags & records::FLAG_STREAMED != 0)
            .map(|r| NetRecord {
                key: r.key,
                sender: r.sender,
                flags: r.flags,
                priority: if pinned == Some(r.key) { -1 } else { NOTIFIED_PRIORITY },
                racer_type: NOTIFIED_RACER_TYPE,
                kind: NOTIFIED_KIND,
                character: r.word,
                position: Vec3::from_array(r.position),
                mask: r.mask,
            })
            .collect();
        // a bound record is kept (bit 0x02) until its entry is released; one the owner no longer has holds nothing
        let held: Vec<u32> = (sp.bound())
            .filter_map(|(h, _)| match h {
                ssx_physics::session::bots::spawner::Holder::Record(k) => Some(k),
                ssx_physics::session::bots::spawner::Holder::Racer(_) => None,
            })
            .filter(|k| sp.records.binary_search_by_key(k, |r| r.key).is_err())
            .collect();
        for key in held {
            sp.release_record(key);
        }
        let now = self.tick();
        sp.clock = self.session().map_or(0.0, |s| s.clock(now));
        sp.head_to_head = self.session().is_some_and(|s| s.head_to_head);
        sp.session = self.session().is_some();
        for t in self.poses.drain(..) {
            if let Some(entry) = pose_entry(t.time, &t.payload) {
                sp.push_pose(t.key, entry);
            }
        }
    }

    /// After the ride's steps: the spawner's writes in their order — a mask stored, a `GMPY` store reset, command 4
    /// with a pass's pairs, a far record's silence (its asks sent as the owner pass's are), an entry bound with the
    /// record's held `GMPY` samples (0x82539458) — then its bits of each record back into the owner.
    pub fn spawner_apply(&mut self, online: &mut dyn Online, sp: &mut Spawner) {
        let friends = self.session().map(|s| s.friends.clone()).unwrap_or_default();
        let wanted = |user: u64| friends.binary_search_by_key(&user, |&(u, _)| u).is_ok();
        let mut asks = Vec::new();
        let mut streams: Vec<Vec<records::StreamPair>> = Vec::new();
        for effect in sp.take_effects() {
            match effect {
                Effect::Mask { key, mask } => {
                    self.owner.set_mask(key, mask);
                }
                Effect::ResetGmpy { key } => self.owner.reset_gmpy_of(key),
                Effect::Streams(pairs) => {
                    streams
                        .push(pairs.into_iter().map(|(player, mask)| records::StreamPair { player, mask }).collect());
                }
                Effect::Silent { key } => self.owner.far_silent(key, &wanted, &mut asks),
                Effect::Bound { key, .. } => {
                    let held: Vec<PoseEntry> = (self.owner.record(key))
                        .and_then(|r| r.store(Tag::Gmpy))
                        .map(|s| s.samples().filter_map(|(t, p)| pose_entry(t, p)).collect())
                        .unwrap_or_default();
                    for entry in held {
                        sp.push_pose(key, entry);
                    }
                }
            }
        }
        for r in &sp.records {
            self.owner.set_spawner_flags(r.key, r.flags, SPAWNER_FLAGS);
        }
        let Some(session) = self.session_mut() else { return };
        for pairs in streams {
            session.update_streams(online, &pairs);
        }
        for ask in asks {
            match ask {
                Ask::Stream(player) => session.update_streams(online, &[records::StreamPair { player, mask: 1 }]),
                Ask::Refuse(player) => session.reject(online, player),
            }
        }
    }
}

impl super::super::LiveEvents {
    /// The manager's roster rows installed (0x82435B28 from 0x82425868) and copied (0x82500DA8 at 0x8242F33C) into the
    /// level's spawner as often as the manager did since the spawner last took them: the manager writes the spawner as
    /// it runs, so the spawner takes them before any of its own work reads the entries' styles (each frame before the
    /// steps, and before a level start's `Racers_SpawnEntities`, [`Self::level_start_poll`]).
    pub fn spawner_roster(&mut self, sp: &mut Spawner) {
        if sp.roster_taken.0 != self.roster_installs {
            let rows: Vec<ssx_physics::session::bots::spawner::Row> = (self.roster_rows.iter())
                .map(|r| ssx_physics::session::bots::spawner::Row {
                    style: r.game_object,
                    style_flag: r.unk_04,
                    unk_08: r.unk_08,
                    character: r.character,
                })
                .collect();
            sp.install_rows(&rows);
            sp.roster_taken.0 = self.roster_installs;
        }
        while sp.roster_taken.1 < self.roster_copies {
            sp.copy_rows();
            sp.roster_taken.1 += 1;
        }
    }

    /// Slot +0x30 0x82420D18 at a level start's poll (`GameMode_StartDrop` 0x8239A550 calls it at 0x8239A640…0x8239A648
    /// in each step of `FSGameSimulationBE_Step`'s level-start branch, until it answers): while +0x3F8 is set
    /// (0x82420D30) the racers' entities are made (`Racers_SpawnEntities` 0x82503940 at 0x82420D70 on the spawner that
    /// [+0x2F8] vt+4 with 0x82438548 gives), every free entry without one getting one by its style, as the roster left
    /// them ([`Self::spawner_roster`]); then +0x3F8 is the answer (0x82420D78). `sp`: the level's spawner, none
    /// without one.
    pub fn level_start_poll(&mut self, sp: Option<&mut Spawner>) -> bool {
        if self.spawn_ready()
            && let Some(sp) = sp
        {
            self.spawner_roster(sp);
            sp.spawn_entities();
        }
        self.spawn_ready()
    }
}

impl crate::game::GameUi {
    /// The level's spawner before the ride's steps: the live event manager's roster ([`LiveEvents::spawner_roster`]),
    /// then BigWorld's records and samples ([`BigWorld::spawner_sync`]).
    ///
    /// [`LiveEvents::spawner_roster`]: super::super::LiveEvents::spawner_roster
    pub fn bigworld_spawner_sync(&mut self, sp: &mut Spawner) {
        let w = &self.live_events.watch;
        sp.watch = w
            .reference
            .filter(|_| w.on)
            .map(|at| ssx_physics::session::bots::spawner::Watch { reference: Vec3::from_array(at), record: w.rider });
        self.live_events.spawner_roster(sp);
        self.live_events.bigworld.spawner_sync(sp);
    }

    /// The level's spawner after the ride's steps ([`BigWorld::spawner_apply`]).
    pub fn bigworld_spawner_apply(&mut self, sp: &mut Spawner) {
        let online = self.ridernet.get().online();
        self.live_events.bigworld.spawner_apply(online, sp);
    }
}
