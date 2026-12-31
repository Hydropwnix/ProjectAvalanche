//! The pose relay (`multiplayer.md` §5.3, §5.5): every sample a rider sends is decoded strictly, checked against the
//! rate, the server's tick and the plausibility rules that need no disc (`ssx_gameplay::pose_rules`), sequenced by its
//! tick and its warp epoch, and sent to every other rider of its instance (a room besides the lobby) at the receiver's
//! rate tier for the distance between the two (`ssx_gameplay::tiers`), with the tier's priority. With an instance, a
//! sample is relayed once its rider's look has come, to the riders whose level is up (`Loaded`, `Ready`): a client
//! draws a rider only with its look, and reads samples only in its level.
// Docs/architecture/network.md §6, net-protocol.md §12, §13

use core::time::Duration;
use std::collections::HashMap;

use bevy_ecs::prelude::*;
use bevy_time::{Real, Time};
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, LocalTimeline, MessageReceiver, MessageSender, Rooms};
use ssx_gameplay::pose_rules::{RiderTrack, TickWindow, Verdict, Violation, check, order_of};
use ssx_gameplay::tiers::{Decimator, Tier, TierRates, distance};
use ssx_net_proto::{NetPose, RelayedPose, RiderId};

use super::guard::{KickReason, Kicked, Leaving, PoseRule, kick};
use super::instance::Instances;
use super::{Lobby, ServerStats};
use crate::limits::{MAX_POSES_PER_SECOND, POSE_BURST, POSE_TICK_WINDOW};
use crate::protocol::{PoseChannel, Wire};

/// A connected rider: its number, its newest relayed sample (`RiderTrack`), its rate budget; the script orders its
/// client is to answer (world modworld1).
#[derive(Component, Clone, Debug)]
#[require(super::world::Answering)]
pub struct RiderLink {
    rider: RiderId,
    track: RiderTrack,
    budget: f64,
    refilled: Option<Duration>,
}

impl RiderLink {
    pub(super) fn new(rider: RiderId) -> Self {
        Self { rider, track: RiderTrack::default(), budget: f64::from(POSE_BURST), refilled: None }
    }

    pub fn rider(&self) -> RiderId {
        self.rider
    }

    pub fn newest_tick(&self) -> Option<u32> {
        self.track.newest_tick()
    }

    /// The trajectory point of the rider's newest relayed sample.
    pub fn position(&self) -> Option<[f32; 3]> {
        self.track.position()
    }

    /// The rider left its level (protocol 4's `LevelLeft`): its next level's samples begin a new run (their warp epoch
    /// and position start over), so the newest sample of the last level is forgotten.
    pub(super) fn restart_track(&mut self) {
        self.track = RiderTrack::default();
    }

    /// Refills the budget for the time since the last refill; takes one sample from it if there is one.
    fn spend(&mut self, now: Duration) -> bool {
        if let Some(then) = self.refilled {
            let gained = now.saturating_sub(then).as_secs_f64() * f64::from(MAX_POSES_PER_SECOND);
            self.budget = (self.budget + gained).min(f64::from(POSE_BURST));
        }
        self.refilled = Some(now);
        if self.budget >= 1.0 {
            self.budget -= 1.0;
            true
        } else {
            false
        }
    }
}

/// Per sender and receiver (rider numbers), the sender's progress a sample is next due at ([`Decimator`]); a rider's entries go with
/// its link.
#[derive(Resource, Default)]
pub(super) struct RelayState {
    decimators: HashMap<(u16, u16), Decimator>,
}

/// The relay's interval per tier (`ssx_gameplay::tiers::TierRates`; the default unless a measurement sets another).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct RelayRates(pub TierRates);

impl RelayState {
    pub(super) fn forget(&mut self, rider: u16) {
        self.decimators.retain(|&(from, to), _| from != rider && to != rider);
    }
}

type Riders<'a> = (
    Entity,
    &'a mut RiderLink,
    Option<&'a mut MessageReceiver<Wire<NetPose>>>,
    &'a mut MessageSender<Wire<RelayedPose>>,
    (Option<&'a Rooms>, Option<&'a super::time::LinkTime>),
);

/// A connected rider the server is not ending.
type Active = (With<ClientOf>, With<Connected>, Without<Kicked>, Without<Leaving>);

/// The samples of a link that is being ended are dropped (lightyear would otherwise warn of unread messages).
pub(super) fn drop_leaving(mut leaving: Query<&mut MessageReceiver<Wire<NetPose>>, With<Leaving>>) {
    for mut receiver in &mut leaving {
        receiver.receive().for_each(drop);
    }
}

fn rule(v: Violation) -> KickReason {
    match v {
        Violation::Tick(_) => KickReason::PoseTick,
        Violation::ViewLead(_) => KickReason::PoseView,
        Violation::Coordinate(_) => KickReason::AbsurdPose(PoseRule::Coordinate),
        Violation::RotationLength(_) => KickReason::AbsurdPose(PoseRule::RotationLength),
        Violation::Speed(_) => KickReason::AbsurdPose(PoseRule::Speed),
        Violation::Step(_) => KickReason::AbsurdPose(PoseRule::Step),
    }
}

/// A link's rider number, newest point and instance rooms.
type LinkPlace = (Entity, u16, Option<[f32; 3]>, Vec<lightyear::prelude::RoomId>);

/// The tier slot of [`ServerStats::poses_by_tier`].
fn tier_index(t: Tier) -> usize {
    match t {
        Tier::Near => 0,
        Tier::Middle => 1,
        Tier::Far => 2,
    }
}

/// Whether a rider's samples go out (`sends`) and come in (`takes`) by its progress and part in its instance
/// (`ssx_gameplay::instance::Instance::relay_roles`); without instances (the tests' rooms) every rider's do.
fn relay_roles(instances: Option<&Instances>, rider: u16) -> (bool, bool) {
    instances.map_or((true, true), |i| i.relay_roles(rider))
}

/// The places of a round's riders in its standings (by rider number), for the near tier of neighbours.
fn places(instances: Option<&Instances>) -> HashMap<u16, (u16, usize)> {
    let mut out = HashMap::new();
    for s in instances.iter().flat_map(|i| &i.list) {
        for (place, row) in s.instance.standings().iter().enumerate() {
            out.entry(row.rider).or_insert((s.instance.id(), place));
        }
    }
    out
}

/// The relay's view of the world besides the links.
#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct RelayWorld<'w> {
    timeline: Res<'w, LocalTimeline>,
    time: Res<'w, Time<Real>>,
    server_time: Res<'w, super::time::ServerTime>,
    lobby: Res<'w, Lobby>,
    instances: Option<Res<'w, Instances>>,
    rates: Option<Res<'w, RelayRates>>,
    /// The validation's inbox (protocol 6): every sample the relay takes, relayed or not.
    validation: Option<ResMut<'w, super::validation::ValidationInbox>>,
}

pub(super) fn relay(
    mut riders: Query<Riders, Active>,
    world: RelayWorld,
    mut state: ResMut<RelayState>,
    mut stats: ResMut<ServerStats>,
    mut commands: Commands,
) {
    let RelayWorld { timeline, time, server_time, lobby, instances, rates, mut validation } = world;
    let instances = instances.as_deref();
    let rates = rates.map_or_else(TierRates::default, |r| r.0);
    let server_tick = timeline.tick().0;
    let now = time.elapsed();
    let mut accepted: Vec<(Entity, RelayedPose)> = Vec::new();
    for (entity, mut link, receiver, _, (_, link_time)) in &mut riders {
        let Some(mut receiver) = receiver else { continue };
        // the stamps may lead the server's tick by the ticks it lost since the link connected (its stalls; the
        // client's estimate of the server's time runs on with real time through them); the view time (protocol 8)
        // its stamp by them too — it is the estimate without the estimate's corrections — and either way by the clocks'
        // rates since the link connected
        let lost = server_time.lost_since(link_time).ceil().min(f64::from(u32::MAX)) as u32;
        let rates = link_time
            .zip(time.last_update())
            .map_or(0.0, |(l, at)| l.rates_since_connect(at))
            .ceil()
            .min(f64::from(u32::MAX)) as u32;
        let window = TickWindow {
            behind: POSE_TICK_WINDOW,
            ahead: POSE_TICK_WINDOW.saturating_add(lost),
            view_behind: POSE_TICK_WINDOW.saturating_add(rates),
            view_ahead: POSE_TICK_WINDOW.saturating_add(lost).saturating_add(rates),
        };
        for wire in receiver.receive() {
            stats.poses_received += 1;
            if !link.spend(now) {
                stats.poses_over_rate += 1;
                continue;
            }
            let pose = match NetPose::decode(wire.bytes()) {
                Ok(pose) => pose,
                Err(_) => {
                    kick(&mut commands, entity, KickReason::MalformedPose);
                    break;
                }
            };
            let verdict = check(&mut link.track, server_tick, window, &pose);
            if let (Ok(Verdict::Relay), Some(inbox)) = (&verdict, validation.as_deref_mut()) {
                let (rider, pose) = (link.rider.0, Box::new(pose.clone()));
                inbox.0.push(super::validation::Input::Sample { rider, link: entity, pose });
            }
            match verdict {
                Ok(Verdict::Relay) if !relay_roles(instances, link.rider.0).0 => stats.poses_before_look += 1,
                Ok(Verdict::Relay) => accepted.push((entity, RelayedPose { rider: link.rider, pose })),
                Ok(Verdict::Stale) => stats.poses_stale += 1,
                Ok(Verdict::OlderEpoch) => stats.poses_older_epoch += 1,
                Err(v) => {
                    kick(&mut commands, entity, rule(v));
                    break;
                }
            }
        }
    }
    if accepted.is_empty() {
        return;
    }
    // each link's rider, newest point and instance rooms (the lobby is everyone's: it carries no samples)
    let links: Vec<LinkPlace> = riders
        .iter()
        .map(|(e, link, _, _, (rooms, _))| {
            let rooms = rooms.map_or_else(Vec::new, |r| r.rooms().filter(|&room| room != lobby.0).collect());
            (e, link.rider.0, link.position(), rooms)
        })
        .collect();
    let find = |e: Entity| links.iter().find(|l| l.0 == e);
    // the riders just ahead and behind in a round's standings take the near tier whatever their distance
    // (`multiplayer.md` §5.5: the standings' neighbours ride the same race)
    let places = places(instances);
    let neighbours = |a: u16, b: u16| match (places.get(&a), places.get(&b)) {
        (Some((ia, pa)), Some((ib, pb))) => ia == ib && pa.abs_diff(*pb) == 1,
        _ => false,
    };
    for (from, relayed) in &accepted {
        let Some((_, from_rider, _, from_rooms)) = find(*from) else { continue };
        let at = relayed.pose.block().trajectory_position;
        let wire = Wire::relayed(relayed);
        for (to, _, _, mut sender, _) in &mut riders {
            let Some((_, to_rider, to_at, to_rooms)) = find(to) else { continue };
            if to == *from || !from_rooms.iter().any(|r| to_rooms.contains(r)) || !relay_roles(instances, *to_rider).1 {
                continue;
            }
            // PORT(choice): a spectator gets every rider at the near tier's rate: its own rider waits at the start, so
            // the distance from it says nothing about what its camera sees (400 m down the slope the watched rider came
            // at the far tier's 2.86 Hz), and the server is not told whom it watches. It costs no more than a round's
            // start already does, where all `n` players ride within 150 m of each other: n·(n − 1) pairs at the near
            // rate then, riders × spectators of the same n players here. The original has no spectator.
            let near = neighbours(*from_rider, *to_rider) || instances.is_some_and(|i| i.spectates(*to_rider));
            let tier = if near { Tier::Near } else { Tier::at(to_at.map(|p| distance(at, p))) };
            let decimator = state.decimators.entry((*from_rider, *to_rider)).or_default();
            if decimator.admit_every(order_of(&relayed.pose), rates.interval(tier)) {
                sender.send_with_priority::<PoseChannel>(wire.clone(), tier.priority());
                stats.poses_relayed += 1;
                stats.poses_by_tier[tier_index(tier)] += 1;
            } else {
                stats.poses_decimated += 1;
            }
        }
    }
}
