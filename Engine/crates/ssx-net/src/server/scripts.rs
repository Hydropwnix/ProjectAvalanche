//! The scripts' channels on the server (protocol 12, multiplayer phase 7; `multiplayer.md` §11.3): each claimed
//! connection gets a script link — its host client id, the assembly of its pieces, its token buckets, its two send
//! queues. What a client sends is read strictly (a wire message or an item that does not read ends the connection: a
//! correct client sends none), passed through its buckets (events and data writes over their rate are dropped and
//! counted; past the flood bound the player is sent away politely) and handed to the app ([`ScriptInbox`]); what the
//! app queues for a client is sent in order as the channel's unacknowledged messages and bytes allow (latent chunks
//! are paced by the host at their transfer's rate before they are queued, and per client by the link: all transfers to
//! one client together at most [`LATENT_DOWN`] a second). The clients' queues together are bounded server-wide
//! ([`TOTAL_QUEUE_BYTES`], [`shed`]): the queue waiting longest is resynchronised, or its client sent away. Round net7b:
//! an item is one copy shared by every client's queue it goes to ([`Shared`]), and a frame sends all clients together
//! at most [`SEND_BUDGET`] ([`serve`]), the rest waiting in the queues.
// Docs/architecture/net-protocol.md §31

use core::time::Duration;
use std::sync::Arc;

use bevy_ecs::prelude::*;
use bevy_time::{Real, Time};
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{MessageReceiver, MessageSender, Transport};
use lightyear::transport::channel::ChannelKind;
use ssx_net_proto::scripts::{Assembler, Direction, LATENT_DOWN, LATENT_UP, Outgoing, QueueFull, ScriptItem};
use ssx_net_proto::{ProgressReport, ReportKind};
use std::collections::VecDeque;

use super::guard::{KickReason, Kicked, Leaving, kick, leave};
use super::session::PlayerSession;
use crate::protocol::{ScriptChannel, ScriptDown, ScriptUp, Wire};

/// A token bucket: `rate` a second, at most `burst` held.
#[derive(Clone, Copy, Debug)]
pub struct Bucket {
    tokens: f64,
    rate: f64,
    burst: f64,
    at: Option<Duration>,
}

impl Bucket {
    pub const fn new(rate: f64, burst: f64) -> Self {
        Self { tokens: burst, rate, burst, at: None }
    }

    /// Takes `n` tokens at `now`; false (nothing taken) when there are not enough.
    pub fn take(&mut self, now: Duration, n: f64) -> bool {
        let dt = self.at.map_or(0.0, |at| now.saturating_sub(at).as_secs_f64());
        self.at = Some(now);
        self.tokens = (self.tokens + dt * self.rate).min(self.burst);
        if self.tokens < n {
            return false;
        }
        self.tokens -= n;
        true
    }
}

/// Remote events (and latent starts) a player may send: FiveM's `netEventRate` (50 a second, a burst of 200).
pub const EVENTS: (f64, f64) = (50.0, 200.0);
/// Their bytes: FiveM's `netEventSize` (128 KiB a second, a burst of 384 KiB).
pub const BYTES: (f64, f64) = (128.0 * 1024.0, 384.0 * 1024.0);
/// Data writes: FiveM's state bag rate (75 a second, a burst of 125).
pub const WRITES: (f64, f64) = (75.0, 125.0);
/// The flood bound on every item, beyond which the player is sent away: FiveM's `netFloodRate` (75 a second, a
/// burst of 300); and on bytes, twice the bytes' bucket.
pub const FLOOD: (f64, f64) = (75.0, 300.0);
// PORT(choice): the byte flood bound is twice the byte bucket (256 KiB a second, a burst of 768 KiB); FiveM kicks for a
// full reliable buffer instead, MTA has no byte bound on events; tuning: the bytes of real gamemodes' client events (a
// scoreboard's, a map editor's) measured over a session; the original runs no mod scripts.
pub const BYTE_FLOOD: (f64, f64) = (2.0 * BYTES.0, 2.0 * BYTES.1);

/// The bytes a client's script channel may hold unacknowledged before the server waits: below the transport's 256 KiB
/// per channel (`crate::limits::MAX_UNACKED_BYTES`), which would end the connection.
pub const HELD_BYTES: usize = 192 * 1024;
/// Messages likewise (below `MAX_UNACKED_MESSAGES`' 256).
pub const HELD_MESSAGES: usize = 192;
/// What one client's queues hold at most (the host's outbox holds 16 MiB in all): beyond it the client is resynced
/// from a snapshot, and one that does not fit is sent away.
// PORT(choice): 16 MiB per client, the host's outbox bytes; the clients together are bounded by TOTAL_QUEUE_BYTES;
// tuning: the snapshots of real gamemodes' trees and a measured slow client; the original runs no mod scripts.
pub const QUEUE_BYTES: usize = 16 << 20;
/// What the clients' queues hold together at most: eight whole queues (counted per queue: an item the queues share
/// counts in each, so the memory they hold is at most this). A bound we set on the memory a server gives its clients'
/// script queues, so slow clients (a hostile set of them, or every client behind a hostile script's flood) cannot make
/// the server hold [`QUEUE_BYTES`] for each: past it [`shed`] resyncs or sends away the queue that has waited longest.
// PORT(choice): 128 MiB, eight whole queues (the measured honest runs hold kilobytes; 64 slow clients would hold 1 GiB
// without it); tuning: a server's resident memory under many slow clients against what an operator gives it; the
// original runs no mod scripts.
pub const TOTAL_QUEUE_BYTES: usize = 8 * QUEUE_BYTES;
/// The per-client latent rates (`ssx_net_proto::scripts::LATENT_DOWN` / `LATENT_UP`) as buckets: down, a second's
/// bytes; up, three seconds' (the bucket the client's host paces within, with room for chunks the network bunches).
pub const LATENT_DOWN_BUCKET: (f64, f64) = (LATENT_DOWN as f64, LATENT_DOWN as f64);
pub const LATENT_UP_BUCKET: (f64, f64) = (LATENT_UP as f64, 3.0 * LATENT_UP as f64);

// the shared items and the frame's budget (net7b)
/// An encoded item as the clients' queues hold it: one copy, shared by every client it goes to.
pub type Shared = Arc<[u8]>;

/// The wire bytes the script channel sends all clients together in one frame at most, shared out evenly among the
/// links with something to send, each within its window ([`serve`]); what does not fit waits in the queues.
// PORT(choice): 64 KiB a frame (1.9 MiB/s at 30 Hz). Sending is the world's work: under a hostile script's flood to 8
// clients on loopback (round net7b's trace) a KiB on the wire cost about 30 us of the frame (lightyear's packets,
// netcode's sealing, the UDP send: 4.6 ms a frame for about 140 wires), so 64 KiB costs about 2 ms of the 33.3 ms tick
// whatever the clients' count, where the clients' windows alone (192 KiB each per round trip) let 64 clients cost more
// than the tick; tuning: the cost per KiB on a real network card, and real gamemodes' traffic beside the rides; the
// original runs no mod scripts.
pub const SEND_BUDGET: usize = 64 << 10;

/// A claimed connection's script link.
#[derive(Component, Debug)]
#[require(super::watch::Heard)]
pub struct ScriptLink {
    /// The host's id of this client (`ssx_script::host::ClientId`), never reused within the server's run.
    pub client: u32,
    asm: Assembler,
    events: Bucket,
    bytes: Bucket,
    writes: Bucket,
    flood: Bucket,
    byte_flood: Bucket,
    out: Outgoing<Shared>,
    /// Items dropped over a bucket (a running count: the app hands its growth to the scripts, `onPlayerEventFlood`).
    pub dropped: u64,
    // scripts (net7): the per-client latent rates and the server-wide bound on the queues
    latent_down: Bucket,
    latent_up: Bucket,
    /// Since when the queue has held something (none: empty); the server-wide bound takes the longest waiting first.
    behind_since: Option<Duration>,
    /// The item bytes ever queued, and where the last snapshot (its join's or a resync's) ended among them: while the
    /// queue holds more than what was queued after it, part of the snapshot waits still — a resync would only queue
    /// it again, so the server-wide bound sends such a client away.
    pushed: u64,
    snapshot_end: Option<u64>,
    /// The riders' levels as they were last sent are in the queue or with the client (`super::watch`).
    pub(super) has_levels: bool,
}

impl ScriptLink {
    /// The link of the host's client `client`: empty, its buckets full (`on_session` makes one per claimed
    /// connection).
    pub fn new(client: u32) -> Self {
        Self {
            client,
            asm: Assembler::default(),
            events: Bucket::new(EVENTS.0, EVENTS.1),
            bytes: Bucket::new(BYTES.0, BYTES.1),
            writes: Bucket::new(WRITES.0, WRITES.1),
            flood: Bucket::new(FLOOD.0, FLOOD.1),
            byte_flood: Bucket::new(BYTE_FLOOD.0, BYTE_FLOOD.1),
            out: Outgoing::new(QUEUE_BYTES),
            dropped: 0,
            latent_down: Bucket::new(LATENT_DOWN_BUCKET.0, LATENT_DOWN_BUCKET.1),
            latent_up: Bucket::new(LATENT_UP_BUCKET.0, LATENT_UP_BUCKET.1),
            behind_since: None,
            pushed: 0,
            snapshot_end: None,
            has_levels: false,
        }
    }

    /// An encoded item queued for the client at `now` (`latent`: a latent chunk's bytes, paced per client); refused
    /// when the queue is full.
    pub fn queue(&mut self, item: Shared, latent: usize, now: Duration) -> Result<(), QueueFull> {
        let was_empty = self.out.is_empty();
        let n = item.len() as u64;
        self.out.push_paced(item, latent)?;
        self.pushed += n;
        if was_empty {
            self.behind_since = Some(now);
        }
        Ok(())
    }

    /// The client's snapshot (its join's or a resync's) in place of everything waiting.
    pub fn queue_snapshot(&mut self, items: &[Shared], now: Duration) -> Result<(), QueueFull> {
        self.clear();
        for item in items {
            self.queue(Arc::clone(item), 0, now)?;
        }
        self.snapshot_end = Some(self.pushed);
        Ok(())
    }

    /// Part of the client's last snapshot still waits in its queue.
    pub fn holds_snapshot(&self) -> bool {
        self.snapshot_end.is_some_and(|end| self.held() as u64 > self.pushed - end)
    }

    /// Wire messages of at most `budget` bytes from the queue, a latent chunk only as the client's latent rate down
    /// allows at `now` (it waits at the front, the items behind it with it); whether one waited.
    pub fn take_wires(&mut self, budget: usize, now: Duration) -> (Vec<Vec<u8>>, bool) {
        let mut waited = false;
        let latent = &mut self.latent_down;
        let wires = self.out.take_paced(budget, &mut |bytes| {
            let ok = latent.take(now, bytes as f64);
            waited |= !ok;
            ok
        });
        if self.out.is_empty() {
            self.behind_since = None;
            self.snapshot_end = None;
        }
        (wires, waited)
    }

    /// Everything waiting for the client dropped (a resync replaces it; an item half sent is finished).
    pub fn clear(&mut self) {
        self.out.clear();
        if self.out.is_empty() {
            self.behind_since = None;
        }
        self.snapshot_end = None;
        self.has_levels = false;
    }

    /// Bytes waiting.
    pub fn held(&self) -> usize {
        self.out.held()
    }
}

/// The items clients sent this frame (taken by the app every frame), with the host client id of each.
#[derive(Resource, Default)]
pub struct ScriptInbox(pub Vec<(u32, ScriptItem)>);

/// The script links that began and ended this frame (taken by the app every frame): (link, host client id, the
/// player's name), and (host client id, why it ended).
#[derive(Resource, Default)]
pub struct ScriptSessions {
    pub joined: Vec<(Entity, u32, String)>,
    pub left: Vec<(u32, String)>,
    next: u32,
}

/// A rider's report the instance took (not stale, not dropped), for the server's scripts' engine events
/// (`onRiderCheckpoint`, `onRiderFinish`): read by the app, never by the simulation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportEvent {
    pub link: Entity,
    pub instance: u16,
    pub round: u16,
    pub kind: ReportKind,
    pub split: Option<u8>,
    pub clock_ms: u32,
    pub points: u32,
}

/// The reports taken since the app last looked (the oldest dropped past [`MAX_REPORTS`], counted).
#[derive(Resource, Default)]
pub struct ScriptReports {
    pub events: VecDeque<ReportEvent>,
    pub dropped: u64,
}

/// Reports kept for the app at most: a bound on what clients' reports can make the server hold, not a measure of
/// anything — 4 096 is a report from each of 64 riders at every split of 64 frames, while the app takes them every
/// frame (beyond it the oldest go, counted).
pub const MAX_REPORTS: usize = 4096;

/// A taken report noted for the scripts (`instance::handle`).
pub(super) fn note_report(commands: &mut Commands, link: Entity, r: &ProgressReport) {
    let e = ReportEvent {
        link,
        instance: r.instance,
        round: r.round,
        kind: r.kind,
        split: r.split,
        clock_ms: r.clock_ms,
        points: r.points,
    };
    commands.queue(move |w: &mut World| {
        if let Some(mut reports) = w.get_resource_mut::<ScriptReports>() {
            if reports.events.len() >= MAX_REPORTS {
                reports.events.pop_front();
                reports.dropped += 1;
            }
            reports.events.push_back(e);
        }
    });
}

/// What the scripts' channels saw.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct ScriptNetStats {
    pub wires_received: u64,
    pub items_received: u64,
    /// Items dropped over a player's event, byte or write bucket.
    pub dropped: u64,
    pub floods: u64,
    pub malformed: u64,
    pub wires_sent: u64,
    pub bytes_sent: u64,
    // scripts (net7)
    /// Frames a client's queue waited at a latent chunk for its per-client rate.
    pub latent_waits: u64,
    /// A client's latent chunks past its rate up (dropped: its host paces within it, so a correct client sends none).
    pub latent_over: u64,
    // the frame's budget (net7b)
    /// Frames in which [`SEND_BUDGET`] held a link back (it took its share, had room and still held items).
    pub budget_frames: u64,
}

impl ScriptNetStats {
    /// The console's line.
    pub fn line(&self) -> String {
        format!(
            "script channel: {} wire messages / {} items received, {} dropped over the buckets, {} floods, {} \
             malformed; {} wire messages / {} bytes sent ({} frames the frame's budget held a client back); latent: \
             {} frames a queue waited for its client's rate, {} chunks past a client's rate up",
            self.wires_received,
            self.items_received,
            self.dropped,
            self.floods,
            self.malformed,
            self.wires_sent,
            self.bytes_sent,
            self.budget_frames,
            self.latent_waits,
            self.latent_over
        )
    }
}

/// A claimed connection: its script link and the app told.
pub(super) fn on_session(
    trigger: On<Add<PlayerSession>>,
    sessions: Query<&PlayerSession>,
    mut book: ResMut<ScriptSessions>,
    mut commands: Commands,
) {
    let Ok(session) = sessions.get(trigger.entity) else { return };
    book.next = book.next.wrapping_add(1).max(1);
    let client = book.next;
    commands.entity(trigger.entity).insert(ScriptLink::new(client));
    book.joined.push((trigger.entity, client, session.name.clone()));
}

/// A script link that went (its connection ended): the app told why.
pub(super) fn on_link_removed(
    trigger: On<Remove<ScriptLink>>,
    links: Query<(&ScriptLink, Option<&Leaving>, Option<&Kicked>)>,
    mut book: ResMut<ScriptSessions>,
) {
    let Ok((link, leaving, kicked)) = links.get(trigger.entity) else { return };
    let why = match (leaving, kicked) {
        (Some(l), _) => format!("{:?}: {}", l.reason, l.text),
        (None, Some(k)) => format!("{:?}", k.0),
        (None, None) => "left".to_string(),
    };
    book.left.push((link.client, why));
}

type Reading<'a> = (Entity, &'a mut MessageReceiver<Wire<ScriptUp>>, &'a mut ScriptLink, &'a mut super::watch::Heard);
type Listening = (With<ClientOf>, Without<Kicked>, Without<Leaving>);

/// Every frame's script messages from the clients: assembled, decoded, bucketed, handed to the app.
pub(super) fn receive(
    mut links: Query<Reading, Listening>,
    time: Res<Time<Real>>,
    mut inbox: ResMut<ScriptInbox>,
    mut stats: ResMut<ScriptNetStats>,
    mut commands: Commands,
) {
    let now = time.elapsed();
    for (entity, mut receiver, mut link, mut heard) in &mut links {
        let link = &mut *link;
        'wires: for wire in receiver.receive() {
            stats.wires_received += 1;
            let items = match link.asm.take(wire.bytes()) {
                Ok(items) => items,
                Err(_) => {
                    stats.malformed += 1;
                    kick(&mut commands, entity, KickReason::MalformedScript);
                    break;
                }
            };
            for bytes in items {
                let Ok(item) = ScriptItem::decode(&bytes, Direction::ToServer) else {
                    stats.malformed += 1;
                    kick(&mut commands, entity, KickReason::MalformedScript);
                    break 'wires;
                };
                stats.items_received += 1;
                let size = bytes.len() as f64;
                if !link.flood.take(now, 1.0) || !link.byte_flood.take(now, size) {
                    stats.floods += 1;
                    leave(&mut commands, entity, KickReason::ScriptFlood, "too many script messages", now);
                    break 'wires;
                }
                let write = matches!(item.body, ssx_net_proto::scripts::ScriptBody::DataWrite { .. });
                // scripts (net7): a latent chunk within the client's rate up (its host paces within it)
                if let ssx_net_proto::scripts::ScriptBody::LatentChunk { bytes, .. } = &item.body
                    && !link.latent_up.take(now, bytes.len() as f64)
                {
                    stats.latent_over += 1;
                    stats.dropped += 1;
                    link.dropped += 1;
                    continue;
                }
                let passed = link.bytes.take(now, size)
                    && (!item.body.is_event() || link.events.take(now, 1.0))
                    && (!write || link.writes.take(now, 1.0));
                if !passed {
                    stats.dropped += 1;
                    link.dropped += 1;
                    continue;
                }
                // (a player's own word to the server: no script's)
                if let Some(said) = ssx_net_proto::watch::Said::of(&item) {
                    heard.hear(said);
                    continue;
                }
                inbox.0.push((link.client, item));
            }
        }
    }
}

/// The messages of a link being ended are dropped (lightyear would otherwise warn of unread messages).
pub(super) fn drop_leaving(mut leaving: Query<&mut MessageReceiver<Wire<ScriptUp>>, With<Leaving>>) {
    for mut receiver in &mut leaving {
        receiver.receive().for_each(drop);
    }
}

type Sending<'a> = (&'a mut ScriptLink, &'a mut MessageSender<Wire<ScriptDown>>, &'a Transport);

/// Every frame: what the app queued for each client, as far as the channel's unacknowledged messages and bytes allow,
/// for latent chunks the client's latent rate, and all clients together the frame's budget ([`serve`]); each frame
/// another client is served first (`turn`: the client after the last frame's first).
pub(super) fn send(
    mut links: Query<Sending, Listening>,
    time: Res<Time<Real>>,
    mut stats: ResMut<ScriptNetStats>,
    mut turn: Local<u32>,
) {
    let now = time.elapsed();
    let kind = ChannelKind::of::<ScriptChannel>();
    let mut ready: Vec<_> = links
        .iter_mut()
        .filter_map(|(link, sender, transport)| {
            if link.out.is_empty() {
                return None;
            }
            let (n, b) = transport.channel_send(kind).and_then(|c| c.reliable_held()).unwrap_or((0, 0));
            (n < HELD_MESSAGES).then(|| (link, sender, HELD_BYTES.saturating_sub(b)))
        })
        .collect();
    if ready.is_empty() {
        return;
    }
    // the frame's budget (net7b)
    ready.sort_unstable_by_key(|(l, ..)| l.client);
    let clients: Vec<u32> = ready.iter().map(|(l, ..)| l.client).collect();
    let (first, next) = first_served(&clients, *turn);
    *turn = next;
    ready.rotate_left(first);
    let mut views: Vec<(&mut ScriptLink, usize)> = ready.iter_mut().map(|(l, _, room)| (&mut **l, *room)).collect();
    let (served, limited) = serve(&mut views, SEND_BUDGET, now);
    drop(views);
    stats.budget_frames += u64::from(limited);
    for ((_, sender, _), Served { wires, waited }) in ready.iter_mut().zip(served) {
        // scripts (net7): a latent chunk waits at the queue's front for the client's latent rate
        if waited {
            stats.latent_waits += 1;
        }
        for w in wires {
            stats.wires_sent += 1;
            stats.bytes_sent += w.len() as u64;
            sender.send::<ScriptChannel>(Wire::from_raw(w));
        }
    }
}

// the frame's budget (net7b)
/// Where a frame's serving starts among the links in client order (`clients`, sorted), and the next frame's turn: the
/// first client at or after `turn` (after the last, the first), so each frame the next client goes first.
fn first_served(clients: &[u32], turn: u32) -> (usize, u32) {
    let first = clients.iter().position(|&c| c >= turn).unwrap_or(0);
    (first, clients.get(first).map_or(0, |c| c.wrapping_add(1)))
}

/// What a link took in a frame: its wires, and whether a latent chunk waited for the client's rate.
#[derive(Debug)]
pub struct Served {
    pub wires: Vec<Vec<u8>>,
    pub waited: bool,
}

/// One frame's sending: `ready` holds each link with something queued and its window's room, in serving order; each
/// takes an even share of the budget left, within its room, and what a share leaves goes to the links after it, so the
/// wires together never pass `budget`. What each link took; whether the budget held a link back (its share below its
/// room, no latent chunk waited and it still holds items).
pub fn serve(ready: &mut [(&mut ScriptLink, usize)], budget: usize, now: Duration) -> (Vec<Served>, bool) {
    let mut left = budget;
    let mut limited = false;
    let n = ready.len();
    let mut out = Vec::with_capacity(n);
    for (i, (link, room)) in ready.iter_mut().enumerate() {
        let share = left / (n - i);
        let take = share.min(*room);
        let (wires, waited) = link.take_wires(take, now);
        left -= wires.iter().map(Vec::len).sum::<usize>().min(left);
        limited |= take < *room && !waited && !link.out.is_empty();
        out.push(Served { wires, waited });
    }
    (out, limited)
}

// scripts (net7)
/// What the server-wide bound on the clients' queues did to one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shed {
    /// Its queue cleared: its snapshot replaces what it missed (with the scripts' next answer).
    Resync,
    /// Its queue held its own snapshot still (a resync would only queue it again): it is sent away
    /// (`KickReason::ScriptBacklog`), its queue cleared.
    SendAway,
}

/// The server-wide bound ([`TOTAL_QUEUE_BYTES`] as `budget`): while the clients' queues together hold more, the queue
/// that has waited longest is cleared — resynced, or its client sent away when it holds its own snapshot still. Each
/// queue at most once a call (an item half sent stays: a queue may not shrink to nothing). What it did, in order.
pub fn shed(links: &mut [(u32, &mut ScriptLink)], budget: usize) -> Vec<(u32, Shed)> {
    let mut total: usize = links.iter().map(|(_, l)| l.held()).sum();
    let mut did: Vec<(u32, Shed)> = Vec::new();
    while total > budget {
        let next = links
            .iter()
            .enumerate()
            .filter(|(_, (c, l))| l.held() > 0 && !did.iter().any(|(d, _)| d == c))
            .min_by_key(|(_, (c, l))| (l.behind_since, *c))
            .map(|(i, _)| i);
        let Some(i) = next else { break };
        let (client, link) = &mut links[i];
        let what = if link.holds_snapshot() { Shed::SendAway } else { Shed::Resync };
        let before = link.held();
        link.clear();
        total -= before - link.held();
        did.push((*client, what));
    }
    did
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bucket gives its burst at once, then its rate.
    #[test]
    fn a_bucket_gives_its_burst_then_its_rate() {
        let mut b = Bucket::new(50.0, 200.0);
        let t = Duration::from_secs(1);
        assert_eq!((0..250).filter(|_| b.take(t, 1.0)).count(), 200);
        assert_eq!((0..100).filter(|_| b.take(t + Duration::from_secs(1), 1.0)).count(), 50);
    }

    // scripts (net7)
    /// Premise of the server-wide bound: past the budget the queue that has waited longest goes first — resynced, or
    /// its client sent away when it holds its own snapshot still — until the queues fit; within the budget nothing
    /// is touched, and an empty queue is never chosen.
    #[test]
    fn the_queues_past_the_budget_lose_the_longest_waiting_first() {
        let s = Duration::from_secs;
        let item = |n: usize| -> Shared { vec![7u8; n].into() };
        let (mut a, mut b, mut c, mut d) =
            (ScriptLink::new(1), ScriptLink::new(2), ScriptLink::new(3), ScriptLink::new(4));
        a.queue(item(40_000), 0, s(3)).unwrap();
        b.queue_snapshot(&[item(40_000)], s(1)).unwrap();
        c.queue(item(40_000), 0, s(2)).unwrap();
        let budget = 100_000;
        let mut links = [(1, &mut a), (2, &mut b), (3, &mut c), (4, &mut d)];
        assert!(shed(&mut links, 120_000).is_empty(), "within the budget");
        assert_eq!(shed(&mut links, budget), vec![(2, Shed::SendAway)], "the oldest holds its snapshot");
        assert_eq!(b.held(), 0);
        let mut links = [(1, &mut a), (2, &mut b), (3, &mut c), (4, &mut d)];
        assert_eq!(shed(&mut links, 50_000), vec![(3, Shed::Resync)], "then the next oldest, resynced");
        let mut links = [(1, &mut a), (2, &mut b), (3, &mut c), (4, &mut d)];
        assert_eq!(shed(&mut links, 0), vec![(1, Shed::Resync)], "an empty queue is never chosen");
        assert_eq!((a.held(), c.held(), d.held()), (0, 0, 0));
        // a snapshot sent while items queued after it wait: resynced, not sent away
        d.queue_snapshot(&[item(500)], s(4)).unwrap();
        d.queue(item(40_000), 0, s(5)).unwrap();
        assert!(d.holds_snapshot());
        let (wires, _) = d.take_wires(600, s(6));
        assert!(!wires.is_empty() && !d.holds_snapshot() && d.held() > 39_000, "{}", d.held());
        let mut links = [(4, &mut d)];
        assert_eq!(shed(&mut links, 0), vec![(4, Shed::Resync)]);
    }

    /// A latent chunk waits for the client's rate: a second's bytes go at once, the next chunk after its time.
    #[test]
    fn latent_chunks_wait_for_the_clients_rate() {
        let mut l = ScriptLink::new(1);
        let chunk = 64 << 10;
        let n = LATENT_DOWN as usize / chunk + 2;
        for _ in 0..n {
            l.queue(vec![1u8; chunk + 20].into(), chunk, Duration::ZERO).unwrap();
        }
        let now = Duration::from_secs(10);
        let (wires, waited) = l.take_wires(usize::MAX, now);
        let sent: usize = wires.iter().map(Vec::len).sum();
        let whole = LATENT_DOWN as usize / chunk;
        assert!(waited && sent > whole * chunk && sent < (whole + 1) * (chunk + 1024), "{sent}");
        let (wires, waited) = l.take_wires(usize::MAX, now + Duration::from_millis(50));
        assert!(!wires.is_empty() && waited && l.held() > 0, "the last chunk waits its time");
    }

    // the frame's budget (net7b)
    /// Premise of the frame's budget: a frame's wires never pass it; each link takes an even share of what is left,
    /// within its window; a share a link cannot use (a nearly full window, a short queue) goes to the links after it;
    /// with every client of a full server waiting, each still gets a wire a frame.
    #[test]
    fn a_frame_sends_its_budget_shared_out_evenly() {
        let now = Duration::from_secs(1);
        let big: Shared = vec![1u8; 60_000].into();
        let mut links: Vec<ScriptLink> = (1..=4).map(ScriptLink::new).collect();
        for l in &mut links[..3] {
            (0..4).for_each(|_| l.queue(Arc::clone(&big), 0, now).unwrap());
        }
        links[3].queue(vec![2u8; 300].into(), 0, now).unwrap();
        let rooms = [HELD_BYTES, 2_000, HELD_BYTES, HELD_BYTES];
        let mut ready: Vec<(&mut ScriptLink, usize)> = links.iter_mut().zip(rooms).collect();
        let (served, limited) = serve(&mut ready, SEND_BUDGET, now);
        let sent: Vec<usize> = served.iter().map(|s| s.wires.iter().map(Vec::len).sum()).collect();
        // a quarter; the window's 2 000; a half of the rest (what the second left included); the short item and its
        // piece's 3-byte header
        assert_eq!(sent, [16_384, 2_000, 23_576, 303]);
        assert!(limited, "the first link took its share and holds more");
        // 64 clients (a full server) all waiting: one 1 KiB wire each, the budget exactly
        let mut links: Vec<ScriptLink> = (1..=64).map(ScriptLink::new).collect();
        links.iter_mut().for_each(|l| l.queue(Arc::clone(&big), 0, now).unwrap());
        let mut ready: Vec<(&mut ScriptLink, usize)> = links.iter_mut().map(|l| (l, HELD_BYTES)).collect();
        let (served, _) = serve(&mut ready, SEND_BUDGET, now);
        assert!(served.iter().all(|s| s.wires.len() == 1 && s.wires[0].len() == 1024));
        // the item is one copy, whatever the queues holding it
        assert_eq!(Arc::strong_count(&big), 1 + 3 * 4 + 64);
    }

    /// Premise of the frames' fairness: each frame the next client goes first, every one in turn, a client that
    /// joins or leaves between frames included.
    #[test]
    fn each_frame_the_next_client_is_served_first() {
        let mut turn = 0;
        let mut firsts = Vec::new();
        for _ in 0..4 {
            let (first, next) = first_served(&[3, 5, 9], turn);
            firsts.push([3, 5, 9][first]);
            turn = next;
        }
        assert_eq!(firsts, [3, 5, 9, 3]);
        // client 5 left and 7 joined: after 3 comes 7
        assert_eq!(first_served(&[3, 7, 9], 4), (1, 8));
        assert_eq!(first_served(&[u32::MAX], 0), (0, 0));
    }
}
