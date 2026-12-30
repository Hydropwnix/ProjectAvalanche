// PORT(choice): a Global Event's watcher in the level (`ssx_ui::game::liveevents::watch`). The console's game has no
// spectator. The watcher's own rider waits at the level start, held as a network round holds one; the spectator's
// camera (`ssx_bevy_world::camera::spectator`) goes to the event's riders, which are the BigWorld session's records, or
// to one of the event's three best ghosts, played through the level's one leader-ghost racer on a clock of its own.

use bevy::prelude::*;
use ssx_physics::session::bots::GHOST_TYPE_LIVE_EVENT;
use ssx_physics::session::bots::spawner::Holder;
use ssx_ridernet_proto::EntityId;
use ssx_ridernet_proto::locker::ContentId;
use ssx_ui::game::fe::ava::session::viewing::{Measure, Viewing, Who as Watched};
use ssx_ui::game::liveevents::bigworld::records::FLAG_STREAMED;

use super::LevelGame;
use crate::shell::game_mode::GameUiRes;
use ssx_bevy_world::camera::chase::{SpectateTarget, spectate_inputs_at};
use ssx_bevy_world::camera::spectator::{Source, Spectator, View};
use ssx_bevy_world::ride::Ride;
use ssx_bevy_world::ride::live::StartGate;

const GHOST_IDS: u16 = 60_001;

#[derive(Clone, Debug, PartialEq)]
enum Who {
    Rider(u32),
    Ghost(usize, ContentId),
}

#[derive(Default)]
pub(super) struct Watching {
    who: Option<Who>,
    ghost: Option<ContentId>,
    /// The drop's objective message, kept for a watcher who rides.
    message: Option<ssx_physics::objectives::DropMessage>,
}

struct Seen {
    position: Vec3,
    velocity: Vec3,
    in_air: bool,
    up: Vec3,
}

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

#[allow(clippy::too_many_arguments)]
pub(super) fn frame(
    ride: Option<ResMut<Ride>>,
    ui: Option<ResMut<GameUiRes>>,
    level: Option<ResMut<LevelGame>>,
    mut spectator: ResMut<Spectator>,
    mut state: Local<Watching>,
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
    // the riders the service tells of, in the order of their records' keys, then the best ghosts
    let mut list: Vec<(Who, String)> = (live.bigworld.owner.records().iter())
        .filter(|r| r.flags & FLAG_STREAMED != 0)
        .map(|r| (Who::Rider(r.key), String::from_utf8_lossy(&r.name).into_owned()))
        .collect();
    for (k, top) in live.watch.top.iter().enumerate() {
        if let Some(ghost) = top.ghost {
            let name = top.name.as_ref().map(|n| n.as_str().to_owned()).unwrap_or_default();
            list.push((Who::Ghost(k, ghost), name));
        }
    }
    let step = spectator.take_step();
    let known = state.who.as_ref().is_some_and(|w| list.iter().any(|(l, _)| l == w));
    let chosen = if step != 0 || !known { cycle(&list, state.who.as_ref(), step) } else { None };
    if let Some(i) = chosen
        && state.who.as_ref() != Some(&list[i].0)
    {
        info!("level: the watcher's camera goes to {:?} ({})", list[i].0, list[i].1);
        state.who = Some(list[i].0.clone());
    } else if list.is_empty() {
        state.who = None;
    }
    let who = state.who.clone();
    let name = who.as_ref().and_then(|w| list.iter().find(|(l, _)| l == w)).map(|(_, n)| n.clone());
    let ended = live.watch.ended;
    let record_at = match who {
        Some(Who::Rider(key)) => live.bigworld.owner.record(key).map(|r| Vec3::from_array(r.position)),
        _ => None,
    };
    let back_press = ride.back_press;
    // the ghost asked for when one is watched, and given back when not
    let wanted = match who {
        Some(Who::Ghost(_, id)) => Some(id),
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
    let state_of_rider = &mut ride.state;
    let seen = match (&who, ride.session.bots.as_mut()) {
        (Some(Who::Rider(key)), Some(race)) => race.spawner.as_ref().and_then(|sp| {
            let pose = sp.entries.get(sp.entry_of(Holder::Record(*key))?)?.pose()?;
            let [x, y, z, w] = pose.trajectory_rotation;
            Some(Seen {
                position: Vec3::from_array(pose.trajectory_position),
                velocity: Vec3::from_array(pose.velocity),
                in_air: pose.flags & ssx_formats::ghost::FLAG_IN_AIR != 0,
                up: Quat::from_xyzw(x, y, z, w).normalize() * Vec3::Y,
            })
        }),
        (Some(Who::Ghost(_, id)), Some(race)) => {
            let ghost = |b: &ssx_physics::session::bots::Bot| {
                b.request.ghost_type == GHOST_TYPE_LIVE_EVENT && b.request.ghost_id == id.get()
            };
            // (its recording played out: from its start again)
            let again = spectator.ghost.get_or_insert_default().take_again();
            if race.bots.iter().any(|b| ghost(b) && (again || b.removed || !race.watching_ghosts())) {
                race.watch_ghosts(true);
            }
            // (the pause menu stops a recording; the riders of the event ride on)
            let rate = if menu { 0.0 } else { spectator.ghost.map_or(1.0, |p| p.rate()) };
            race.watch_rate = rate;
            // a start without a ready loop holds the whole ride step, the racers with it: the watched ghost's
            // recording goes on by the frame's time
            if held {
                let dt = time.delta_secs().min(0.1);
                race.step(state_of_rider, false, dt, dt, 0.0);
                state_of_rider.ghost_impact = None;
            }
            race.bots.iter().find(|b| ghost(b) && b.pose.is_some()).map(|b| Seen {
                position: b.position,
                velocity: b.velocity * rate,
                in_air: b.in_air,
                up: Vec3::Y,
            })
        }
        _ => None,
    };
    let seen = seen.filter(|s| s.position.is_finite() && s.velocity.is_finite());
    let id = match who {
        Some(Who::Rider(key)) => Some((key % u32::from(GHOST_IDS - 1)) as u16),
        Some(Who::Ghost(k, _)) => Some(GHOST_IDS + k as u16),
        None => None,
    };
    let inputs = seen.as_ref().map(|s| {
        let mut inputs = spectate_inputs_at(s.position, s.velocity, s.in_air, back_press);
        inputs.target_up = s.up;
        inputs
    });
    let at = seen.as_ref().map(|s| s.position).or(record_at);
    spectator.watched = at;
    commands.insert_resource(SpectateTarget { rider: inputs.as_ref().and(id), inputs });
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
        Who::Ghost(k, _) => live.watch.top.get(*k).and_then(|t| Some((u32::try_from(k + 1).ok()?, t.score?))),
    };
    let measure = live.record.as_ref().map_or(Measure::Time, |r| Measure::of_score(r.score));
    let riders = ui.fe.as_ref().map(|fe| &fe.career.riders);
    let character = riders.and_then(|l| l.iter().find(|r| Some(r.key) == word)).map(|r| r.display_name.clone());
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
    fn the_camera_steps_through_the_riders_and_ghosts_in_a_ring_and_starts_at_the_first() {
        let ghost = ContentId::new(7).expect("an id");
        let list = vec![
            (Who::Rider(4), "a".to_string()),
            (Who::Rider(9), "b".to_string()),
            (Who::Ghost(0, ghost), "c".to_string()),
        ];
        assert_eq!(cycle(&list, None, 0), Some(0));
        assert_eq!(cycle(&list, Some(&Who::Rider(4)), 1), Some(1));
        assert_eq!(cycle(&list, Some(&Who::Rider(4)), -1), Some(2));
        assert_eq!(cycle(&list, Some(&Who::Ghost(0, ghost)), 1), Some(0));
        assert_eq!(cycle(&list, Some(&Who::Rider(77)), 1), Some(0), "a rider that left: the first");
        assert_eq!(cycle(&[], None, 1), None);
    }
}
