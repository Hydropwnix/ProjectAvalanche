//! What the player sends (`multiplayer.md` §5.3, §5.5, §6.2): its look once the ride is set up, `Loaded` when its
//! level is up, `Ready` after its intro, `LevelLeft` when it left the level for the equipment screen (then the next
//! level's look, `Loaded` and `Ready` again); its pose sample — the game's `GMPY` block of the newest execution
//! (`ssx_physics::graph::LiveBlocks`) with the flags word (the teleport, rewind and respawn bits, `ImpactThisFrame` latched since
//! the last sample, the warp epoch) — every second network tick: the near tier's 15 Hz, which the server's relay thins
//! for the farther receivers (`ssx_gameplay::tiers`).

use bevy::prelude::*;
use ssx_net::lightyear::prelude::LocalTimeline;
use ssx_net::{ControlOutbox, PoseOutbox, ServerClock, ViewClock};
use ssx_net_proto::{Appearance, ClientControl, NetPose, PoseFlag, PoseFlags};

use super::session::NetSession;
use ssx_bevy_shell::shell::live::{LiveLevel, LiveSession};
use ssx_bevy_world::ride::Ride;

/// Network ticks between two samples: the near tier's 15 Hz (`ssx_gameplay::tiers::SEND_HZ`).
const SAMPLE_TICKS: u32 = 2;

/// The gear slots the look carries (`GearItemType` 6 the head lamp, 2 the ice axe; `ssx_physics::gear`).
const SLOT_HEAD_LAMP: usize = 6;
const SLOT_ICE_AXE: usize = 2;

/// What was sent on this connection (for the level the player is in: a level left starts it over).
#[derive(Resource, Default)]
pub struct Sent {
    appearance: bool,
    /// The rounds `Loaded`, `Ready` and the start's acknowledgement were sent for (freeride's is 0).
    loaded: Option<u16>,
    ready: Option<u16>,
    acked: Option<u16>,
    /// `LevelLeft` was sent for the level the player left (until its next look).
    left: bool,
    sample_tick: Option<u32>,
    refused: bool,
    implausible_said: bool,
}

// world (modworld1)
impl Sent {
    /// A server script's re-run of the round's run (`respawnRider`): `Loaded` goes again once the ride is at its start
    /// (the server sets the re-run's start from it), `Ready` after its GO; the look and the start's acknowledgement
    /// stand (the server keeps the rider loaded).
    pub(super) fn rerun(&mut self) {
        (self.loaded, self.ready) = (None, None);
    }

    pub(super) fn watching(&mut self) {
        self.ready = None;
    }

    /// `LevelLeft` was the last said of the level (the server drops one it received while it waited for a re-run's
    /// `Followed`: said again when the re-run is not carried out, `super::world`).
    pub(super) fn left(&self) -> bool {
        self.left
    }

    /// A server script's move to another instance (`setPlayerInstance`): nothing was sent there — the level left is not
    /// said (the server took the rider out of the old instance), the next level's look, `Loaded` and `Ready` follow.
    pub(super) fn moved(&mut self) {
        *self = Sent { left: true, refused: self.refused, implausible_said: self.implausible_said, ..Sent::default() };
    }
}

/// The look of the ride's rider: its wire key and the gear flags of its equipped slots.
fn appearance(ride: &Ride) -> Option<Appearance> {
    let s = &ride.world().survival;
    let mut gear = 0;
    if s.item_enabled(SLOT_HEAD_LAMP) {
        gear |= Appearance::HEAD_LAMP;
    }
    if s.item_enabled(SLOT_ICE_AXE) {
        gear |= Appearance::ICE_AXE;
    }
    // resources (net6): the rider's wire key (a disc rider's the FNV-1 of its name, as before; a server resource's
    // rider its content key)
    Appearance::new(ride.wire_key(), gear).ok()
}

/// The control messages, each once per level and round and in order (`PostUpdate`, before the network's send): the
/// look; `Loaded` when the level is up (a round mode: its ride waiting at the start, for the instance's current round);
/// a round's start acknowledged; `Ready` when the intro is done (a round mode: the GO taken at the round's start, the
/// jump done); then the round's reports in the order the run made them.
pub fn control(
    session: Res<NetSession>,
    live: Res<LiveSession>,
    ride: Option<Res<Ride>>,
    (mut sent, mut rounds): (ResMut<Sent>, ResMut<super::round::Rounds>),
    mut outbox: ResMut<ControlOutbox>,
) {
    if !session.connected() || live.ending() {
        return;
    }
    // the level left for the equipment screen (the ready loop's "Change Equipment") or for the next round's drop: said
    // once; the next level's look, `Loaded` and `Ready` follow its launch
    if matches!(live.level, LiveLevel::Away | LiveLevel::Next) || live.relaunch.is_some() {
        if sent.appearance && !sent.left {
            info!("network: the level is left: level left");
            outbox.0.push(ClientControl::LevelLeft);
            *sent =
                Sent { left: true, refused: sent.refused, implausible_said: sent.implausible_said, ..Sent::default() };
        }
        return;
    }
    let Some(ride) = ride else { return };
    if !sent.appearance {
        let Some(a) = appearance(&ride) else { return };
        info!("network: the look sent: {} ({:#010x}), gear {:#x}", ride.character(), a.character, a.gear);
        outbox.0.push(ClientControl::Appearance(a));
        sent.appearance = true;
        sent.left = false;
    }
    // freeride's level is up for its one round (0); a round mode's for the instance's current round, its ride at the
    // start
    let rounds_mode = live.rules.is_some_and(|r| r.rounds);
    let round = if rounds_mode { rounds.round } else { Some(0) };
    let Some(round) = round else { return };
    let at_start = !rounds_mode || super::round::waiting(&ride);
    if sent.loaded != Some(round) && live.level == LiveLevel::Up && at_start {
        info!("network: the level is up: loaded (round {round})");
        outbox.0.push(ClientControl::Loaded { round });
        sent.loaded = Some(round);
    }
    if rounds_mode
        && sent.loaded == Some(round)
        && sent.acked != Some(round)
        && rounds.start.is_some()
        && !rounds.spectator
    {
        info!("network: the round {round}'s start acknowledged");
        outbox.0.push(ClientControl::StartAck { round });
        sent.acked = Some(round);
    }
    let started = !rounds.spectator && (!rounds_mode || (ride.go_step.is_some() && rounds.go_given.is_some()));
    if sent.loaded == Some(round) && sent.ready != Some(round) && ride.state.start.is_none() && started {
        // `Ready` carries its hand-over's sample (protocol 7) and the one two executions later, and goes at that
        // execution (protocol 8; freeride's are not checked)
        let (Some(sample), Some(second)) = (rounds.handover.clone(), rounds.second.clone()) else { return };
        info!(
            "network: the intro is done: ready (round {round}, executions {} and {})",
            sample.execution(),
            second.execution()
        );
        outbox.0.push(ClientControl::Ready { round, sample: Box::new(sample), second: Box::new(second) });
        sent.ready = Some(round);
    }
    // the round's reports, once its `Ready` went (the control channel keeps their order behind it)
    if sent.ready == Some(round) && !rounds.pending.is_empty() {
        outbox.0.extend(rounds.pending.drain(..).map(|r| ClientControl::Report(Box::new(r))));
    }
}

/// The pose sample, every [`SAMPLE_TICKS`] network ticks when a newer execution's block is there (`PostUpdate`, before
/// the network's send: the tick is the frame's last step's), stamped with the server's time of that step as this client
/// estimates it (`ssx_net::ServerClock`), its view time (`ssx_net::ViewClock`, protocol 8) and its execution's count
/// (`super::round::Executions`).
pub fn sample(
    session: Res<NetSession>,
    ride: Option<ResMut<Ride>>,
    (timeline, clock, view): (Res<LocalTimeline>, Res<ServerClock>, Res<ViewClock>),
    rounds: Res<super::round::Rounds>,
    mut sent: ResMut<Sent>,
    mut outbox: ResMut<PoseOutbox>,
) {
    if !session.connected() || !sent.appearance {
        return;
    }
    let Some(mut ride) = ride else { return };
    let tick = timeline.tick().0;
    if sent.sample_tick.is_some_and(|t| tick.wrapping_sub(t) < SAMPLE_TICKS) {
        return;
    }
    // (no estimate of the server's time yet, or one before its first tick: nothing to stamp a sample with)
    let Some(time) = clock.server_time(f64::from(tick)).filter(|t| *t >= 0.0) else { return };
    let Some(view_time) = view.of(time) else { return };
    let Some(blocks) = ride.pose_blocks.as_mut() else { return };
    // (a block recorded since the last sample; `take` keeps the events until one is)
    let Some(b) = blocks.take() else { return };
    let mut flags = PoseFlags::default().with_warp_epoch(b.epoch);
    for (on, flag) in [
        (b.teleport, PoseFlag::Teleport),
        (b.rewinding, PoseFlag::Rewind),
        (b.respawn, PoseFlag::Respawn),
        (b.impact, PoseFlag::ImpactLatched),
    ] {
        if on {
            flags = flags.with(flag);
        }
    }
    // a sample the server's rules would refuse is not sent (`ssx_net`'s send): the rules hold every place the game puts
    // a rider (the intro's first scene at its far locator too), so one kept back is the port's fault, logged once with
    // what it was
    if outbox.implausible > 0 && !std::mem::replace(&mut sent.implausible_said, true) {
        error!(
            "network: a sample the server's rules refuse was not sent (the port's fault; the other players miss this \
             rider's samples like it): {}",
            outbox.implausible_why.as_deref().unwrap_or("?")
        );
    }
    let execution = rounds.executions.index(b.step, rounds.mode.is_some());
    match NetPose::at(time, flags, b.block).and_then(|p| p.with_execution(execution)?.with_view_time(view_time)) {
        Ok(pose) => {
            outbox.next = Some(pose);
            sent.sample_tick = Some(tick);
        }
        // the packer writes what the wire takes; a refusal here is the port's fault, logged once
        Err(e) => {
            if !std::mem::replace(&mut sent.refused, true) {
                error!("network: the pose block does not make a sample: {e}");
            }
        }
    }
}
