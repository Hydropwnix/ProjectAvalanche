// PORT(choice): a Global Event's watcher in the level (`ssx_ui::game::liveevents::watch`). The console's game has no
// spectator. The watcher's own rider waits at the level start, held as a network round holds one; the spectator's
// camera (`ssx_bevy_world::camera::spectator`) goes to the event's riders, which are the BigWorld session's records, or
// to one of the event's three best ghosts, picked in the spectator's list (`game_mode::spectator::list`) alone, played
// through the level's one leader-ghost racer on a clock of its own.

use bevy::prelude::*;
use ssx_assets::ghosts::GhostPose;
use ssx_physics::session::bots::GHOST_TYPE_LIVE_EVENT;
use ssx_physics::session::bots::spawner::Holder;
use ssx_ridernet_proto::EntityId;
use ssx_ridernet_proto::locker::ContentId;
use ssx_ui::game::fe::ava::session::standings::{Entry, Pick};
use ssx_ui::game::fe::ava::session::viewing::{Measure, Viewing, Who as Watched, rider_line};
use ssx_ui::game::liveevents::bigworld::records::FLAG_STREAMED;

use super::LevelGame;
use crate::shell::game_mode::GameUiRes;
use crate::shell::game_mode::spectator::Listed;
use ssx_bevy_world::camera::chase::{Followed, SpectateTarget, spectate_inputs, upright};
use ssx_bevy_world::camera::spectator::{Source, Spectator, View};
use ssx_bevy_world::ride::Ride;
use ssx_bevy_world::ride::live::StartGate;

/// The rider watched, by its record's key, or the recorded run, by its ghost.
#[derive(Clone, Debug, PartialEq)]
enum Who {
    Rider(u32),
    Ghost(ContentId),
}

/// The watcher's state in the level.
#[derive(Resource, Default)]
pub(super) struct Watching {
    who: Option<Who>,
    /// The run asked for, whose racer is in the level (or loading).
    ghost: Option<ContentId>,
    /// The picked ghost's name: it is watched on when a better run takes its place among the three.
    ghost_name: String,
    /// The drop's objective message, kept for a watcher who rides.
    message: Option<ssx_physics::objectives::DropMessage>,
}

fn is_ghost(b: &ssx_physics::session::bots::Bot, id: ContentId) -> bool {
    b.request.ghost_type == GHOST_TYPE_LIVE_EVENT && b.request.ghost_id == id.get()
}

/// The pose block of the rider or the run watched as the ride's newest step left it, with its own velocity (a run's at
/// the watcher's rate). A block of a hostile sender with a place or a velocity that is not finite is none.
fn seen(ride: &Ride, who: &Who) -> Option<GhostPose> {
    let race = ride.session.bots.as_ref()?;
    let block = match who {
        Who::Rider(key) => {
            let sp = race.spawner.as_ref()?;
            sp.entries.get(sp.entry_of(Holder::Record(*key))?)?.recorded_pose()?
        }
        Who::Ghost(id) => {
            let block = race.bots.iter().find(|b| is_ghost(b, *id))?.recorded_pose()?;
            GhostPose { velocity: block.velocity.map(|v| v * race.watch_rate), ..block }
        }
    };
    let finite = |v: &[f32; 3]| v.iter().all(|x| x.is_finite());
    (finite(&block.trajectory_position) && finite(&block.velocity)).then_some(block)
}

/// What the cameras go by, as of the ride's newest step.
fn aim(ride: &Ride, who: Option<&Who>, spectator: &mut Spectator) -> SpectateTarget {
    let block = who.and_then(|w| seen(ride, w));
    let place = |b: &GhostPose| Vec3::from_array(b.trajectory_position);
    spectator.stepped(ride.steps, block.as_ref().map(place));
    let id = who.map(|w| match w {
        Who::Rider(key) => Followed::Record(*key),
        Who::Ghost(id) => Followed::Run(id.get()),
    });
    // (Back is the watcher's list: it switches no camera type, as in a session, `ssx_bevy_net::spectate`)
    let inputs = block.map(|b| spectate_inputs(place(&b), upright(b.trajectory_rotation), Some(&b), false, false));
    SpectateTarget { rider: inputs.as_ref().and(id), inputs }
}

/// After each of the ride's steps, before the chase camera's: a frame can hold several steps or none, and the camera
/// takes the rider of its own step.
pub(super) fn step(
    ride: Option<Res<Ride>>,
    mut spectator: ResMut<Spectator>,
    watching: Res<Watching>,
    mut commands: Commands,
) {
    if let Some(ride) = ride.filter(|_| spectator.on(Source::LiveEvent)) {
        commands.insert_resource(aim(&ride, watching.who.as_ref(), &mut spectator));
    }
}

/// The rider `step` further in the ring of the event's riders, from the one watched; the first where none is, or the one
/// watched left (a run is no rider of the list).
fn cycle(list: &[(Who, String)], at: Option<&Who>, step: i32) -> Option<usize> {
    if list.is_empty() {
        return None;
    }
    let now = at.and_then(|w| list.iter().position(|(l, _)| l == w));
    Some(match now {
        Some(i) => (i as i64 + i64::from(step)).rem_euclid(list.len() as i64) as usize,
        None => 0,
    })
}

/// Every frame: the watching begun and ended, the rider or the run chosen, the run's racer asked for and played, what the
/// cameras, the service and the spawner go by, and the spectator's card.
pub(super) fn frame(
    ride: Option<ResMut<Ride>>,
    ui: Option<ResMut<GameUiRes>>,
    level: Option<ResMut<LevelGame>>,
    mut spectator: ResMut<Spectator>,
    mut state: ResMut<Watching>,
    time: Res<Time<Real>>,
    mut commands: Commands,
) {
    let (Some(mut ride), Some(mut ui)) = (ride, ui) else {
        spectator.set(Source::LiveEvent, false);
        *state = Watching::default();
        return;
    };
    ui.0.live_switch();
    let live = &ui.0.live_events;
    if !(live.watch.on && live.in_event_level) {
        if spectator.on(Source::LiveEvent) {
            info!("level: the Global Event's watching is over: the camera is the rider's again");
            spectator.set(Source::LiveEvent, false);
            ui.spectate_lines(Some(""), Viewing::default(), None);
            commands.insert_resource(SpectateTarget::default());
            ride.stream_with_camera = false;
            ride.start_gate = StartGate::Free;
            if let Some(m) = state.message.take() {
                ride.session.event.setup.message = m;
            }
            if state.ghost.is_some()
                && let Some(race) = ride.session.bots.as_mut()
            {
                race.remove_leader_ghost();
                race.watch_ghosts(false);
            }
            *state = Watching::default();
        }
        return;
    }
    if !spectator.on(Source::LiveEvent) {
        info!("level: a Global Event is watched: the rider waits at the start, the camera goes to the event's riders");
        spectator.set(Source::LiveEvent, true);
    }
    ride.stream_with_camera = true;
    // the drop's objective message waits for the start that a watcher's ride never has: not shown
    let message = std::mem::take(&mut ride.session.event.setup.message);
    state.message.get_or_insert(message);
    if let Some(t) = ride.session.tutorial.as_mut() {
        t.message.request(ssx_physics::session::tutorial::HudMessage::READY, 0.0);
    }
    if ride.state.start.is_some() {
        ride.start_gate = StartGate::Hold;
        if let Some(i) = ride.state.start.as_mut().and_then(|l| l.intro.as_mut()) {
            let _ = i.hold_for_round();
        }
    }
    // the riders the service tells of, in the order of their records' keys
    let list: Vec<(Who, String)> = (live.bigworld.owner.records().iter())
        .filter(|r| r.flags & FLAG_STREAMED != 0)
        .map(|r| (Who::Rider(r.key), String::from_utf8_lossy(&r.name).into_owned()))
        .collect();
    let ended = live.watch.ended;
    let watched = match state.who {
        Some(Who::Rider(key)) => Some(Pick::Rider(key)),
        Some(Who::Ghost(id)) => Some(Pick::Run(id.get())),
        None => None,
    };
    let pick = crate::shell::game_mode::spectator::list(&mut spectator, &mut ui.0, |ui| listed(ui, &list, watched));
    let live = &ui.0.live_events;
    let step = spectator.take_step();
    let known = match &state.who {
        Some(Who::Ghost(_)) => true,
        Some(w) => list.iter().any(|(l, _)| l == w),
        None => false,
    };
    let run = |id: i32| live.watch.top.iter().find_map(|t| Some((t.ghost.filter(|g| g.get() == id)?, t)));
    let chosen = match pick {
        Some(Pick::Run(id)) => run(id).map(|(ghost, top)| {
            state.ghost_name = top.name.as_ref().map(|n| n.as_str().to_owned()).unwrap_or_default();
            Who::Ghost(ghost)
        }),
        Some(Pick::Rider(key)) => Some(Who::Rider(key)),
        None if step != 0 || !known => cycle(&list, state.who.as_ref(), step).map(|i| list[i].0.clone()),
        None => None,
    };
    if chosen.is_some() && chosen != state.who {
        info!("level: the watcher's camera goes to {chosen:?}");
        state.who = chosen;
    } else if !known && chosen.is_none() {
        state.who = None;
    }
    let who = state.who.clone();
    let name = match &who {
        Some(Who::Ghost(_)) => Some(state.ghost_name.clone()),
        w => w.as_ref().and_then(|w| list.iter().find(|(l, _)| l == w)).map(|(_, n)| n.clone()),
    };
    let record_at = match who {
        Some(Who::Rider(key)) => live.bigworld.owner.record(key).map(|r| Vec3::from_array(r.position)),
        _ => None,
    };
    // the ghost asked for when one is watched, and given back when not
    let wanted = match who {
        Some(Who::Ghost(id)) => Some(id),
        _ => None,
    };
    if state.ghost != wanted {
        spectator.ghost = wanted.map(|_| Default::default());
        if let Some(race) = ride.session.bots.as_mut() {
            race.remove_leader_ghost();
            race.watch_ghosts(false);
        }
        state.ghost = wanted;
        if let (Some(id), Some(mut l)) = (wanted, level) {
            l.watch_ghost(&mut ride, &mut ui.0, id, name.clone().unwrap_or_default());
        }
    }
    let menu = ui.0.fe.as_ref().is_some_and(|fe| fe.game_pause.paused);
    let ride = &mut *ride;
    let held = ride.state.start.as_ref().and_then(|l| l.intro.as_ref()).is_some_and(|i| i.held());
    if let (Some(Who::Ghost(id)), Some(race)) = (&who, ride.session.bots.as_mut()) {
        // (its recording played out: from its start again)
        let again = spectator.ghost.get_or_insert_default().take_again();
        if race.bots.iter().any(|b| is_ghost(b, *id) && (again || b.removed || !race.watching_ghosts())) {
            race.watch_ghosts(true);
        }
        // (the pause menu stops a recording; the riders of the event ride on)
        race.watch_rate = if menu { 0.0 } else { spectator.ghost.map_or(1.0, |p| p.rate()) };
        // a start without a ready loop holds the whole ride step, the racers with it: the watched ghost's recording
        // goes on by the frame's time
        if held {
            let dt = time.delta_secs().min(0.1);
            race.step(&mut ride.state, false, dt, dt, 0.0);
            ride.state.ghost_impact = None;
        }
    }
    spectator.watched = record_at;
    let target = aim(ride, who.as_ref(), &mut spectator);
    let at = target.inputs.as_ref().map(|i| i.target_pos).or(record_at);
    commands.insert_resource(target);
    // where the service and the spawner measure from: the watched rider, or the free camera
    let from = match (spectator.view, spectator.eye, at) {
        (View::Free, Some(eye), _) => eye,
        (_, _, Some(at)) => at,
        (_, eye, None) => eye.unwrap_or(ride.state.traj),
    };
    let watch = &mut ui.0.live_events.watch;
    watch.reference = Some(from.to_array());
    watch.rider = match who {
        Some(Who::Rider(key)) => Some(key),
        _ => None,
    };
    let guide = Some(crate::shell::game_mode::spectator::guide(&spectator));
    let viewing = if spectator.view == View::Free && !ended {
        Viewing::message(ui.0.loc.text("TXT_AVA_SPECTATE_FREE"))
    } else {
        viewing(&mut ui.0, who.as_ref().filter(|_| !ended), name, ended)
    };
    ui.spectate_lines(Some(""), viewing, guide);
}

fn rider_name(ui: &ssx_ui::game::GameUi, word: u32) -> Option<String> {
    let riders = &ui.fe.as_ref()?.career.riders;
    riders.iter().find(|r| r.key == word).map(|r| r.display_name.clone())
}

/// The list's rows: the event's three best, and its riders now, each with a place and a result where the service told
/// them (it does of the three best and of the rider watched).
fn listed(ui: &mut ssx_ui::game::GameUi, riders: &[(Who, String)], watched: Option<Pick>) -> Listed {
    let live = &ui.live_events;
    let measure = live.record.as_ref().map_or(Measure::Time, |r| Measure::of_score(r.score));
    let best = live.watch.top.clone();
    let mut players = Vec::new();
    for (who, name) in riders {
        let Who::Rider(key) = who else { continue };
        let live = &ui.live_events;
        let Some(record) = live.bigworld.owner.record(*key) else { continue };
        let account = EntityId::new(record.user);
        let of_best = || (1..).zip(&best).find(|(_, t)| account.is_some() && t.account == account);
        let standing = (account.and_then(|a| live.watch.result_of(a)))
            .or_else(|| of_best().and_then(|(place, t)| Some((place, t.score?))));
        let rider =
            Watched { name: name.clone(), character: rider_name(ui, record.word), level: record.level, ghost: false };
        players.push(Entry {
            pick: Some(Pick::Rider(*key)),
            place: standing.map_or_else(String::new, |s| s.0.to_string()),
            name: name.clone(),
            rider: rider_line(&mut ui.loc, &rider),
            result: standing.map_or_else(String::new, |s| measure.text(&mut ui.loc, s.1)),
        });
    }
    let top = (1u32..).zip(&best).map(|(place, t)| Entry {
        pick: t.ghost.map(|g| Pick::Run(g.get())),
        place: place.to_string(),
        name: t.name.as_ref().map_or_else(|| "-".into(), |n| n.as_str().to_owned()),
        rider: if t.ghost.is_none() { ui.loc.text("TXT_AVA_SPECTATE_LIST_NO_RUN") } else { String::new() },
        result: t.score.map_or_else(String::new, |v| measure.text(&mut ui.loc, v)),
    });
    Listed { top: Some(top.collect()), players, measure, watched }
}

/// The card of the rider or the ghost watched; the service's answer has the place and the best result of either.
fn viewing(ui: &mut ssx_ui::game::GameUi, who: Option<&Who>, name: Option<String>, ended: bool) -> Viewing {
    let live = &mut ui.live_events;
    let record = match who {
        Some(Who::Rider(key)) => live.bigworld.owner.record(*key),
        _ => None,
    };
    let (word, level) = record.map_or((None, None), |r| (Some(r.word), r.level));
    let account = record.and_then(|r| EntityId::new(r.user));
    live.watch.account = account;
    let (Some(who), Some(name)) = (who, name) else {
        let key = if ended { "TXT_AVA_SPECTATE_ENDED" } else { "TXT_AVA_SPECTATE_NONE" };
        return Viewing::message(ui.loc.text(key));
    };
    let standing = match who {
        Who::Rider(_) => account.and_then(|a| live.watch.result_of(a)),
        Who::Ghost(id) => {
            (1..).zip(&live.watch.top).find(|(_, t)| t.ghost == Some(*id)).and_then(|(k, t)| Some((k, t.score?)))
        }
    };
    let measure = live.record.as_ref().map_or(Measure::Time, |r| Measure::of_score(r.score));
    let character = word.and_then(|w| rider_name(ui, w));
    let watched = Watched { name, character, level, ghost: matches!(who, Who::Ghost(..)) };
    Viewing::of(&mut ui.loc, &watched, measure, standing.map(|s| s.0), standing.map(|s| s.1))
}

impl LevelGame {
    fn watch_ghost(&mut self, ride: &mut Ride, ui: &mut ssx_ui::game::GameUi, ghost: ContentId, name: String) {
        // (one of the level's own requests is the leader's hologram: the watched ghost takes its place)
        if let Some(race) = ride.session.bots.as_mut() {
            race.reserve_leader_ghost();
        }
        self.leader_ghost_asked(ride, ui, ghost, name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_camera_steps_through_the_riders_alone_in_a_ring_also_from_a_picked_ghost() {
        let ghost = ContentId::new(7).expect("an id");
        let list = vec![(Who::Rider(4), "a".to_string()), (Who::Rider(9), "b".to_string())];
        assert_eq!(cycle(&list, None, 0), Some(0));
        assert_eq!(cycle(&list, Some(&Who::Rider(4)), 1), Some(1));
        assert_eq!(cycle(&list, Some(&Who::Rider(4)), -1), Some(1));
        assert_eq!(cycle(&list, Some(&Who::Ghost(ghost)), 1), Some(0));
        assert_eq!(cycle(&list, Some(&Who::Rider(77)), 1), Some(0), "a rider that left: the first");
        assert_eq!(cycle(&[], None, 1), None);
    }
}
