//! A round on the HUD and a spectator's view (multiplayer phase 3, `multiplayer.md` §6.1, §6.3): every rider of the
//! round ranked by the HUD's boards' own rules ([`board_order`]), the score manager's racer slots filled with the
//! riders nearest the player in that order (`BotRace::set_live_order`) and the HUD's leaderboards fed from them with
//! each one's place among all (`ssx_ui::game::session_board`); the round's banner over the chat layer (the lobby's
//! wait, the loading, the countdown, the rider watched); a player who watches the round follows a remote rider with the
//! gameplay camera (`ssx_bevy_world::camera::chase::SpectateTarget`), switched with the shoulder buttons, the D-pad's
//! left and right or the arrow keys, its HUD the order's first rows.
// Docs/architecture/net-protocol.md §22.4, Docs/research/ui.md §28

use bevy::prelude::*;
use ssx_net::client::RiderLevels;
use ssx_net::lightyear::prelude::LocalTimeline;
use ssx_net::{ClientRoster, ServerClock, ViewClock};
use ssx_net_proto::{InstanceState, Mode, RiderId, StandingRow, StandingState};
use ssx_physics::session::bots::live::{LiveMode, LiveView};
use ssx_ui::game::fe::ava::session::standings::{Entry, Pick};
use ssx_ui::game::fe::ava::session::viewing::{Measure, Viewing, Who};
use ssx_ui::game::session_board::{Entrant, SessionHud, SessionKind, SessionRacer};
use ssx_ui::game::values::id;

use super::round::Rounds;
use ssx_bevy_shell::shell::game_level::LevelGame;
use ssx_bevy_shell::shell::game_mode::spectator::Listed;
use ssx_bevy_shell::shell::live::{LiveLevel, LiveSession};
use ssx_bevy_ui::GameUiRes;
use ssx_bevy_world::camera::chase::{self, Followed, SpectateTarget};
use ssx_bevy_world::camera::graph::Inputs;
use ssx_bevy_world::camera::spectator::{Source, Spectator, View};
use ssx_bevy_world::ride::Ride;

/// The riders of an order nearest a place, nearest first: the one just ahead, the one just behind, and so on (`count`
/// at most; the place's own rider not among them).
pub fn nearest(riders: &[u16], place: usize, count: usize) -> Vec<u16> {
    let mut out = Vec::with_capacity(count);
    for d in 1..riders.len() {
        for k in [place.checked_sub(d), place.checked_add(d)].into_iter().flatten() {
            if out.len() < count
                && let Some(&r) = riders.get(k)
            {
                out.push(r);
            }
        }
        if out.len() >= count {
            break;
        }
    }
    out
}

/// The round's standings of the current round, if they are this round's.
fn this_rounds(roster: &ClientRoster, rounds: &Rounds) -> Option<Vec<StandingRow>> {
    let (r, rows) = roster.standings.as_ref()?;
    (Some(*r) == rounds.round).then(|| rows.clone())
}

fn kind(mode: Mode) -> SessionKind {
    match mode {
        Mode::Trick => SessionKind::Trick,
        Mode::Survive => SessionKind::Survive,
        Mode::Race | Mode::Freeride => SessionKind::Race,
    }
}

/// A remote rider as the HUD shows it: its name as names are shown, its rider's picture, its standing.
fn racer(roster: &ClientRoster, fe: Option<&ssx_ui::game::fe::FrontEnd>, row: &StandingRow) -> SessionRacer {
    let player = roster.players.get(&RiderId(row.rider));
    let glyphs = fe.and_then(|f| f.ava.glyphs.as_ref());
    let name = player.map_or_else(|| format!("#{}", row.rider), |p| ssx_ui::game::fe::ava::shown(&p.name, glyphs));
    let character = player.and_then(|p| p.appearance.map(|a| a.character));
    let picture = fe
        .and_then(|fe| fe.career.riders.iter().find(|r| Some(r.key) == character))
        .map_or_else(String::new, |r| r.icon.clone());
    SessionRacer {
        name,
        picture,
        place: None,
        finish_ms: (row.state == StandingState::Finished).then_some(row.clock_ms),
        out: matches!(row.state, StandingState::Failed | StandingState::Left),
        points: row.points,
        descent_mm: row.descent_mm,
    }
}

/// Every rider of the round as the HUD's boards rank them (`ssx_ui::game::session_board::order`: the boards' own rules
/// over all of them, not only over the slots'): the player (`own`) by its own ride — its finish, its run's end, its
/// height, its points and descent —, the others by the server's finishes, ends, points and descents and their drawn
/// heights, a rider not drawn yet at the course's start; ties in the server's standings order (the round's results'
/// tie-break). The server's standings for a race without its course line.
fn board_order(
    mode: Mode,
    rows: &[StandingRow],
    own: Option<u16>,
    ride: &Ride,
    roster: &ClientRoster,
    fe: Option<&ssx_ui::game::fe::FrontEnd>,
) -> Vec<u16> {
    let course = ride.session.event.setup.course.map(|c| (c.start_y, c.end_y));
    let drawn_y =
        |id: u16| ride.session.bots.as_ref().and_then(|b| b.live.iter().find(|l| l.id == id)).map(|l| l.position.y);
    let start_y = course.map_or(0.0, |c| c.0);
    // the riders in the server's standings order, the player where its row is (last while the server has none): the
    // board keeps this order among equal values, so a tie is broken as the round's results break it
    let mut ids: Vec<u16> = rows.iter().map(|r| r.rider).collect();
    if let Some(o) = own
        && !ids.contains(&o)
    {
        ids.push(o);
    }
    let entrants: Vec<Entrant> = ids
        .iter()
        .map(|&id| {
            if Some(id) == own {
                let (s, x) = (&ride.state, &ride.session);
                return Entrant {
                    name: String::new(),
                    picture: String::new(),
                    player: true,
                    finish_ms: x.event.finish_ms,
                    out: x.event.result.as_ref().is_some_and(|r| r.failed),
                    y: s.position.y,
                    points: s.score.score.max(0.0) as u32,
                    descent_mm: x.event.descent_mm(s.score.descent),
                    place: None,
                };
            }
            let row = rows.iter().find(|r| r.rider == id);
            let s = row.map(|row| racer(roster, fe, row)).unwrap_or_default();
            Entrant {
                name: String::new(),
                picture: String::new(),
                player: false,
                finish_ms: s.finish_ms,
                out: s.out,
                y: drawn_y(id).unwrap_or(start_y),
                points: s.points,
                descent_mm: s.descent_mm,
                place: None,
            }
        })
        .collect();
    match ssx_ui::game::session_board::order(kind(mode), &entrants, course) {
        Some(order) => order.into_iter().filter_map(|k| ids.get(k).copied()).collect(),
        None => rows.iter().map(|r| r.rider).collect(),
    }
}

/// Every frame: the slots' order and the HUD's board of a rider of the round; a spectator's board, banner and camera
/// target are [`spectator`]'s.
pub fn hud(
    rounds: Res<Rounds>,
    roster: Res<ClientRoster>,
    ui: Res<GameUiRes>,
    (ride, level): (Option<ResMut<Ride>>, Option<ResMut<LevelGame>>),
) {
    let (Some(mut ride), Some(mut level)) = (ride, level) else { return };
    let (Some(mode), Some(rows), Some(own)) =
        (rounds.mode, this_rounds(&roster, &rounds), roster.own.map(|(r, _)| r.0))
    else {
        level.set_session_hud(None);
        if let Some(race) = ride.session.bots.as_mut() {
            race.set_live_order(None);
        }
        return;
    };
    if rounds.spectator || !rows.iter().any(|r| r.rider == own) {
        level.set_session_hud(None);
        return;
    }
    let ranked = board_order(mode, &rows, Some(own), &ride, &roster, ui.fe.as_ref());
    let Some(place) = ranked.iter().position(|&r| r == own) else {
        level.set_session_hud(None);
        return;
    };
    let slots = ssx_physics::event::MAX_RACERS;
    let order = nearest(&ranked, place, slots);
    let at = |id: u16| ranked.iter().position(|&r| r == id);
    let top = order.iter().filter_map(|&r| at(r)).chain([place]).min().unwrap_or(0);
    let riders = order
        .iter()
        .filter_map(|&r| {
            let row = rows.iter().find(|x| x.rider == r)?;
            Some((r, SessionRacer { place: at(r), ..racer(&roster, ui.fe.as_ref(), row) }))
        })
        .collect();
    if let Some(race) = ride.session.bots.as_mut() {
        race.set_live_order(Some(order));
    }
    level.set_session_hud(Some(SessionHud { kind: kind(mode), riders, player_place: Some(place), place_offset: top }));
}

/// The camera graphs' inputs from a remote rider's live view: its drawn root and trajectory rotation, the rest from its
/// samples' blend.
// PORT(choice): Back and C are the spectator's (its list, its next view: `ssx_bevy_world::camera::spectator`), so they do
// not switch the followed camera between near and far as a rider's Back does; the Rotate view has the distance. The
// console has no spectator.
pub fn spectate_inputs(view: &LiveView, finished: bool) -> Inputs {
    chase::spectate_inputs(view.root, chase::upright(view.rotation), Some(&view.pose), finished, false)
}

/// The rider a spectator follows: its choice kept while that rider rides on (a live racer with samples); else the first
/// of the standings who does, else the first live racer.
fn watched(rounds: &Rounds, rows: &[StandingRow], race: &ssx_physics::session::bots::BotRace) -> Option<u16> {
    let shown = |id: u16| race.live.iter().any(|r| r.id == id && !r.pose.is_empty());
    rounds
        .watching
        .filter(|&id| shown(id))
        .or_else(|| rows.iter().map(|r| r.rider).find(|&id| shown(id)))
        .or_else(|| race.live.iter().find(|r| !r.pose.is_empty()).map(|r| r.id))
}

/// After every step (`FixedUpdate`, after the ride's): a spectator's camera target — the watched rider's view at this
/// step's view time (`ssx_net::ViewClock`: the server's time as this client estimates it, running with real time) —
/// else none (the player's own).
pub fn camera_target(
    mut rounds: ResMut<Rounds>,
    roster: Res<ClientRoster>,
    ride: Option<ResMut<Ride>>,
    (clock, view, timeline): (Res<ServerClock>, Res<ViewClock>, Res<LocalTimeline>),
    target: Option<ResMut<SpectateTarget>>,
    mut spectator: ResMut<Spectator>,
    mut commands: Commands,
) {
    let watching = rounds.spectator;
    spectator.set(Source::Session, watching);
    let mut ride = ride;
    // the level's terrain and objects load around the camera while it is away from the player's own rider
    if let Some(r) = ride.as_mut()
        && r.stream_with_camera != watching
        && !spectator.on(Source::LiveEvent)
    {
        r.stream_with_camera = watching;
    }
    // a watcher sees the riders where they were a moment ago, on the way they took; a racer sees them where they are
    // by now, guessed ahead from their last samples
    let mode = if watching { LiveMode::Interpolate } else { LiveMode::Extrapolate };
    let live = ride.as_mut().and_then(|r| r.session.bots.as_mut()).into_iter().flat_map(|b| &mut b.live);
    for r in live.filter(|r| r.pose.mode != mode) {
        r.pose.mode = mode;
    }
    let Some(mut ride) = ride.filter(|_| watching) else {
        if target.is_some_and(|t| t.rider.is_some()) {
            commands.insert_resource(SpectateTarget::default());
        }
        return;
    };
    // the drop's objective message waits for the start that a spectator's ride does not have in this round: not shown
    use ssx_physics::session::tutorial::HudMessage;
    if ride.session.tutorial.as_ref().is_some_and(|t| t.message.showing() || t.message.requested == HudMessage::SHOWING)
        && let Some(t) = ride.session.tutorial.as_mut()
    {
        t.message.request(HudMessage::READY, 0.0);
    }
    let rows = this_rounds(&roster, &rounds).unwrap_or_default();
    let Some(race) = ride.session.bots.as_ref() else { return };
    let rider = watched(&rounds, &rows, race);
    rounds.watching = rider;
    // The camera is drawn between its last two steps, one step behind the network's tick, the rider at the tick and the
    // frame's part of the next: the camera's step takes the rider one tick on, so both are of the same instant.
    let now = clock.server_time(f64::from(timeline.tick().0) + 1.0).and_then(|t| view.of(t));
    let view = rider.zip(now).and_then(|(id, now)| race.live.iter().find(|r| r.id == id)?.pose.view(now));
    let finished = rider.is_some_and(|id| rows.iter().any(|r| r.rider == id && r.state == StandingState::Finished));
    let inputs = view.map(|v| spectate_inputs(&v, finished));
    commands.insert_resource(SpectateTarget { rider: inputs.and(rider).map(Followed::Rider), inputs });
}

/// Every frame: where the watched rider is drawn in this frame (the racers' view time, between the network's ticks),
/// for the cameras that turn about it.
pub fn focus(
    rounds: Res<Rounds>,
    ride: Option<Res<Ride>>,
    (clock, view, timeline, fixed): (Res<ServerClock>, Res<ViewClock>, Res<LocalTimeline>, Res<Time<Fixed>>),
    mut spectator: ResMut<Spectator>,
) {
    if !spectator.on(Source::Session) {
        return;
    }
    let now = super::racers::now(&view, &clock, &timeline, &fixed);
    let race = ride.as_ref().and_then(|r| r.session.bots.as_ref());
    spectator.watched = (rounds.watching.zip(now).zip(race))
        .and_then(|((id, now), race)| race.live.iter().find(|r| r.id == id)?.pose.view(now))
        .map(|v| v.root);
}

/// Every frame, in a session or not: the spectator's camera and its controls' line end with the watching (a round the
/// player rides, the session's end).
pub fn release(
    live: Option<Res<LiveSession>>,
    rounds: Res<Rounds>,
    mut spectator: ResMut<Spectator>,
    mut ui: ResMut<GameUiRes>,
) {
    if spectator.on(Source::Session) && (live.is_none() || !rounds.spectator) {
        spectator.set(Source::Session, false);
        ui.spectate_lines(None, Viewing::default(), None);
    }
}

/// A spectator's choice of rider: the one picked in its list, or the steps its keys made through the riders of the
/// standings, then the other live racers, that ride on. The keys are the spectator camera's
/// (`ssx_bevy_world::camera::spectator::drive`), shared with a Global Event's watcher.
pub fn keys(
    mut rounds: ResMut<Rounds>,
    roster: Res<ClientRoster>,
    ride: Option<Res<Ride>>,
    mut spectator: ResMut<Spectator>,
    mut ui: ResMut<GameUiRes>,
) {
    if !rounds.spectator {
        return;
    }
    let pick = ssx_bevy_shell::shell::game_mode::spectator::list(&mut spectator, &mut ui.0, |ui| {
        listed(ui, &rounds, &roster, ride.as_deref())
    });
    if let Some(Pick::Rider(id)) = pick {
        info!("network: the spectator picks rider {id}");
        rounds.watching = u16::try_from(id).ok();
    }
    let step = i64::from(spectator.take_step());
    if step == 0 {
        return;
    }
    let Some(race) = ride.as_ref().and_then(|r| r.session.bots.as_ref()) else { return };
    let rows = this_rounds(&roster, &rounds).unwrap_or_default();
    let mut order: Vec<u16> = rows.iter().map(|r| r.rider).collect();
    order.extend(race.live.iter().map(|r| r.id).filter(|id| !rows.iter().any(|r| r.rider == *id)));
    order.retain(|&id| race.live.iter().any(|r| r.id == id && !r.pose.is_empty()));
    if order.is_empty() {
        return;
    }
    let at = rounds.watching.and_then(|w| order.iter().position(|&id| id == w)).unwrap_or(0) as i64;
    let next = order[(at + step).rem_euclid(order.len() as i64) as usize];
    info!("network: the spectator watches rider {next}");
    rounds.watching = Some(next);
}

/// The watched rider's card: its level where the server told one, its place among the round's riders now, and its result
/// once its run is completed.
fn viewing(
    ui: &mut GameUiRes,
    rounds: &Rounds,
    (roster, levels): (&ClientRoster, &RiderLevels),
    ride: Option<&Ride>,
    id: u16,
    name: String,
) -> Viewing {
    let character = rider_name(&ui.0, roster, id);
    let who = Who { name, character, level: levels.0.get(&id).copied(), ghost: false };
    let (measure, place, result) = standing(rounds, roster, ride, id);
    Viewing::of(&mut ui.0.loc, &who, measure, place, result)
}

fn rider_name(ui: &ssx_ui::game::GameUi, roster: &ClientRoster, id: u16) -> Option<String> {
    let key = roster.players.get(&RiderId(id))?.appearance?.character;
    ui.fe.as_ref()?.career.riders.iter().find(|r| r.key == key).map(|r| r.display_name.clone())
}

/// What the round ranks by, the rider's place in it now, and its result once its run is completed.
fn standing(
    rounds: &Rounds,
    roster: &ClientRoster,
    ride: Option<&Ride>,
    id: u16,
) -> (Measure, Option<u32>, Option<u32>) {
    let rows = this_rounds(roster, rounds).unwrap_or_default();
    let row = rows.iter().find(|r| r.rider == id);
    let event = ride.and_then(|r| r.session.event.setup.event_type);
    let measure = match (rounds.mode, event) {
        (Some(Mode::Trick), _) => Measure::Score,
        (Some(Mode::Survive), _) => Measure::Distance,
        (Some(Mode::Race), _) | (_, None) => Measure::Time,
        (_, Some(e)) => Measure::of(e),
    };
    let place = (rounds.mode.zip(ride))
        .filter(|_| row.is_some_and(|r| matches!(r.state, StandingState::Racing | StandingState::Finished)))
        .and_then(|(m, r)| board_order(m, &rows, None, r, roster, None).iter().position(|&r| r == id))
        .and_then(|p| u32::try_from(p + 1).ok());
    let result = row.filter(|r| r.state == StandingState::Finished).map(|r| match measure {
        Measure::Time => r.clock_ms,
        Measure::Score => r.points,
        Measure::Distance => r.descent_mm,
    });
    (measure, place, result)
}

/// The list's rows: the riders on the slope, by their places. A server records no runs to pick.
fn listed(ui: &mut ssx_ui::game::GameUi, rounds: &Rounds, roster: &ClientRoster, ride: Option<&Ride>) -> Listed {
    let race = ride.and_then(|r| r.session.bots.as_ref());
    let ids = race.into_iter().flat_map(|b| &b.live).filter(|r| !r.pose.is_empty()).map(|r| r.id);
    let mut riders: Vec<_> = ids.map(|id| (id, standing(rounds, roster, ride, id))).collect();
    riders.sort_by_key(|(id, s)| (s.1.unwrap_or(u32::MAX), *id));
    let measure = riders.first().map_or(Measure::Time, |r| r.1.0);
    let glyphs = ui.fe.as_ref().and_then(|f| f.ava.glyphs.clone());
    let none = ui.loc.text("TXT_N_A");
    let players = riders.into_iter().filter_map(|(id, (measure, place, result))| {
        let name = ssx_ui::game::fe::ava::shown(&roster.players.get(&RiderId(id))?.name, glyphs.as_ref());
        Some(Entry {
            pick: Some(Pick::Rider(u32::from(id))),
            place: place.map_or_else(|| "-".into(), |p| p.to_string()),
            name,
            rider: rider_name(ui, roster, id).unwrap_or_default(),
            result: result.map_or_else(|| none.clone(), |v| measure.text(&mut ui.loc, v)),
        })
    });
    let players = players.collect();
    Listed { top: None, players, measure, watched: rounds.watching.map(|id| Pick::Rider(u32::from(id))) }
}

/// Every frame: the round's banner over the chat layer; a spectator's HUD — the round's started frame and the dynamic
/// leaderboard with the standings' first rows (its own event never starts).
pub fn banner(
    rounds: Res<Rounds>,
    live: Res<LiveSession>,
    (roster, levels): (Res<ClientRoster>, Res<RiderLevels>),
    (clock, timeline, fixed): (Res<ServerClock>, Res<LocalTimeline>, Res<Time<Fixed>>),
    ride: Option<Res<Ride>>,
    mut ui: ResMut<GameUiRes>,
    spectator: Res<Spectator>,
) {
    let state = rounds.mode.and(rounds.state);
    if live.level != LiveLevel::Up || (state.is_none() && !rounds.spectator) {
        ui.session_banner("");
        ui.spectate_lines(None, Viewing::default(), None);
        return;
    }
    let guide = rounds.spectator.then(|| ssx_bevy_shell::shell::game_mode::spectator::guide(&spectator));
    let players = roster.players.values().filter(|p| Some(p.instance) == roster.own.map(|(_, i)| i)).count();
    let glyphs = ui.fe.as_ref().and_then(|f| f.ava.glyphs.clone());
    let name =
        |id: u16| roster.players.get(&RiderId(id)).map(|p| ssx_ui::game::fe::ava::shown(&p.name, glyphs.as_ref()));
    let at_start = ride.as_ref().is_some_and(|r| super::round::waiting(r));
    let finished = ride.as_ref().is_some_and(|r| r.session.event.result.is_some());
    // the server's validation invalidated this rider's run of the round (protocol 6): its reason
    let own = roster.own.map(|(r, _)| r.0);
    let invalid = this_rounds(&roster, &rounds)
        .and_then(|rows| rows.iter().find(|r| Some(r.rider) == own).and_then(|r| r.invalid));
    let watched = rounds.watching.and_then(|id| Some((id, name(id)?)));
    let viewing = match watched {
        _ if !rounds.spectator => Viewing::default(),
        _ if spectator.view == View::Free => Viewing::message(ui.0.loc.text("TXT_AVA_SPECTATE_FREE")),
        Some((id, name)) => viewing(&mut ui, &rounds, (&roster, &levels), ride.as_deref(), id, name),
        None => Viewing::message(ui.0.loc.text("TXT_AVA_SPECTATE_NONE")),
    };
    let text = match state {
        _ if rounds.spectator => String::new(),
        Some(InstanceState::Lobby) if at_start => ui.0.loc.format("TXT_AVA_ROUND_LOBBY", &[&players.to_string()]),
        Some(InstanceState::Loading) if at_start => ui.0.loc.text("TXT_AVA_ROUND_LOADING"),
        Some(InstanceState::Countdown | InstanceState::Running) if at_start => {
            let now = super::round::view_time(&clock, &timeline, &fixed);
            match (rounds.start, now) {
                (Some(t), Some(now)) if now < f64::from(t) => {
                    let s = ((f64::from(t) - now) / f64::from(ssx_net_proto::TICK_HZ)).ceil().max(1.0);
                    ui.0.loc.format("TXT_AVA_ROUND_START_IN", &[&(s as u32).to_string()])
                }
                _ => ui.0.loc.text("TXT_AVA_ROUND_GO"),
            }
        }
        Some(InstanceState::Running) if invalid.is_some() => {
            let why = invalid
                .map_or_else(String::new, |c| ui.0.loc.text(ssx_ui::game::fe::ava::session::results::check_key(c)));
            ui.0.loc.format("TXT_AVA_ROUND_INVALIDATED", &[&why])
        }
        Some(InstanceState::Running) if finished => ui.0.loc.text("TXT_AVA_ROUND_FINISHED"),
        _ => String::new(),
    };
    ui.session_banner(&text);
    // the results stand where the card is
    if rounds.results_shown {
        ui.spectate_lines(None, Viewing::default(), None);
    } else {
        ui.spectate_lines(None, viewing, guide);
    }
    // a spectator's HUD: the frame and the dynamic leaderboard with the standings' first rows
    if rounds.spectator
        && let Some(mode) = rounds.mode
        && let Some(rows) = this_rounds(&roster, &rounds)
        && let Some(r) = ride.as_ref()
    {
        let course = r.session.event.setup.course.map(|c| (c.start_y, c.end_y));
        // a rider not drawn yet at the course's start (as `board_order` ranks it)
        let start_y = course.map_or(0.0, |c| c.0);
        let live_y = |id: u16| {
            r.session.bots.as_ref().and_then(|b| b.live.iter().find(|l| l.id == id)).map_or(start_y, |l| l.position.y)
        };
        // the order's first rows, each with its place among every rider
        let ranked = board_order(mode, &rows, None, r, &roster, ui.fe.as_ref());
        let entrants: Vec<Entrant> = ranked
            .iter()
            .take(ssx_physics::event::MAX_RACERS + 1)
            .enumerate()
            .filter_map(|(place, &id)| {
                let row = rows.iter().find(|x| x.rider == id)?;
                let s = racer(&roster, ui.fe.as_ref(), row);
                Some(Entrant {
                    name: s.name,
                    picture: s.picture,
                    player: false,
                    finish_ms: s.finish_ms,
                    out: s.out,
                    y: live_y(id),
                    points: s.points,
                    descent_mm: s.descent_mm,
                    place: Some(place),
                })
            })
            .collect();
        let ui = &mut ui.0;
        ui.values.set_bool(id::RACE_STARTED, true);
        ui.values.set_bool(id::DYNAMIC_LEADERBOARD_ENABLED, true);
        let hud = SessionHud { kind: kind(mode), riders: Default::default(), player_place: None, place_offset: 0 };
        let t = r.session.event.setup.event_type.unwrap_or(ssx_physics::event::EventType::RaceClock);
        ssx_ui::game::session_board::update(&mut ui.values, &mut ui.loc, t, &hud, &entrants, course);
    }
}
