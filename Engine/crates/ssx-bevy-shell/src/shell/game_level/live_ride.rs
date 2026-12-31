//! A Global Event ride's side of the live event manager's messages (`ssx_ui::game::liveevents::Message::reaches_ride`,
//! round rngeride1): the player's game-state values, the leader's ghost as a racer, the run's ghost for the event's
//! upload, and a restart's level start, which in game mode 3 waits for the manager as the first start does.
// Docs/architecture/ridernet-gameevents.md §5

use bevy::prelude::{info, warn};
use ssx_assets::ghosts::GhostReplay;
use ssx_physics::session::bots::leader_ghost_request;
use ssx_physics::session::player_state_value;
use ssx_ridernet_proto::locker::ContentId;
use ssx_ui::game::GameUi;
use ssx_ui::game::liveevents::Message;

use super::{GhostDue, LevelGame};
use crate::shell::game_mode::GameUiRes;
use ssx_bevy_world::ride::Ride;

/// The leader's ghost from the start answer's request to its racer: 0x82422970 queues the request with the ghost
/// controller (0x824B5740 at 0x82422BA8), whose ghost cache finds it in its storage or fetches it (`GhostCache_Update`
/// 0x8253FB78: state 1 `FUN_8253DF38` on the key {type, id}, the miss 0x8253F9C0 → `getContentInfo` and the bytes),
/// makes its slot (`GhostManager_CreateGhostSlot`, the racer: 0x82503A00 at 0x824B72C4) and calls the delegate
/// 0x8241C6E0 at its end (state 4, whether a ghost came or not), which sends the timing ping.
#[derive(Default)]
pub(super) struct LeaderGhost {
    /// The request waiting for the shell's fetch: the content id and the leader's name.
    due: Option<(ContentId, String)>,
    /// What the shell's fetch gave (`None`: no ghost), for the level's next frame.
    loaded: Option<Option<GhostReplay>>,
}

impl LevelGame {
    /// Each frame, before the level is up too: the manager's messages for the ride since the last frame, in their
    /// order; the leader's ghost the shell fetched; a restart's level start once the manager lets the ride spawn.
    pub(super) fn live_ride_frame(&mut self, ride: &mut Ride, ui: &mut GameUi) {
        // 3.02's TU2 0x82400B70: the local player's `BLN_IsNisReadyLoop` (game state 0x75), which the heat's join waits
        // for (TU2 0x824018A0)
        ui.live_events.nis_ready_loop =
            ride.state.start.as_ref().and_then(|l| l.intro.as_ref()).is_some_and(|i| i.in_ready_loop());
        bigworld_rider(ride, ui);
        for message in ui.take_live_ride() {
            match message {
                Message::PlayerStateValue { index, value } => player_value(ride, index, value),
                Message::LeaderGhost { ghost, name } => self.leader_ghost_asked(ride, ui, ghost, name),
                Message::UploadGhost { score, name } => {
                    // 0x824291F0 → 0x824B5900 with the bit 2 (0x824292E0): a ghost task of its own, whose recording
                    // the recorder's halt deflates (0x82540F50) for the manager's upload
                    info!("level: the Global Event's upload takes the run's ghost (score {score})");
                    let live = Some(name);
                    let due =
                        GhostDue { drop: self.launch.drop, score, keep: false, upload: false, live, new_slot: false };
                    self.ghost_due.push(due);
                }
                // 3.02's heat: the physics manager's pad hold (0x1F9AD76C) and its release at the countdown's end
                // (0x4669B0A4), both delivered at once (`ssx_physics::session::Session::heat_hold`)
                Message::HeatHold => {
                    info!("level: the heat's pad hold (0x1F9AD76C)");
                    ride.session.hold_for_heat();
                }
                Message::HeatRelease => {
                    info!("level: the heat's countdown ended: the pads go (0x4669B0A4)");
                    ride.session.release_heat_hold();
                }
                // TU2 0x823F95C8: the ready members' keys {BLID, UID} to the GhostController's sets and the BigWorld
                // session's uid set (TU2 0x8247FBE0, 0x82480220, 0x8247EF48)
                Message::HeatGhosts(members) => {
                    info!("level: the heat's {} ready rider(s) to the BigWorld session", members.len());
                    ui.bigworld_heat_round(&members);
                }
                _ => {}
            }
        }
        if let Some(replay) = self.leader_ghost.loaded.take() {
            self.leader_ghost_raced(ride, ui, replay);
        }
        // slot +0x30's poll, whose `Racers_SpawnEntities` (0x82420D70) makes the entities the restart's teardown
        // destroyed again, by the styles slot +0x2C's roster copy (0x8242F33C) left the entries
        if self.live_start_due && ui.live_level_start(ride.session.bots.as_mut().and_then(|b| b.spawner.as_mut())) {
            self.live_start_due = false;
            ui.live_level_started();
            super::frame::restart_started(ride, ui);
        }
    }

    /// `LeaderGhost`: the request queued (0x824B5740). A ghost the storage holds since the ghosts module's load races
    /// at once (state 1, `BotRace::storage`; a restart's reload released it); another is fetched by the shell
    /// ([`Self::leader_ghost_fetch_due`]).
    pub(super) fn leader_ghost_asked(&mut self, ride: &mut Ride, ui: &mut GameUi, ghost: ContentId, name: String) {
        let request = leader_ghost_request(ghost.get(), String::new());
        let stored = ride.session.bots.as_ref().and_then(|race| race.storage.find(&request)).cloned();
        if let Some(replay) = stored {
            info!("level: the Global Event's leader's ghost {} is in the ghost cache's storage", ghost.get());
            let replay = Some(replay);
            self.leader_ghost.due = Some((ghost, name));
            self.leader_ghost_raced(ride, ui, replay);
            return;
        }
        info!("level: the Global Event's leader's ghost {} is fetched", ghost.get());
        self.leader_ghost.due = Some((ghost, name));
    }

    /// The fetch ended: the leader's racer on what it gave (a slot appended), then the delegate's ping.
    fn leader_ghost_raced(&mut self, ride: &mut Ride, ui: &mut GameUi, replay: Option<GhostReplay>) {
        let Some((ghost, name)) = self.leader_ghost.due.take() else { return };
        match (replay, ride.session.bots.as_mut()) {
            (Some(replay), Some(race)) => {
                let request = leader_ghost_request(ghost.get(), name);
                match race.add_leader_ghost(request, replay) {
                    Ok(()) => info!("level: the Global Event's leader's ghost {} races", ghost.get()),
                    Err(e) => warn!("level: the Global Event's leader's ghost {} has no racer: {e:#}", ghost.get()),
                }
                // the slot's choice (0x82503A00) wrote the records it bound or evicted (record+0x1878) and their
                // stores as it ran: the owner takes them now, not after the next steps
                if let Some(sp) = race.spawner.as_mut() {
                    ui.bigworld_spawner_apply(sp);
                }
            }
            (Some(_), None) => {
                warn!("level: the ride has no race: the Global Event's leader's ghost {} has no racer", ghost.get());
            }
            (None, _) => info!("level: the Global Event's leader's ghost {} did not load: no racer", ghost.get()),
        }
        // (a watcher's ghost, `watch`: no start waits for it, so no ping follows it)
        if ui.live_events.watch.on {
            return;
        }
        ui.live_leader_ghost_loaded();
    }

    /// The leader's ghost the shell is to fetch: the drop and the content id.
    pub fn leader_ghost_fetch_due(&self) -> Option<(u32, i32)> {
        let due = self.leader_ghost.due.as_ref().filter(|_| self.leader_ghost.loaded.is_none());
        due.map(|(ghost, _)| (self.launch.drop, ghost.get()))
    }

    /// The shell fetched the leader's ghost ([`Self::leader_ghost_fetch_due`]): `None` gave no ghost.
    pub fn leader_ghost_fetched(&mut self, replay: Option<GhostReplay>) {
        if self.leader_ghost.due.is_some() {
            self.leader_ghost.loaded = Some(replay);
        }
    }

    /// The restart's switch out of `FSGameSimulationBE` and back reloads the ghosts module: the storage released, the
    /// leader's slot with it (`BotRace::ghosts_module_reloaded`); the next start answer asks for the leader's ghost
    /// again. The module's load empties `HUD_GhostList` ([`ghost_list_emptied`]).
    pub(super) fn ghosts_module_reloaded(ride: &mut Ride, ui: &mut GameUi) {
        if ride.session.bots.as_mut().is_some_and(|b| b.ghosts_module_reloaded()) {
            info!("level: the restart shuts the ghosts down: the leader's racer goes");
        }
        ghost_list_emptied(ui);
    }
}

/// The FMGhost module's load (0x824B93B8, at a level's start and a restart's): 0x8253BB30 at 0x824B9458 empties UI
/// value 0xFB `HUD_GhostList` (`Docs/research/ridernet/r04a-ghost-controller.md` §1.2), which `HUD_GhostList`
/// 0x8253C7C8 fills again only once the race start sets +0x1E8 (`GhostLatches::hud_list`).
pub(super) fn ghost_list_emptied(ui: &mut GameUi) {
    let id = ssx_ui::game::values::id::GHOST_LIST;
    ui.values.set(id, ssx_ui::game::values::UiValue::Markers(Vec::new()));
}

/// `PlayerStateValue`: the local player's value written with its setter (`Session::write_player_value`).
fn player_value(ride: &mut Ride, index: u32, value: u32) {
    match player_state_value(index, value) {
        Some((id, v)) if ride.session.write_player_value(id, v) => {
            info!("level: the live event manager writes the player's game-state value {id:#x} ({v:?})");
        }
        _ => {
            warn!("level: the live event manager's game-state value {index:#x} ({value}) reaches no value of the ride")
        }
    }
}

/// The level's side of BigWorld's session each frame while it has one: the local rider for its next packet (the
/// provider's position slot 0x824B5630, the player's trajectory point as `FUN_824B5380` reads it; its records 0x824B63B0:
/// `POSI` the same point as `GhostChannelPosi_Record` 0x824BE4C8 writes it, `GMPY` the rewind node's block as
/// `GhostChannelGmpy_Record` 0x824BE428 hands it, 0xF0 bytes) and the ghost manager's last write of the enable byte
/// (`ssx_ui::game::liveevents::bigworld::BigWorld::enable`): 1 while the race's ghost list runs (written by
/// `GhostManager_OnRaceStart` 0x824B62EC, which sets it; the update writes nothing then), else the ready-loop latch
/// (the update's write 0x824B6274…0x824B6294, and the 0 of `GhostManager_StopRecording` / `GhostManager_OnRestart`,
/// which clear the latch with it).
fn bigworld_rider(ride: &Ride, ui: &mut GameUi) {
    if ui.live_events.bigworld.session().is_none() {
        return;
    }
    // PORT(choice): a watcher (`ssx_ui::game::liveevents::watch`) tells the service where it looks from and sends no
    // stream; the console's game has no spectator.
    let watch = &ui.live_events.watch;
    if watch.on {
        let position = watch.reference.unwrap_or(ride.state.traj.to_array());
        let local = ssx_ui::game::liveevents::bigworld::Local { position, posi: Vec::new(), gmpy: Vec::new() };
        ui.bigworld_rider(Some(local), Some(false));
        return;
    }
    let p = ride.state.traj.to_array();
    let posi = ssx_ui::game::liveevents::bigworld::records::posi_payload(p).to_vec();
    // PORT(choice): while the rewind node's block is unknown to the port (none packed since the node was built, or
    // the rider's graph lacked a joint the block reads, `GhostRecorder::node_block`) the `GMPY` record goes empty, as
    // the getter 0x824B6420 sends one without a record object; the console's node always held 0xF0 bytes.
    let gmpy = ride.session.recorder.node_block().map(|b| b.to_bytes().to_vec()).unwrap_or_default();
    let latches = &ride.session.ghost_manager;
    let enable = latches.hud_list || latches.ready_latch;
    ui.bigworld_rider(Some(ssx_ui::game::liveevents::bigworld::Local { position: p, posi, gmpy }), Some(enable));
}

/// The level's `GhostSpawner` before the ride's steps (`ssx_ui::game::GameUi::bigworld_spawner_sync`): the live event
/// manager's roster and BigWorld's records and samples handed in, and the racers' view of the game camera
/// (`FUN_824FD540`), which the choice's screen test reads (0x829E97E8 from 0x825022D0); none without a camera.
pub(super) fn spawner_sync(
    ride: Option<bevy::prelude::ResMut<Ride>>,
    ui: Option<bevy::prelude::ResMut<GameUiRes>>,
    cameras: bevy::prelude::Query<
        (&bevy::prelude::Camera, &bevy::prelude::GlobalTransform),
        ssx_bevy_core::model_view::GameCamera3d,
    >,
) {
    let (Some(mut ride), Some(mut ui)) = (ride, ui) else { return };
    let Some(sp) = ride.session.bots.as_mut().and_then(|b| b.spawner.as_mut()) else { return };
    sp.view = cameras.iter().find(|(c, _)| c.is_active).map(|(c, t)| ssx_bevy_world::ride::bots::racers_view(c, t));
    ui.0.bigworld_spawner_sync(sp);
}

/// The level's `GhostSpawner` after the ride's steps (`ssx_ui::game::GameUi::bigworld_spawner_apply`): its writes taken
/// back into BigWorld's owner and session.
pub(super) fn spawner_apply(ride: Option<bevy::prelude::ResMut<Ride>>, ui: Option<bevy::prelude::ResMut<GameUiRes>>) {
    let (Some(mut ride), Some(mut ui)) = (ride, ui) else { return };
    let Some(sp) = ride.session.bots.as_mut().and_then(|b| b.spawner.as_mut()) else { return };
    ui.0.bigworld_spawner_apply(sp);
}

/// The players to draw: each entry a notified player's record holds with its entity, by entry, its look from the
/// record (its name and gear bits from the `BIGD` block as 0x82539528 copied them, record+0x17F4 / +0x1848, which the
/// bind hands the entity's name service at 0x82501670…0x82501688 and its gear slots 6 / 2 after it; its character
/// +0x188C, which the bind hands the character service: 0x825014AC `lwz r11,0x187c(r26)` with r26 = record+0x10), in
/// the style of its racer type 2 (+0x1884, `Racers_UpdateFade`'s fade and glitch); its name's colour from the record's
/// tint +0x189C (0x8250160C `addi r24,r26,0x188c`).
pub(super) fn streamed_wants(
    ride: Option<bevy::prelude::Res<Ride>>,
    ui: Option<bevy::prelude::Res<GameUiRes>>,
    bots: Option<bevy::prelude::ResMut<ssx_bevy_world::ride::bots::Bots>>,
) {
    let (Some(ride), Some(ui), Some(mut bots)) = (ride, ui, bots) else { return };
    let owner = &ui.0.live_events.bigworld.owner;
    let mut want = std::collections::BTreeMap::new();
    if let Some(sp) = ride.session.bots.as_ref().and_then(|b| b.spawner.as_ref()) {
        for (holder, entry) in sp.bound() {
            let ssx_physics::session::bots::spawner::Holder::Record(key) = holder else { continue };
            let made = sp.entries.get(entry).is_some_and(|e| e.entity.is_some());
            let (Some(record), Ok(id)) = (owner.record(key).filter(|_| made), u16::try_from(entry)) else { continue };
            let look = ssx_bevy_world::ride::bots::live::LiveLook {
                name: String::from_utf8_lossy(&record.name).into_owned(),
                character: record.word,
                gear: u16::from(record.name_flags & 3),
                hologram: true,
            };
            want.insert(id, look);
        }
    }
    let streamed = &mut bots.streamed;
    streamed.set_tint(ui.0.live_events.executable.notified_record_tint());
    for id in streamed.wanted_ids() {
        if !want.contains_key(&id) {
            streamed.forget(id);
        }
    }
    for (id, look) in want {
        streamed.want(id, look);
    }
}
