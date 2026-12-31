// world (modworld1)
//! The server scripts' world orders applied by the instances (round modworld1, G15 *world*, `scripting.md` §16.13):
//! the app hands each order of its scripts' answers to [`WorldInbox`]; every frame each is checked again against the
//! instance (`ssx_gameplay::instance::world`: the rider's level up, its part in the round, the round's state) and the
//! rider's link (still in that instance, its last order followed), then applied — the rider told
//! (`ServerControl::Place`, `Freeze`, `Character`, `Moved`), the round formed, an instance made or taken down, the
//! scene's entity changed (`InstanceScene`, in the instance's room: its riders get it, a late joiner the state). Each
//! order's outcome goes to [`WorldLog`] with its reason; an order the client carries out (a placement, a character, a
//! move) waits for the client's answer (`ClientControl::Answered`, [`Answering`]), which is its outcome — carried out,
//! or refused with the client's reason — or for the client's leave.
// Docs/architecture/net-protocol.md §34

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use bevy_ecs::prelude::*;
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{LocalTimeline, MessageSender, RoomAllocator, Rooms};
use ssx_gameplay::instance::props::PropShape;
use ssx_gameplay::instance::{Placed, Progress, Unanswered};
use ssx_net_proto::props::PropTransform;
use ssx_net_proto::scene::{SceneField, SceneValue};
use ssx_net_proto::{Answer, Followed, Ordered, Placement, ServerControl};

use super::guard::{KickReason, Kicked, Leaving, leave};
use super::instance::{Following, Holds, InstanceSetup, Instances, PlacedIn, PlayerEntity, make};
use super::relay::RiderLink;
use super::scripts::ScriptLink;
use super::time::{JITTER_MARGIN_TICKS, LinkTime};
use super::validation::{Input, ValidationConfig, ValidationInbox};
use super::{Lobby, ServerStats};
use crate::protocol::{ControlChannel, Wire};
use crate::roster::{InInstance, InstanceProps, InstanceScene, PlayerState};

/// A scene change.
#[derive(Clone, Debug, PartialEq)]
pub enum SceneCommand {
    /// The package's entry of the value's field (its newest on top).
    Set(SceneValue),
    /// The package's entry of `field` taken back, blended out over `blend` s.
    Clear { field: SceneField, blend: f32 },
}

/// What a script ordered (`ssx_script::host::server::world::WorldKind`, its client named by its link).
#[derive(Clone, Debug, PartialEq)]
pub enum WorldCommand {
    /// `spawnRider` (at a place) or `respawnRider` (`Placement::Restart`) of the rider of `link` in `instance`.
    Place {
        link: Entity,
        instance: u16,
        placement: Placement,
    },
    Freeze {
        link: Entity,
        instance: u16,
        frozen: bool,
    },
    /// `setRiderCharacter`: a character's content id the session has.
    Character {
        link: Entity,
        instance: u16,
        character: String,
    },
    /// `startCountdown` of `instance`'s round `round`.
    Countdown {
        instance: u16,
        round: u16,
    },
    /// `createInstance`, its levels checked by the app (`server.toml`'s rules).
    Create {
        id: u16,
        setup: InstanceSetup,
    },
    /// `setPlayerInstance`.
    Move {
        link: Entity,
        to: u16,
    },
    Scene {
        instance: u16,
        change: SceneCommand,
    },
    // props (modprops1)
    /// `createProp`, `moveProp`, `removeProp` of the package's prop `key` (its element) in `instance`.
    Prop {
        instance: u16,
        key: u64,
        change: PropCommand,
    },
    /// The package stopped: its scene entries taken back, its props removed, the instances it made taken down.
    Withdraw,
}

// props (modprops1)
/// A prop order: a placement of an object whose collision the app resolved from the session's content, a move, a
/// removal.
#[derive(Clone, Debug, PartialEq)]
pub enum PropCommand {
    Create { object: String, shape: Arc<PropShape>, transform: PropTransform },
    Move { transform: PropTransform },
    Remove,
}

/// Collision triangles of one package's live props in every instance together, and of every package's.
// PORT(choice): 65 536 a package (two instances' worth, `ssx_gameplay::instance::props::MAX_INSTANCE_PROP_TRIANGLES`),
// 262 144 together (eight instances' worth); the validation replays each instance's props for its riders' runs; the
// console had no scripts.
pub const MAX_PACKAGE_PROP_TRIANGLES: usize = 65_536;
pub const MAX_PROP_TRIANGLES: usize = 262_144;
/// Ticks an order of a prop takes effect after the server's tick at least, and at most: its instance's clients get it
/// before their steps reach that tick (the largest one-way time on their links, lightyear's jitter margin and these
/// ticks more).
// PORT(choice): 2 ticks more, at most 30 (1 s): the server applies the order in its frame and replicates it at that
// frame's send, a client sets its collision before its next step; a client whose link is slower takes the prop in late
// (its own collision, which the validation's horizon allows for); the console had no scripts.
pub const PROP_LEAD_TICKS: f64 = 2.0;
pub const MAX_PROP_LEAD_TICKS: u32 = 30;

impl WorldCommand {
    /// The call's name in the log.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Place { placement: Placement::Restart, .. } => "respawnRider",
            Self::Place { .. } => "spawnRider",
            Self::Freeze { .. } => "freezeRider",
            Self::Character { .. } => "setRiderCharacter",
            Self::Countdown { .. } => "startCountdown",
            Self::Create { .. } => "createInstance",
            Self::Move { .. } => "setPlayerInstance",
            Self::Scene { change: SceneCommand::Set(v), .. } => match v.field() {
                SceneField::Lighting => "setLighting",
                SceneField::Sky => "setSky",
                SceneField::Weather => "setWeather",
                SceneField::PostFx => "setPostFx",
            },
            Self::Scene { change: SceneCommand::Clear { field, .. }, .. } => match field {
                SceneField::Lighting => "setLighting",
                SceneField::Sky => "setSky",
                SceneField::Weather => "setWeather",
                SceneField::PostFx => "setPostFx",
            },
            Self::Prop { change, .. } => match change {
                PropCommand::Create { .. } => "createProp",
                PropCommand::Move { .. } => "moveProp",
                PropCommand::Remove => "removeProp",
            },
            Self::Withdraw => "the package's stop",
        }
    }

    // props (modprops1)
    /// The prop the order names.
    pub fn prop(&self) -> Option<u64> {
        match self {
            Self::Prop { key, .. } => Some(*key),
            _ => None,
        }
    }
}

/// An order of a package.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldOrder {
    pub package: String,
    pub command: WorldCommand,
}

/// The scripts' orders the app handed over, applied in the next frame's [`apply`] in their order.
#[derive(Resource, Default)]
pub struct WorldInbox(pub Vec<WorldOrder>);

/// One order's outcome: its package and call, what it did or why it was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldEvent {
    pub package: String,
    pub call: &'static str,
    pub refused: bool,
    pub text: String,
    /// The player the order named, as its scripts know it (its link's script client; none: the order named no player,
    /// the link was gone, or the server runs no scripts), and the instance (a move's: the one it moves to).
    pub client: Option<u32>,
    pub instance: Option<u16>,
    /// The order's outcome for its scripts: not an order sent to the client to carry out (its answer, or its leave, is
    /// its outcome: an event of its own) nor a package's stop.
    pub settles: bool,
    // props (modprops1)
    /// The prop a prop order named (its element).
    pub prop: Option<u64>,
}

/// What the server keeps of an order its client is to answer: the package and call it came from, the player and
/// instance it named, whether the scripts are told its outcome (a forced move — its instance taken down by the
/// package's stop — is only logged).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Awaiting {
    pub package: String,
    pub call: &'static str,
    pub client: Option<u32>,
    pub instance: Option<u16>,
    pub reported: bool,
}

/// The orders a rider's client is to answer, in their order (`ssx_gameplay::instance::Unanswered`): every rider's link
/// has it (`RiderLink` requires it); its client answers each once, and a link that goes resolves the rest as refused
/// ("the player left").
#[derive(Component, Clone, Debug, Default)]
pub struct Answering(pub Unanswered<Awaiting>);

/// The rooms of the instances the scripts' packages took down, each given to the next instance a script makes:
/// lightyear's `RoomAllocator` counts its rooms up to `u16::MAX` and never takes one back (it panics past it), so the
/// rooms a server allocates stay the lobby's, the configuration's and the most script instances alive at once (the
/// host's cap). A room is free once its instance's entities are despawned and its riders' links are out of it (moved,
/// or put in the lobby room alone when sent away) — all in the frame that took the instance down.
#[derive(Resource, Default)]
pub struct FreeRooms(Vec<lightyear::prelude::RoomId>);

/// The orders' outcomes the dedicated server logs (bounded for an app that does not take them).
#[derive(Resource, Default)]
pub struct WorldLog {
    pub events: VecDeque<WorldEvent>,
}

/// Events the log keeps for an app that does not take them: the oldest go first.
// PORT(choice): 1 024 events, as the validation's log (the dedicated server drains it every frame; a test app keeps
// the newest); the console had no scripts.
const MAX_WORLD_LOG: usize = 1024;

impl WorldLog {
    fn push(&mut self, event: WorldEvent) {
        if self.events.len() == MAX_WORLD_LOG {
            self.events.pop_front();
        }
        self.events.push_back(event);
    }

    /// An awaited order's outcome: its client's answer, or the link's leave (`refusal` the reason).
    fn resolve(&mut self, a: Awaiting, order: Ordered, refusal: Option<&str>) {
        let text = match refusal {
            None => format!("the player's client carried out its {}", order.name()),
            Some(why) => format!("the player's client did not carry out its {}: {why}", order.name()),
        };
        let event = WorldEvent {
            package: a.package,
            call: a.call,
            refused: refusal.is_some(),
            text,
            client: a.client,
            instance: a.instance,
            settles: a.reported,
            prop: None,
        };
        self.push(event);
    }
}

/// A client's answer to the front of its link's awaited orders, logged as that order's outcome. Refused (the caller
/// ends the link: a correct client answers each order once, in their order): an answer no order waits for, or one to
/// another order than the front's.
pub(super) fn answered(
    answering: Option<&mut Answering>,
    answer: &Answer,
    log: &mut WorldLog,
    stats: &mut ServerStats,
) -> Result<(), String> {
    let Some(q) = answering else { return Err("an answer from a link that rides no instance".into()) };
    let a = q.0.answer(answer).map_err(|e| e.0)?;
    stats.world_answered += 1;
    if answer.refusal.is_some() {
        stats.world_answer_refusals += 1;
    }
    log.resolve(a, answer.order, answer.refusal.as_deref());
    Ok(())
}

/// A rider's link that goes (its connection ended, or sent away): its awaited orders resolved as refused, in their
/// order, with why it left.
pub(super) fn on_answering_removed(
    trigger: On<Remove<Answering>>,
    mut links: Query<(&mut Answering, Option<&Leaving>, Option<&Kicked>)>,
    mut log: ResMut<WorldLog>,
) {
    let Ok((mut q, leaving, kicked)) = links.get_mut(trigger.entity) else { return };
    let why = match (leaving, kicked) {
        (Some(l), _) => format!("the player left before its client answered ({:?}: {})", l.reason, l.text),
        (None, Some(k)) => format!("the player left before its client answered ({:?})", k.0),
        (None, None) => "the player left before its client answered".to_string(),
    };
    let waiting: Vec<_> = q.0.take_all().collect();
    for (order, a) in waiting {
        log.resolve(a, order, Some(&why));
    }
}

/// A rider whose freeze its level left ended (`ssx_gameplay::instance::Instance::control`): told with
/// `Freeze { frozen: false }` after the `LevelLeft` it sent, so that a freeze sent before it is undone in order.
#[derive(Component)]
pub(super) struct FreezeEnded;

/// A re-run's rider said `Loaded` at its start again (`ssx_gameplay::instance::Accepted::rerun_start`): its run's
/// start (round, tick), told with `StartAt` to it alone.
#[derive(Component)]
pub(super) struct RerunStart(pub u16, pub u32);

/// Every frame, before the frame's sends: the re-runs' starts told to their riders.
pub(super) fn reruns_started(
    mut links: Query<(Entity, &RerunStart, &mut Sender), Reachable>,
    mut stats: ResMut<ServerStats>,
    mut commands: Commands,
) {
    for (link, &RerunStart(round, tick), mut sender) in &mut links {
        sender.send::<ControlChannel>(Wire::control(&ServerControl::StartAt { round, tick }));
        stats.starts_sent += 1;
        commands.entity(link).remove::<RerunStart>();
    }
}

/// Every frame, before the frame's sends: the riders whose freeze a level left ended told.
pub(super) fn freezes_ended(
    mut links: Query<(Entity, &mut Sender), (With<FreezeEnded>, Reachable)>,
    mut commands: Commands,
) {
    for (link, mut sender) in &mut links {
        sender.send::<ControlChannel>(Wire::control(&ServerControl::Freeze { frozen: false }));
        commands.entity(link).remove::<FreezeEnded>();
    }
}

/// A rider's link an order reaches: its rider, instance, player entity, sender, the order it is to follow, the orders
/// it is to answer, its script client.
type WorldLink<'a> = (
    Entity,
    &'a mut RiderLink,
    &'a PlacedIn,
    Option<&'a PlayerEntity>,
    &'a mut Sender,
    Option<&'a Following>,
    (&'a mut Answering, Option<&'a ScriptLink>),
);
type Reachable = (With<ClientOf>, Without<Kicked>, Without<Leaving>);
/// A link's sender of the server's control messages.
type Sender = MessageSender<Wire<ServerControl>>;
type Links<'w, 's> = Query<'w, 's, WorldLink<'static>, Reachable>;
type Scenes<'w, 's> = Query<'w, 's, &'static mut InstanceScene>;

/// The world's view an order is applied in.
struct Apply<'a, 'lw, 'ls, 'sw, 'ss, 'cw, 'cs> {
    instances: &'a mut Instances,
    lobby: lightyear::prelude::RoomId,
    rooms: &'a mut RoomAllocator,
    free_rooms: &'a mut FreeRooms,
    validation: Option<&'a mut ValidationInbox>,
    validated: bool,
    holds: &'a mut Holds,
    links: &'a mut Links<'lw, 'ls>,
    scenes: &'a mut Scenes<'sw, 'ss>,
    commands: &'a mut Commands<'cw, 'cs>,
    /// The orders each link given one in this frame is to follow (its `Following` is inserted with the frame's
    /// commands).
    following: HashMap<Entity, VecDeque<Followed>>,
    /// The instance each link moved to in this frame (its `PlacedIn` is inserted with the frame's commands): the
    /// frame's later orders find the player there.
    moved: HashMap<Entity, u16>,
    now: u32,
    wall: std::time::Duration,
    // props (modprops1)
    /// The largest one-way time of each instance's links (ticks).
    one_way: HashMap<u16, f64>,
}

/// Every frame, before the frame's sends: the orders the app handed over, each applied or refused with its reason.
pub(super) fn apply(
    (mut inbox, instances): (ResMut<WorldInbox>, Option<ResMut<Instances>>),
    (lobby, mut rooms, mut free_rooms): (Res<Lobby>, ResMut<RoomAllocator>, ResMut<FreeRooms>),
    (timeline, time): (Res<LocalTimeline>, Res<bevy_time::Time<bevy_time::Real>>),
    (config, mut validation, mut holds): (
        Option<Res<ValidationConfig>>,
        Option<ResMut<ValidationInbox>>,
        ResMut<Holds>,
    ),
    (mut links, mut scenes, times): (Links, Scenes, Query<(&PlacedIn, &LinkTime), Reachable>),
    (mut log, mut stats): (ResMut<WorldLog>, ResMut<ServerStats>),
    mut commands: Commands,
) {
    let orders = std::mem::take(&mut inbox.0);
    let Some(mut instances) = instances else {
        for o in orders {
            stats.world_refused += 1;
            let (client, instance) = target(&links, &o.command);
            let (call, settles, prop) = (o.command.name(), o.command != WorldCommand::Withdraw, o.command.prop());
            let text = "this server runs no instances".to_string();
            log.push(WorldEvent { package: o.package, call, refused: true, text, client, instance, settles, prop });
        }
        return;
    };
    let mut a = Apply {
        instances: &mut instances,
        lobby: lobby.0,
        rooms: &mut rooms,
        free_rooms: &mut free_rooms,
        validation: validation.as_deref_mut(),
        validated: config.is_some(),
        holds: &mut holds,
        links: &mut links,
        scenes: &mut scenes,
        commands: &mut commands,
        following: HashMap::new(),
        moved: HashMap::new(),
        now: timeline.tick().0,
        wall: time.elapsed(),
        one_way: HashMap::new(),
    };
    for (placed, t) in &times {
        let w = a.one_way.entry(placed.0).or_insert(0.0);
        *w = w.max(t.one_way_max());
    }
    for o in orders {
        let call = o.command.name();
        let (client, instance) = target(a.links, &o.command);
        // an order the client carries out settles with its answer; a package's stop is no call's
        let answered = matches!(
            o.command,
            WorldCommand::Place { .. } | WorldCommand::Character { .. } | WorldCommand::Move { .. }
        );
        let reported = o.command != WorldCommand::Withdraw;
        let prop = o.command.prop();
        let (refused, text) = match a.order(&o.package, o.command) {
            Ok(t) => {
                stats.world_applied += 1;
                (false, t)
            }
            Err(t) => {
                stats.world_refused += 1;
                (true, t)
            }
        };
        let settles = reported && (refused || !answered);
        log.push(WorldEvent { package: o.package, call, refused, text, client, instance, settles, prop });
    }
}

/// The player an order names (its link's script client) and its instance (a move's: where it moves to).
fn target(links: &Links, command: &WorldCommand) -> (Option<u32>, Option<u16>) {
    let client = |link: &Entity| links.get(*link).ok().and_then(|l| l.6.1.map(|s| s.client));
    match command {
        WorldCommand::Place { link, instance, .. }
        | WorldCommand::Freeze { link, instance, .. }
        | WorldCommand::Character { link, instance, .. } => (client(link), Some(*instance)),
        WorldCommand::Countdown { instance, .. }
        | WorldCommand::Scene { instance, .. }
        | WorldCommand::Prop { instance, .. } => (None, Some(*instance)),
        WorldCommand::Create { id, .. } => (None, Some(*id)),
        WorldCommand::Move { link, to } => (client(link), Some(*to)),
        WorldCommand::Withdraw => (None, None),
    }
}

impl Apply<'_, '_, '_, '_, '_, '_, '_> {
    /// One order: what it did, or why the instance refused it.
    fn order(&mut self, package: &str, command: WorldCommand) -> Result<String, String> {
        let call = command.name();
        match command {
            WorldCommand::Place { link, instance, placement } => self.place(link, instance, placement, (package, call)),
            WorldCommand::Freeze { link, instance, frozen } => self.freeze(link, instance, frozen),
            WorldCommand::Character { link, instance, character } => {
                self.character(link, instance, character, (package, call))
            }
            WorldCommand::Countdown { instance, round } => {
                let s = self.instances.by_id_mut(instance).ok_or_else(|| gone(instance))?;
                s.instance.start_countdown(round, self.now).map_err(|e| e.0)?;
                Ok(format!("instance {instance}: round {round} forms now"))
            }
            WorldCommand::Create { id, setup } => self.create(package, id, setup),
            WorldCommand::Move { link, to } => {
                self.relocate(link, Some(to), (package, call)).map(|to| format!("moved to instance {to}"))
            }
            WorldCommand::Scene { instance, change } => self.scene(package, instance, change),
            WorldCommand::Prop { instance, key, change } => self.prop(package, instance, key, change),
            WorldCommand::Withdraw => Ok(self.withdraw(package)),
        }
    }

    /// The rider of `link` in `instance`: its number, the link's own checks (still there; for an order that starts
    /// its control messages over, its last such order followed).
    fn rider_in(&self, link: Entity, instance: u16, follows: bool) -> Result<u16, String> {
        let (_, rider, placed, _, _, following, _) =
            self.links.get(link).map_err(|_| "the player has left".to_string())?;
        let at = self.moved.get(&link).copied().unwrap_or(placed.0);
        if at != instance {
            return Err(format!("the player is in instance {at} now, not {instance}"));
        }
        let waiting = following.is_some_and(|f| !f.0.is_empty()) || self.following.contains_key(&link);
        if follows && waiting {
            return Err("the player has not followed the server's last re-run or move yet".into());
        }
        Ok(rider.rider().0)
    }

    fn send(&mut self, link: Entity, message: &ServerControl) {
        if let Ok((_, _, _, _, mut sender, _, _)) = self.links.get_mut(link) {
            sender.send::<ControlChannel>(Wire::control(message));
        }
    }

    /// Whether the link's client may be sent one more order to answer: a script's (`scripts`) within the scripts'
    /// bound, a forced move within the forced bound.
    fn may_await(&self, link: Entity, scripts: bool) -> Result<(), String> {
        let (_, _, _, _, _, _, (answering, _)) = self.links.get(link).map_err(|_| "the player has left".to_string())?;
        if scripts { answering.0.has_room() } else { answering.0.has_forced_room() }.map_err(|e| e.0)
    }

    /// The order sent to the link's client waits for its answer, with the package and call it came from (a package's
    /// stop: a forced move, whose outcome is only logged). Its room was checked before the order
    /// changed anything ([`Self::may_await`]); a push past the forced bound all the same sends the player away (its
    /// client answers nothing).
    fn await_answer(&mut self, link: Entity, order: Ordered, instance: u16, (package, call): (&str, &'static str)) {
        let reported = call != WorldCommand::Withdraw.name();
        let Ok((_, _, _, _, _, _, (mut answering, script))) = self.links.get_mut(link) else { return };
        let a = Awaiting {
            package: package.to_string(),
            call,
            client: script.map(|s| s.client),
            instance: Some(instance),
            reported,
        };
        if answering.0.push(order, a).is_err() {
            let text = "its client has not answered the server's orders";
            leave(self.commands, link, KickReason::ControlOrder, text, self.wall);
        }
    }

    /// The link's client is to follow `order` (its control messages before its `Followed` dropped; its held ones were
    /// sent before the order too).
    fn await_follow(&mut self, link: Entity, order: Followed) {
        self.holds.0.remove(&link);
        let waiting = match self.following.get_mut(&link) {
            Some(w) => w,
            None => {
                let now = self.links.get(link).ok().and_then(|l| l.5.map(|f| f.0.clone())).unwrap_or_default();
                self.following.entry(link).or_insert(now)
            }
        };
        waiting.push_back(order);
        let waiting = Following(waiting.clone());
        self.commands.entity(link).insert(waiting);
    }

    fn place(
        &mut self,
        link: Entity,
        instance: u16,
        placement: Placement,
        from: (&str, &'static str),
    ) -> Result<String, String> {
        placement.check().map_err(|e| e.to_string())?;
        let rider = self.rider_in(link, instance, true)?;
        self.may_await(link, true)?;
        let s = self.instances.by_id_mut(instance).ok_or_else(|| gone(instance))?;
        let round = s.instance.round();
        let at_start = placement == Placement::Restart;
        match s.instance.place(rider, at_start).map_err(|e| e.0)? {
            Placed::Free => {
                self.send(link, &ServerControl::Place { round, placement, rerun: false });
                self.await_answer(link, Ordered::Place, instance, from);
                Ok(format!("rider {rider} in instance {instance} placed (its client's answer awaited)"))
            }
            Placed::Rerun { round } => {
                self.send(link, &ServerControl::Place { round, placement, rerun: true });
                self.await_follow(link, Followed::Rerun);
                self.await_answer(link, Ordered::Place, instance, from);
                if let Some(v) = self.validation.as_deref_mut() {
                    v.0.push(Input::Rerun { rider });
                }
                Ok(format!(
                    "rider {rider}'s run of instance {instance}'s round {round} restarts at its start (its start the \
                     round's countdown after its Loaded there; its client's answer awaited)"
                ))
            }
        }
    }

    fn freeze(&mut self, link: Entity, instance: u16, frozen: bool) -> Result<String, String> {
        let rider = self.rider_in(link, instance, false)?;
        let s = self.instances.by_id_mut(instance).ok_or_else(|| gone(instance))?;
        let what = if frozen { "frozen" } else { "let go" };
        if !s.instance.freeze(rider, frozen).map_err(|e| e.0)? {
            return Ok(format!("rider {rider} in instance {instance} is {what} already"));
        }
        self.send(link, &ServerControl::Freeze { frozen });
        if let Some(v) = self.validation.as_deref_mut() {
            v.0.push(Input::Frozen { rider, link, frozen });
        }
        Ok(format!("rider {rider} in instance {instance} {what}"))
    }

    fn character(
        &mut self,
        link: Entity,
        instance: u16,
        character: String,
        from: (&str, &'static str),
    ) -> Result<String, String> {
        let rider = self.rider_in(link, instance, true)?;
        self.may_await(link, true)?;
        let s = self.instances.by_id(instance).ok_or_else(|| gone(instance))?;
        s.instance.may_change_character(rider).map_err(|e| e.0)?;
        let text = format!("rider {rider} in instance {instance} changes to {character} (its client's answer awaited)");
        self.send(link, &ServerControl::Character { character });
        self.await_answer(link, Ordered::Character, instance, from);
        Ok(text)
    }

    /// A script's instance made: its room, its entities, its level's rules asked for (a validated server's).
    fn create(&mut self, package: &str, id: u16, setup: InstanceSetup) -> Result<String, String> {
        if self.instances.by_id(id).is_some() {
            return Err(format!("instance {id} exists already"));
        }
        let room = self.free_rooms.0.pop().unwrap_or_else(|| self.rooms.allocate());
        let mut s = make(self.commands, (self.lobby, room), id, setup, self.now, Some(package.to_string()));
        if self.validated {
            s.instance.require_rules();
        }
        let text = format!("instance {id} made: {} on {}", s.instance.spec().mode.name(), s.instance.spec().level);
        self.instances.list.push(s);
        Ok(text)
    }

    /// The rider of `link` moved to instance `to` (none: the first of the configuration's with room, the instance it
    /// was in being taken down by the stop of `by`'s package): out of its old instance, into the new one's room, told
    /// with `Moved`, its client's answer awaited. Refused: the rider in it already, no such instance, no room there,
    /// its last re-run or move not followed, its client's answers behind (`Unanswered`'s bounds).
    fn relocate(&mut self, link: Entity, to: Option<u16>, by: (&str, &'static str)) -> Result<u16, String> {
        let (_, rider, placed, ..) = self.links.get(link).map_err(|_| "the player has left".to_string())?;
        let (rider, from) = (rider.rider().0, self.moved.get(&link).copied().unwrap_or(placed.0));
        if to.is_some() {
            self.rider_in(link, from, true)?;
        }
        self.may_await(link, to.is_some())?;
        let candidates: Vec<usize> = match to {
            Some(to) if to == from => return Err(format!("the player is in instance {to} already")),
            Some(to) => vec![self.instances.list.iter().position(|s| s.instance.id() == to).ok_or_else(|| gone(to))?],
            None => (0..self.instances.list.len())
                .filter(|&k| self.instances.list[k].made_by.is_none() && self.instances.list[k].instance.id() != from)
                .collect(),
        };
        let mut why = String::from("no instance of the configuration has room");
        let mut taken = None;
        for k in candidates {
            match self.instances.list[k].instance.admit(rider) {
                Ok(()) => {
                    taken = Some(k);
                    break;
                }
                Err(e) => why = format!("instance {}: {e:?}", self.instances.list[k].instance.id()),
            }
        }
        let k = taken.ok_or(why)?;
        if let Some(old) = self.instances.by_id_mut(from) {
            let watches = old.instance.watches(rider);
            old.instance.leave(rider);
            if watches {
                self.instances.list[k].instance.watch(rider, true);
            }
        }
        let (to, room) = (self.instances.list[k].instance.id(), self.instances.list[k].room);
        let status = self.instances.list[k].instance.status(rider).unwrap_or(Progress::Joined.status());
        if let Some(v) = self.validation.as_deref_mut() {
            v.0.push(Input::Gone { rider });
        }
        if let Ok((_, mut r, _, player, _, _, _)) = self.links.get_mut(link) {
            r.restart_track();
            if let Some(p) = player {
                self.commands.entity(p.0).insert((InInstance(to), PlayerState(status)));
            }
        }
        let rooms = Rooms::from([self.lobby, room].into_iter());
        self.commands.entity(link).insert((rooms, PlacedIn(to)));
        self.moved.insert(link, to);
        self.send(link, &ServerControl::Moved { rider, instance: to });
        self.await_follow(link, Followed::Moved);
        self.await_answer(link, Ordered::Move, to, by);
        Ok(to)
    }

    fn scene(&mut self, package: &str, instance: u16, change: SceneCommand) -> Result<String, String> {
        let s = self.instances.by_id_mut(instance).ok_or_else(|| gone(instance))?;
        let text = match change {
            SceneCommand::Set(value) => {
                let field = value.field().name();
                s.instance.set_scene(package, value).map_err(|e| e.0)?;
                format!("instance {instance}: the {field} set")
            }
            SceneCommand::Clear { field, blend } => {
                if !s.instance.clear_scene(package, field, blend) {
                    return Err(format!("instance {instance}: the package set no {} to take back", field.name()));
                }
                format!("instance {instance}: the package's {} taken back", field.name())
            }
        };
        let (entity, view) = (s.scene, s.instance.scene().view());
        if let Ok(mut scene) = self.scenes.get_mut(entity) {
            scene.view = view;
        }
        Ok(text)
    }

    // props (modprops1)
    /// The server's tick an order of a prop in `instance` takes effect at ([`PROP_LEAD_TICKS`]).
    fn prop_at(&self, instance: u16) -> u32 {
        let one_way = self.one_way.get(&instance).copied().unwrap_or(0.0);
        let lead = (one_way + JITTER_MARGIN_TICKS + PROP_LEAD_TICKS).ceil();
        let lead = if lead.is_finite() { (lead as u32).min(MAX_PROP_LEAD_TICKS) } else { MAX_PROP_LEAD_TICKS };
        self.now.saturating_add(lead)
    }

    /// A prop order of `package` in `instance`, from [`Self::prop_at`] on. Refused besides the instance's own bounds
    /// (`ssx_gameplay::instance::props::Props`): a placement past the package's or every package's collision triangles.
    fn prop(&mut self, package: &str, instance: u16, key: u64, change: PropCommand) -> Result<String, String> {
        let at = self.prop_at(instance);
        if let PropCommand::Create { shape, .. } = &change {
            let (mut mine, mut all) = (0usize, 0usize);
            for (_, p, t) in self.instances.list.iter().flat_map(|s| s.instance.props().live_props()) {
                all += t;
                if p == package {
                    mine += t;
                }
            }
            let t = shape.triangles();
            if mine + t > MAX_PACKAGE_PROP_TRIANGLES {
                return Err(format!(
                    "the package's props would be {} collision triangles (at most {MAX_PACKAGE_PROP_TRIANGLES})",
                    mine + t
                ));
            }
            if all + t > MAX_PROP_TRIANGLES {
                return Err(format!(
                    "the packages' props would be {} collision triangles (at most {MAX_PROP_TRIANGLES})",
                    all + t
                ));
            }
        }
        let now = self.now;
        let s = self.instances.by_id_mut(instance).ok_or_else(|| gone(instance))?;
        let props = s.instance.props_mut();
        match change {
            PropCommand::Create { object, shape, transform } => {
                let id = props.create(key, package, &object, shape, transform, (now, at)).map_err(|e| e.0)?;
                Ok(format!("instance {instance}: prop {id} ({object}) placed from tick {at}"))
            }
            PropCommand::Move { transform } => {
                props.moved(key, package, transform, (now, at)).map_err(|e| e.0)?;
                Ok(format!("instance {instance}: prop moved from tick {at}"))
            }
            PropCommand::Remove => {
                props.remove(key, package, at).map_err(|e| e.0)?;
                Ok(format!("instance {instance}: prop removed from tick {at}"))
            }
        }
    }

    /// The package stopped: its scene entries taken back and its props removed everywhere, each instance it made taken
    /// down — its riders moved to an instance of the configuration with room (or sent away when none has), its
    /// entities despawned.
    fn withdraw(&mut self, package: &str) -> String {
        let mut scenes = 0;
        let mut props = 0;
        let ats: Vec<u32> = self.instances.list.iter().map(|s| self.prop_at(s.instance.id())).collect();
        for (s, at) in self.instances.list.iter_mut().zip(ats) {
            props += s.instance.props_mut().withdraw(package, at).len();
        }
        for s in &mut self.instances.list {
            if s.instance.withdraw_scene(package) {
                scenes += 1;
                if let Ok(mut scene) = self.scenes.get_mut(s.scene) {
                    scene.view = s.instance.scene().view();
                }
            }
        }
        let made: Vec<u16> = self
            .instances
            .list
            .iter()
            .filter(|s| s.made_by.as_deref() == Some(package))
            .map(|s| s.instance.id())
            .collect();
        let mut sent_away = 0;
        for id in &made {
            let moved = &self.moved;
            let riders: Vec<Entity> = self
                .links
                .iter()
                .filter(|(e, _, placed, ..)| moved.get(e).copied().unwrap_or(placed.0) == *id)
                .map(|(e, ..)| e)
                .collect();
            for link in riders {
                if let Err(why) = self.relocate(link, None, (package, WorldCommand::Withdraw.name())) {
                    sent_away += 1;
                    let text = format!("the instance the server's scripts made was taken down ({why})");
                    // out of the instance's room at once: the room is the next script instance's
                    self.commands.entity(link).insert(Rooms::single(self.lobby));
                    leave(self.commands, link, KickReason::ServerFull, &text, self.wall);
                }
            }
            if let Some(k) = self.instances.list.iter().position(|s| s.instance.id() == *id) {
                let s = self.instances.list.remove(k);
                for e in [Some(s.entity), s.standings, Some(s.scene), Some(s.props)].into_iter().flatten() {
                    if let Ok(mut e) = self.commands.get_entity(e) {
                        e.despawn();
                    }
                }
                self.free_rooms.0.push(s.room);
            }
        }
        format!(
            "its scene entries taken back in {scenes} instances, {props} props removed, {} instances it made taken down \
             ({sent_away} players sent away for want of room)",
            made.len()
        )
    }
}

fn gone(instance: u16) -> String {
    format!("instance {instance} is gone")
}

// props (modprops1)
/// Every frame after the orders: each instance's spans past their keep let go, its props' view put on its entity when it
/// changed (its riders get it, a late joiner the state), and its solids handed to the validation when its spans
/// changed (`seen`: the spans' generation each instance's were handed at).
pub(super) fn props_tick(
    (instances, timeline): (Option<ResMut<Instances>>, Res<LocalTimeline>),
    (mut views, validation): (Query<&mut InstanceProps>, Option<ResMut<ValidationInbox>>),
    mut stats: ResMut<ServerStats>,
    mut seen: Local<HashMap<u16, u64>>,
) {
    let Some(mut instances) = instances else { return };
    let now = timeline.tick().0;
    let mut validation = validation;
    for s in &mut instances.list {
        let id = s.instance.id();
        let props = s.instance.props_mut();
        props.prune(now);
        let Ok(mut entity) = views.get_mut(s.props) else { continue };
        if !props.records().is_empty() || !entity.view.is_empty() {
            match props.view(now) {
                Ok(view) => {
                    if entity.view != view {
                        entity.view = view;
                    }
                }
                Err(_) => stats.props_view_failed += 1,
            }
        }
        let generation = props.generation();
        if seen.get(&id) != Some(&generation) {
            seen.insert(id, generation);
            if let Some(v) = validation.as_deref_mut() {
                v.0.push(Input::Props { instance: id, solids: props.solids().into() });
            }
        }
    }
    seen.retain(|id, _| instances.by_id(*id).is_some());
}
