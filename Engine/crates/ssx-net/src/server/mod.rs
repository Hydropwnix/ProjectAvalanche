//! The server side: [`NetServerPlugin`] (lightyear's server plugins, the protocol, the guards, the sessions, the pose
//! relay, the chat, the players' pings) and the server entity ([`spawn_udp_server`]).
// Docs/architecture/network.md §6, net-protocol.md §3.4

mod chat;
mod cycle;
mod ends;
// operation (net4b)
mod gate;
mod guard;
mod hold;
mod instance;
mod ping;
mod relay;
// resources (net6)
mod resources;
// scripts (net7)
mod scripts;
mod session;
mod time;
mod validation;
mod watch;
// world (modworld1)
mod world;

use std::collections::{BTreeSet, VecDeque};
use std::net::SocketAddr;

use bevy_app::{App, Last, Plugin, PostUpdate, PreUpdate};
use bevy_ecs::prelude::*;
use bevy_time::{Real, Time, Virtual};
use lightyear::connection::ConnectionSystems;
use lightyear::link::{LinkSystems, RecvLinkConditioner};
use lightyear::netcode::TokenUserData;
use lightyear::netcode::prelude::server::{NetcodeConfig, NetcodeServer};
use lightyear::prelude::server::{ClientOf, ServerPlugins, ServerUdpIo};
use lightyear::prelude::{
    Connected, Endpoint, LocalAddr, PeerAddr, PeerId, RemoteId, ReplicationSender, RoomAllocator, RoomId, RoomPlugin,
};
use ssx_net_proto::{RiderId, netcode_protocol_id};

use crate::limits::MAX_CLIENTS;
use crate::protocol::ProtocolPlugin;
use crate::tick::{NetSystems, tick_duration};

pub use crate::traffic::Traffic;
pub use chat::{ChatConfig, ChatLink, ChatLog, ChatLogLine, ChatOutbox};
// operation (net4b)
pub use crate::traffic::LinkTraffic;
pub use chat::InstanceOutbox;
pub use cycle::{RoundEvent, RoundLog};
pub use ends::{LinkEnd, NotEndedByServer};
// operation (net4b)
pub use gate::{Decision, Operator, OperatorGate};
pub use guard::{GuardSystems, KickReason, Kicked, Leaving, PendingSince, PoseRule, leave};
pub use hold::{HELD_ENTRY_BYTES, MAX_HELD, MAX_HELD_BYTES};
pub use instance::{INSTANCE_ID, InstanceConfig, InstanceSetup, Instances, PlacedIn, PlayerEntity, ServerInstance};
pub use relay::{RelayRates, RiderLink};
// resources (net6)
pub use resources::{ResourcesNow, StandIns, Told};
// scripts (net7)
pub use scripts::{
    BYTE_FLOOD, BYTES, Bucket, EVENTS, FLOOD, HELD_BYTES, HELD_MESSAGES, LATENT_DOWN_BUCKET, LATENT_UP_BUCKET,
    MAX_REPORTS, QUEUE_BYTES, ReportEvent, SEND_BUDGET, ScriptInbox, ScriptLink, ScriptNetStats, ScriptReports,
    ScriptSessions, Served, Shared, Shed, TOTAL_QUEUE_BYTES, WRITES, serve, shed,
};
pub use session::{Claimed, IssueError, Issued, PlayerSession, Sessions, TicketRefusal, TicketRequest};
pub use time::{
    CATCH_UP, CLOCK_RATE_TOLERANCE, FrameClock, JITTER_MARGIN_TICKS, JITTER_MULTIPLE, LONG_FRAME, LinkTime, Received,
    ServerTime, UNALIGNED_GO_TICKS, horizon,
};
// world (modworld1)
pub use validation::{
    CheckOutcomes, LimitsLoader, ValidationConfig, ValidationEvent, ValidationLog, ValidationMeasures,
};
pub use world::{
    Answering, Awaiting, PropCommand, SceneCommand, WorldCommand, WorldEvent, WorldInbox, WorldLog, WorldOrder,
};

/// The server: lightyear's server plugins at the network tick, the protocol, the guards, the sessions and the relay.
/// Add it to an app with bevy's `TimePlugin` and `StatesPlugin`, then spawn the server entity ([`spawn_udp_server`],
/// or [`netcode_server`] with [`Sessions::set_netcode_key`] for addressless transports).
pub struct NetServerPlugin;

impl Plugin for NetServerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ServerPlugins { tick_duration: tick_duration() });
        app.add_plugins((RoomPlugin, ProtocolPlugin));
        app.init_resource::<ServerStats>().init_resource::<RiderIds>();
        app.init_resource::<ChatConfig>().init_resource::<ChatOutbox>().init_resource::<ChatLog>();
        app.init_resource::<Sessions>();
        // operation (net4b)
        app.init_resource::<InstanceOutbox>();
        app.init_resource::<relay::RelayState>().init_resource::<RoundLog>();
        app.init_resource::<ServerTime>().init_resource::<instance::Holds>();
        // resources (net6)
        app.init_resource::<ResourcesNow>();
        app.init_resource::<StandIns>();
        // scripts (net7)
        app.init_resource::<ScriptInbox>().init_resource::<ScriptSessions>().init_resource::<ScriptNetStats>();
        app.init_resource::<ScriptReports>().init_resource::<watch::Levels>();
        // world (modworld1): the scripts' world orders, applied before the frame's sends
        app.init_resource::<WorldInbox>().init_resource::<WorldLog>().init_resource::<world::FreeRooms>();
        app.add_systems(
            PostUpdate,
            (world::freezes_ended, world::reruns_started, world::apply, world::props_tick)
                .chain()
                .before(NetSystems::Send),
        );
        app.add_observer(scripts::on_session).add_observer(scripts::on_link_removed);
        app.add_systems(
            PreUpdate,
            (scripts::receive.after(GuardSystems::Direction), scripts::drop_leaving).in_set(NetSystems::Receive),
        );
        // after the welcome (the client knows its place before the scripts name its rider)
        app.add_systems(PostUpdate, scripts::send.in_set(NetSystems::Send).after(instance::send_welcomes));
        app.add_systems(PostUpdate, watch::share_levels.before(NetSystems::Send));
        app.add_observer(on_connected).add_observer(on_rider_removed).add_observer(on_session_removed);
        app.add_observer(instance::on_player_removed).add_observer(ends::count_ends);
        // world (modworld1): a link that goes resolves the orders its client was to answer
        app.add_observer(world::on_answering_removed);
        guard::register(app);
        app.add_systems(
            PreUpdate,
            relay::relay
                .in_set(NetSystems::Receive)
                .after(GuardSystems::Direction)
                .after(instance::receive_client_control),
        );
        app.add_systems(
            PreUpdate,
            instance::receive_client_control.in_set(NetSystems::Receive).after(GuardSystems::Direction),
        );
        app.add_systems(
            PreUpdate,
            watch::take_choices
                .in_set(NetSystems::Receive)
                .after(scripts::receive)
                .after(instance::receive_client_control)
                .before(relay::relay),
        );
        app.add_systems(
            PreUpdate,
            chat::receive_chat.in_set(NetSystems::Receive).after(GuardSystems::Direction).after(relay::relay),
        );
        app.add_systems(
            PreUpdate,
            (relay::drop_leaving, instance::drop_leaving_control, chat::drop_leaving_chat).in_set(NetSystems::Receive),
        );
        app.add_systems(PreUpdate, expire_tickets.in_set(NetSystems::Receive));
        // the validation after the frame's samples and control messages, before the rounds (an invalidation is in the
        // standings the round's results show)
        app.add_systems(
            PreUpdate,
            validation::run.in_set(NetSystems::Receive).after(instance::receive_client_control).after(relay::relay),
        );
        // the rounds after the frame's control messages: a report's standings, the start, the players' statuses
        app.add_systems(
            PreUpdate,
            (cycle::drive, cycle::sync_players)
                .chain()
                .in_set(NetSystems::Receive)
                .after(instance::receive_client_control)
                .after(relay::relay)
                .after(validation::run),
        );
        app.add_systems(PostUpdate, (instance::send_welcomes, ping::publish_pings).in_set(NetSystems::Send));
        // resources (net6): after the welcome (one ordered channel: the welcome first)
        app.add_systems(PostUpdate, resources::tell_changes.in_set(NetSystems::Send).after(instance::send_welcomes));
        // the server's time after the frame's fixed steps: a round's start step's instant, the ticks a clamped frame lost
        app.add_systems(Last, time::track);
        app.add_systems(
            PostUpdate,
            crate::traffic::count_sent::<With<ClientOf>, ServerStats>
                .after(ConnectionSystems::Send)
                .before(LinkSystems::Send),
        );
        app.add_systems(
            PreUpdate,
            crate::traffic::count_received::<With<ClientOf>, ServerStats>
                .after(LinkSystems::Receive)
                .before(ConnectionSystems::Receive),
        );
    }

    fn finish(&self, app: &mut App) {
        // the fixed steps catch a stall up to the connection's timeout up (`time::CATCH_UP`)
        app.world_mut().get_resource_or_init::<Time<Virtual>>().set_max_delta(time::CATCH_UP);
        let lobby = app.world_mut().resource_mut::<RoomAllocator>().allocate();
        app.insert_resource(Lobby(lobby));
        // the instances of the operator's configuration (`InstanceConfig`, inserted before `App::finish`), validated
        // with `ValidationConfig`
        instance::start(app.world_mut(), lobby);
        validation::start(app.world_mut());
    }
}

/// The room every connected rider is in; a placed rider is in its instance's room too (`multiplayer.md` §5.6).
#[derive(Resource, Clone, Copy, Debug)]
pub struct Lobby(pub RoomId);

/// What the server saw and refused, for the measurements and the operator.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerStats {
    /// Link entities the transport spawned (one per new source address or crossbeam pair).
    pub links: u64,
    /// Connections netcode completed (before the ticket check).
    pub connected: u64,
    /// Connections whose ticket was claimed.
    pub sessions: u64,
    /// Unconnected links removed after [`crate::limits::PENDING_LINK_TIMEOUT`] or above
    /// [`crate::limits::MAX_PENDING_LINKS`].
    pub pending_reaped: u64,
    pub kicked: u64,
    /// Riders' connections the client ended with its goodbye (netcode's disconnect packets) ([`LinkEnd::Left`]).
    pub left: u64,
    /// Riders' connections netcode's timeout ended ([`LinkEnd::TimedOut`]).
    pub timed_out: u64,
    /// The most recent kicks (at most 256).
    pub kick_reasons: VecDeque<KickReason>,
    pub poses_received: u64,
    pub poses_relayed: u64,
    /// Relayed samples by the receiver's tier: near, middle, far (`ssx_gameplay::tiers`).
    pub poses_by_tier: [u64; 3],
    /// Samples a receiver's tier did not take (between its due ticks).
    pub poses_decimated: u64,
    /// Samples older than (or as old as) the rider's newest, dropped.
    pub poses_stale: u64,
    /// Samples of a warp epoch older than the rider's newest, dropped.
    pub poses_older_epoch: u64,
    /// Samples above [`crate::limits::MAX_POSES_PER_SECOND`] plus the burst, dropped.
    pub poses_over_rate: u64,
    /// Samples of a rider whose look has not come (the look's reliable message can arrive after the first samples),
    /// or who left its level for the equipment, not relayed.
    pub poses_before_look: u64,
    /// Chat lines received (protocol 4), dropped over a sender's rate or while the chat is off, senders sent away for a
    /// flood, and lines sent (each line once per receiving rider).
    pub chat_received: u64,
    pub chat_dropped: u64,
    pub chat_floods: u64,
    pub chat_sent: u64,
    // operation (net4b)
    /// A muted player's lines dropped (each told to its sender with the refusal `Muted`).
    pub chat_muted: u64,
    /// Control messages of an older round, dropped (sent before the client saw the round change; protocol 5).
    pub control_stale: u64,
    /// Round starts sent (one per rider of a round).
    pub starts_sent: u64,
    /// The most recent refused control messages with their rule and what they were (at most 256): the kicks' detail.
    pub refusals: VecDeque<(u16, String)>,
    /// The validation (protocol 6), per check in `Check::ALL`'s order: measures made and found, riders warned about,
    /// invalidated, kicked.
    pub validation: [CheckOutcomes; 6],
    /// Riders' runs the validation followed to their end; drops whose rules loaded, did not load; reports of a run the
    /// validation invalidated, taken and dropped.
    pub rides_validated: u64,
    /// Samples of a run's executions after its hand-over that came before its `Ready` (protocol 7: kept for it, then
    /// checked from its sample), dropped beyond the bound, and the most one run's `Ready` came behind; of those kept,
    /// the ones `Ready` showed an earlier run's (stamped before the run's GO: its stamp less its count), not checked.
    pub samples_before_ready: u64,
    pub samples_before_ready_dropped: u64,
    pub samples_before_ready_most: u64,
    pub samples_before_ready_other_run: u64,
    pub rules_loaded: u64,
    pub rules_failed: u64,
    pub reports_dropped: u64,
    /// The lead of a report's execution (protocol 6: its count since the GO) over the server's time since the round's
    /// start when it was read (1/256 tick; the hold's measure), and a report's clock over its execution count (1/256
    /// tick, negative: below; `REPORT_CLOCK_SLACK_TICKS`'s measure): the three largest each, largest first (`None`
    /// before so many reports).
    pub report_lead_top: [Option<i64>; 3],
    pub report_clock_excess_top: [Option<i64>; 3],
    /// Control messages held (a report ahead of the server's time, or a message behind one), and the most one rider's
    /// hold kept at once.
    pub control_held: u64,
    pub control_held_most: usize,
    /// Frames whose real time the virtual clock clamped (longer than [`time::CATCH_UP`]: the fixed steps of the rest are
    /// lost for good).
    pub frames_clamped: u64,
    /// The longest frame (ms), caught up or clamped.
    pub frame_ms_most: u64,
    /// Frames longer than [`time::LONG_FRAME`], caught up or clamped: the process's stalls.
    pub frames_long: u64,
    /// What the links carried ([`Traffic`]).
    pub traffic: Traffic,
    // resources (net6)
    /// `ServerControl::ResourcesChanged` sent (one per connection told).
    pub resources_told: u64,
    // world (modworld1)
    /// The scripts' world orders applied and refused by the instances (`world`); `Followed` taken, and the control
    /// messages dropped as sent before the order their client was to follow came.
    pub world_applied: u64,
    pub world_refused: u64,
    pub world_followed: u64,
    pub control_before_order: u64,
    /// The clients' answers to the orders they carry out taken, and those of them that refused their order.
    pub world_answered: u64,
    pub world_answer_refusals: u64,
    // props (modprops1)
    /// An instance's props' view the wire's rules refused (the port's fault: the clients keep the last one).
    pub props_view_failed: u64,
}

impl ServerStats {
    /// A refused control message of `rider`, kept for the operator's log (the newest 256).
    pub(crate) fn note_refusal(&mut self, rider: u16, detail: &str) {
        if self.refusals.len() == RECORDED_REFUSALS {
            self.refusals.pop_front();
        }
        self.refusals.push_back((rider, detail.chars().take(200).collect()));
    }
}

/// Refused control messages [`ServerStats::refusals`] keeps.
const RECORDED_REFUSALS: usize = 256;

impl crate::traffic::TrafficCounter for ServerStats {
    fn traffic(&mut self) -> &mut Traffic {
        &mut self.traffic
    }
}

/// The rider numbers in use; a connection takes the lowest free one.
#[derive(Resource, Default)]
struct RiderIds(BTreeSet<u16>);

impl RiderIds {
    fn take(&mut self) -> Option<RiderId> {
        let id = (0..=u16::MAX).find(|i| !self.0.contains(i))?;
        self.0.insert(id);
        Some(RiderId(id))
    }
}

type NewLink<'a> = (Option<&'a TokenUserData>, Option<&'a RemoteId>, Option<&'a PeerAddr>);

/// A connection netcode completed: its ticket is claimed (once, from the joining address) and it becomes a rider in
/// the lobby with replication; an older connection of the same player leaves (FiveM's rule). A refused ticket ends the
/// connection politely (the client learns why).
fn on_connected(
    trigger: On<Add<Connected>>,
    links: Query<NewLink, With<ClientOf>>,
    others: Query<(Entity, &PlayerSession), Without<Kicked>>,
    (mut sessions, mut ids, mut stats): (ResMut<Sessions>, ResMut<RiderIds>, ResMut<ServerStats>),
    (lobby, time, mut instances): (Res<Lobby>, Res<Time<Real>>, Option<ResMut<Instances>>),
    // operation (net4b): the operator's gate beside the chat's settings (a system takes seven parameters at most)
    (chat, gate): (Res<ChatConfig>, Option<Res<OperatorGate>>),
    mut commands: Commands,
) {
    let entity = trigger.entity;
    let Ok((user_data, remote, peer)) = links.get(entity) else { return };
    stats.connected += 1;
    let now = time.elapsed();
    commands.entity(entity).remove::<PendingSince>();
    let (Some(user_data), Some(RemoteId(PeerId::Netcode(client_id))), Some(peer)) = (user_data, remote, peer) else {
        leave(&mut commands, entity, KickReason::Ticket(TicketRefusal::Missing), "no session ticket", now);
        return;
    };
    let claimed = match sessions.claim(now, &user_data.0, *client_id, peer.0.ip()) {
        Ok(claimed) => claimed,
        Err(refusal) => {
            leave(&mut commands, entity, KickReason::Ticket(refusal), &format!("session ticket: {refusal:?}"), now);
            return;
        }
    };
    // operation (net4b): a ban made between the join and the connect (the ticket names the key)
    if let Some(ban) = gate.as_deref().and_then(|g| g.0.banned(&claimed.player, peer.0.ip())) {
        sessions.release(*client_id);
        leave(&mut commands, entity, KickReason::Banned(ban.until), &ban.reason, now);
        return;
    }
    let Some(rider) = ids.take() else {
        sessions.release(*client_id);
        leave(&mut commands, entity, KickReason::ServerFull, "no rider number left", now);
        return;
    };
    stats.sessions += 1;
    for (other, session) in &others {
        if session.player == claimed.player {
            leave(&mut commands, other, KickReason::Replaced, "your key connected again", now);
        }
    }
    // resources (net6)
    let claimed_manifest = claimed.manifest;
    let session = PlayerSession {
        player: claimed.player,
        id: claimed.player.id(),
        name: claimed.name,
        join_id: claimed.join_id,
        client_id: *client_id,
        address: peer.0.ip(),
    };
    // the lobby, the instance (its room, a replicated player entity, the welcome; `instance::place`)
    match instance::place(&mut commands, instances.as_deref_mut(), lobby.0, entity, &session, rider.0, chat.enabled) {
        Ok(()) => {
            commands.entity(entity).insert((session, ReplicationSender, RiderLink::new(rider), ChatLink::new()));
            // resources (net6): the manifest its join was made with (a later one is told at once)
            commands.entity(entity).insert(Told(claimed_manifest));
        }
        Err(e) => {
            ids.0.remove(&rider.0);
            sessions.release(*client_id);
            let (reason, text) = match e {
                instance::PlaceError::Instance(_) => (KickReason::ServerFull, "every instance is full".to_string()),
                instance::PlaceError::Name(why) => {
                    (KickReason::Ticket(TicketRefusal::Mismatch), format!("name: {why}"))
                }
            };
            leave(&mut commands, entity, reason, &text, now);
        }
    }
}

fn on_rider_removed(
    trigger: On<Remove<RiderLink>>,
    riders: Query<&RiderLink>,
    mut ids: ResMut<RiderIds>,
    mut relay: ResMut<relay::RelayState>,
) {
    if let Ok(link) = riders.get(trigger.entity) {
        ids.0.remove(&link.rider().0);
        relay.forget(link.rider().0);
    }
}

fn on_session_removed(
    trigger: On<Remove<PlayerSession>>,
    sessions_on_links: Query<&PlayerSession>,
    mut sessions: ResMut<Sessions>,
) {
    if let Ok(session) = sessions_on_links.get(trigger.entity) {
        sessions.release(session.client_id);
    }
}

fn expire_tickets(mut sessions: ResMut<Sessions>, time: Res<Time<Real>>) {
    sessions.expire(time.elapsed());
}

/// The server entity on a UDP socket at `addr` (port 0: the system's choice, read back from `LocalAddr` after the
/// start), authenticated by netcode with this protocol version's id and `private_key`, with its [`Sessions`];
/// `conditioner` (tests) delays and drops what every client link receives. Started by the caller with lightyear's
/// `Start` trigger.
pub fn spawn_udp_server(
    world: &mut World,
    addr: SocketAddr,
    private_key: [u8; 32],
    conditioner: Option<RecvLinkConditioner>,
) -> Entity {
    world.get_resource_or_init::<Sessions>().set_netcode_key(private_key);
    world.spawn((netcode_server(private_key, true), LocalAddr(addr), ServerUdpIo, Endpoint::new(conditioner))).id()
}

/// Netcode for this protocol version; `check_address`: refuse tokens that do not name the server's `LocalAddr` (off
/// only for transports without addresses, the in-process crossbeam pairs).
pub fn netcode_server(private_key: [u8; 32], check_address: bool) -> NetcodeServer {
    NetcodeServer::new(NetcodeConfig {
        max_clients: MAX_CLIENTS,
        protocol_id: netcode_protocol_id(),
        private_key,
        server_addr_check: check_address,
        ..NetcodeConfig::default()
    })
}

/// Netcode's private key from 64 hex digits (the operator's configuration).
pub fn key_from_hex(hex: &str) -> Result<[u8; 32], String> {
    ssx_net_proto::keys::from_hex(hex).map_err(|e| e.to_string())
}
