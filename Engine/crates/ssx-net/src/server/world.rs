use std::collections::{HashMap, VecDeque};

use bevy_ecs::prelude::*;
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{LocalTimeline, MessageSender, RoomAllocator, Rooms};
use ssx_gameplay::instance::{Placed, Progress, Unanswered};
use ssx_net_proto::scene::{SceneField, SceneValue};
use ssx_net_proto::{Answer, Followed, Ordered, Placement, ServerControl};

use super::guard::{KickReason, Kicked, Leaving, leave};
use super::instance::{Following, Holds, InstanceSetup, Instances, PlacedIn, PlayerEntity, make};
use super::relay::RiderLink;
use super::scripts::ScriptLink;
use super::validation::{Input, ValidationConfig, ValidationInbox};
use super::{Lobby, ServerStats};
use crate::protocol::{ControlChannel, Wire};
use crate::roster::{InInstance, InstanceScene, PlayerState};

#[derive(Clone, Debug, PartialEq)]
pub enum SceneCommand {
    Set(SceneValue),
    Clear { field: SceneField, blend: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub enum WorldCommand {
    Place { link: Entity, instance: u16, placement: Placement },
    Freeze { link: Entity, instance: u16, frozen: bool },
    Character { link: Entity, instance: u16, character: String },
    Countdown { instance: u16, round: u16 },
    Create { id: u16, setup: InstanceSetup },
    Move { link: Entity, to: u16 },
    Scene { instance: u16, change: SceneCommand },
    Withdraw,
}

impl WorldCommand {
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
            Self::Withdraw => "the package's stop",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldOrder {
    pub package: String,
    pub command: WorldCommand,
}

#[derive(Resource, Default)]
pub struct WorldInbox(pub Vec<WorldOrder>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldEvent {
    pub package: String,
    pub call: &'static str,
    pub refused: bool,
    pub text: String,
    pub client: Option<u32>,
    pub instance: Option<u16>,
    pub settles: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Awaiting {
    pub package: String,
    pub call: &'static str,
    pub client: Option<u32>,
    pub instance: Option<u16>,
    pub reported: bool,
}

#[derive(Component, Clone, Debug, Default)]
pub struct Answering(pub Unanswered<Awaiting>);

#[derive(Resource, Default)]
pub struct FreeRooms(Vec<lightyear::prelude::RoomId>);

#[derive(Resource, Default)]
pub struct WorldLog {
    pub events: VecDeque<WorldEvent>,
}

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
        };
        self.push(event);
    }
}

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

#[derive(Component)]
pub(super) struct FreezeEnded;

#[derive(Component)]
pub(super) struct RerunStart(pub u16, pub u32);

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

pub(super) fn freezes_ended(
    mut links: Query<(Entity, &mut Sender), (With<FreezeEnded>, Reachable)>,
    mut commands: Commands,
) {
    for (link, mut sender) in &mut links {
        sender.send::<ControlChannel>(Wire::control(&ServerControl::Freeze { frozen: false }));
        commands.entity(link).remove::<FreezeEnded>();
    }
}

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
type Sender = MessageSender<Wire<ServerControl>>;
type Links<'w, 's> = Query<'w, 's, WorldLink<'static>, Reachable>;
type Scenes<'w, 's> = Query<'w, 's, &'static mut InstanceScene>;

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
    following: HashMap<Entity, VecDeque<Followed>>,
    moved: HashMap<Entity, u16>,
    now: u32,
    wall: std::time::Duration,
}

pub(super) fn apply(
    (mut inbox, instances): (ResMut<WorldInbox>, Option<ResMut<Instances>>),
    (lobby, mut rooms, mut free_rooms): (Res<Lobby>, ResMut<RoomAllocator>, ResMut<FreeRooms>),
    (timeline, time): (Res<LocalTimeline>, Res<bevy_time::Time<bevy_time::Real>>),
    (config, mut validation, mut holds): (
        Option<Res<ValidationConfig>>,
        Option<ResMut<ValidationInbox>>,
        ResMut<Holds>,
    ),
    (mut links, mut scenes): (Links, Scenes),
    (mut log, mut stats): (ResMut<WorldLog>, ResMut<ServerStats>),
    mut commands: Commands,
) {
    let orders = std::mem::take(&mut inbox.0);
    let Some(mut instances) = instances else {
        for o in orders {
            stats.world_refused += 1;
            let (client, instance) = target(&links, &o.command);
            let (call, settles) = (o.command.name(), o.command != WorldCommand::Withdraw);
            let text = "this server runs no instances".to_string();
            log.push(WorldEvent { package: o.package, call, refused: true, text, client, instance, settles });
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
    };
    for o in orders {
        let call = o.command.name();
        let (client, instance) = target(a.links, &o.command);
        let answered = matches!(
            o.command,
            WorldCommand::Place { .. } | WorldCommand::Character { .. } | WorldCommand::Move { .. }
        );
        let reported = o.command != WorldCommand::Withdraw;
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
        log.push(WorldEvent { package: o.package, call, refused, text, client, instance, settles });
    }
}

fn target(links: &Links, command: &WorldCommand) -> (Option<u32>, Option<u16>) {
    let client = |link: &Entity| links.get(*link).ok().and_then(|l| l.6.1.map(|s| s.client));
    match command {
        WorldCommand::Place { link, instance, .. }
        | WorldCommand::Freeze { link, instance, .. }
        | WorldCommand::Character { link, instance, .. } => (client(link), Some(*instance)),
        WorldCommand::Countdown { instance, .. } | WorldCommand::Scene { instance, .. } => (None, Some(*instance)),
        WorldCommand::Create { id, .. } => (None, Some(*id)),
        WorldCommand::Move { link, to } => (client(link), Some(*to)),
        WorldCommand::Withdraw => (None, None),
    }
}

impl Apply<'_, '_, '_, '_, '_, '_, '_> {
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
            WorldCommand::Withdraw => Ok(self.withdraw(package)),
        }
    }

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

    fn may_await(&self, link: Entity, scripts: bool) -> Result<(), String> {
        let (_, _, _, _, _, _, (answering, _)) = self.links.get(link).map_err(|_| "the player has left".to_string())?;
        if scripts { answering.0.has_room() } else { answering.0.has_forced_room() }.map_err(|e| e.0)
    }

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
            old.instance.leave(rider);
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

    fn withdraw(&mut self, package: &str) -> String {
        let mut scenes = 0;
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
                    self.commands.entity(link).insert(Rooms::single(self.lobby));
                    leave(self.commands, link, KickReason::ServerFull, &text, self.wall);
                }
            }
            if let Some(k) = self.instances.list.iter().position(|s| s.instance.id() == *id) {
                let s = self.instances.list.remove(k);
                for e in [Some(s.entity), s.standings, Some(s.scene)].into_iter().flatten() {
                    if let Ok(mut e) = self.commands.get_entity(e) {
                        e.despawn();
                    }
                }
                self.free_rooms.0.push(s.room);
            }
        }
        format!(
            "its scene entries taken back in {scenes} instances, {} instances it made taken down ({sent_away} players \
             sent away for want of room)",
            made.len()
        )
    }
}

fn gone(instance: u16) -> String {
    format!("instance {instance} is gone")
}
