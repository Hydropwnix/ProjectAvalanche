use std::time::Instant;

use bevy::prelude::*;
use ssx_net::{ClientRoster, ControlOutbox, SaidOrder, ServerSaid};
use ssx_net_proto::scene::SceneField;
use ssx_net_proto::{Answer, ClientControl, Followed, Ordered, Placement};

use super::round::{Rounds, waiting};
use super::send::Sent;
use super::session::{LAUNCH_WAIT, NetSession, instance_rules, session_level};
use ssx_bevy_shell::shell::game_level::LevelGame;
use ssx_bevy_shell::shell::live::{LiveEnd, LiveLevel, LiveSession};
use ssx_bevy_ui::GameUiRes;
use ssx_bevy_world::ride::Ride;

#[derive(Resource, Default)]
pub struct WorldOrders {
    holding: bool,
    moving: Option<(u16, Instant)>,
}

type Client<'a> = (ResMut<'a, Rounds>, ResMut<'a, Sent>, ResMut<'a, ControlOutbox>, ResMut<'a, WorldOrders>);

fn answer(outbox: &mut ControlOutbox, order: Ordered, outcome: &Result<String, String>) {
    let a = match outcome {
        Ok(_) => Answer::done(order),
        Err(why) => {
            warn!("network: a server script's {} is refused here: {why}", order.name());
            Answer::refused(order, why)
        }
    };
    outbox.0.push(ClientControl::Answered(a));
}

pub fn orders(
    mut session: ResMut<NetSession>,
    mut live: ResMut<LiveSession>,
    (mut said, roster): (ResMut<ServerSaid>, Res<ClientRoster>),
    (mut rounds, mut sent, mut outbox, mut state): Client,
    mut ui: ResMut<GameUiRes>,
    mut ride: Option<ResMut<Ride>>,
) {
    if live.ending() {
        if let Some(fe) = ui.fe.as_mut() {
            fe.session_rider = None;
        }
        return;
    }
    if !session.connected() {
        return;
    }
    loop {
        if let Some((to, since)) = state.moving {
            let outcome = match roster.instance.as_ref().filter(|i| i.id == to) {
                Some(instance) => {
                    let spec = &instance.spec;
                    session_level(&ui, &spec.level, spec.mode).map(|level| {
                        info!(
                            "network: instance {to}: {} on {}: the level is left for it",
                            spec.mode.name(),
                            spec.level
                        );
                        live.rules = Some(instance_rules(spec));
                        session.hologram = spec.ghost_style == ssx_net_proto::GhostStyle::Hologram;
                        live.ridden = Some(level.clone());
                        live.relaunch = Some(level);
                        format!("instance {to}'s level launched")
                    })
                }
                None if since.elapsed() > LAUNCH_WAIT => {
                    Err(format!("the server's instance {to} did not come within {} s", LAUNCH_WAIT.as_secs()))
                }
                None => return,
            };
            state.moving = None;
            answer(&mut outbox, Ordered::Move, &outcome);
            if let Err(why) = outcome {
                end(&mut live, why);
                return;
            }
        }
        let Some(order) = said.orders.pop_front() else { return };
        let moves_to = said.orders.iter().find_map(|o| match o {
            SaidOrder::Moved(to) => Some(*to),
            _ => None,
        });
        match order {
            SaidOrder::Moved(to) => {
                outbox.0.push(ClientControl::Followed(Followed::Moved));
                info!("network: a server script moved this player to instance {to}: its level follows");
                sent.moved();
                rounds.moved();
                state.moving = Some((to, Instant::now()));
            }
            SaidOrder::Place { round, placement, rerun } => {
                if rerun {
                    outbox.0.push(ClientControl::Followed(Followed::Rerun));
                    info!(
                        "network: a server script restarts this rider's run of round {round}: its start follows its \
                         Loaded at its start"
                    );
                    rounds.rerun();
                    sent.rerun();
                }
                let outcome = match moves_to {
                    Some(to) => Err(format!("the player moves to instance {to}: the placement was its old instance's")),
                    None => place(&live, &mut ui, ride.as_deref_mut(), placement, rerun),
                };
                if rerun && outcome.is_err() && sent.left() {
                    info!("network: the level left is said again after the re-run's acknowledgement");
                    outbox.0.push(ClientControl::LevelLeft);
                }
                answer(&mut outbox, Ordered::Place, &outcome);
            }
            SaidOrder::Character(character) => {
                let outcome = ssx_bevy_shell::shell::relaunch::rider_key(&ui, &character).map(|key| {
                    if let Some(fe) = ui.fe.as_mut() {
                        fe.session_rider = Some(key);
                    }
                    info!("network: a server script sets this rider's character {character} ({key:#010x}): a launch");
                    if live.relaunch.is_none() {
                        live.relaunch = live.ridden.clone();
                    }
                    format!("the level is launched again with {character}")
                });
                answer(&mut outbox, Ordered::Character, &outcome);
            }
        }
    }
}

fn place(
    live: &LiveSession,
    ui: &mut GameUiRes,
    ride: Option<&mut Ride>,
    placement: Placement,
    rerun: bool,
) -> Result<String, String> {
    let ride = ride.ok_or("this player rides no level")?;
    if live.level != LiveLevel::Up {
        return Err("the player's level is not up".into());
    }
    let text = match placement {
        Placement::Restart if rerun && waiting(ride) => {
            info!("network: the rider waits at its start already: its Loaded there sets the re-run's start");
            return Ok("the rider waits at its start already".into());
        }
        Placement::Restart => {
            info!("network: a server script restarts this rider at the level's start: the game's restart");
            "the game's restart at the level's start".to_string()
        }
        Placement::At { position, heading } => {
            let yaw = heading.to_radians();
            let (at, heading) = (Vec3::from_array(position), Vec3::new(yaw.sin(), 0.0, yaw.cos()));
            ride.place_next(at, heading)?;
            info!(
                "network: a server script spawns this rider at {at:.2} facing {heading:.2}: the game's restart there"
            );
            format!("the game's restart at {at:.2}")
        }
    };
    ui.fe_call(ssx_ui::game::fe::pause::do_restart);
    Ok(text)
}

fn end(live: &mut LiveSession, why: String) {
    warn!("network: the session ends: {why}");
    live.end = Some(LiveEnd { reason: Some(why), refusal: None });
}

pub fn scene_target(
    live: Res<LiveSession>,
    roster: Res<ClientRoster>,
    mut target: ResMut<ssx_bevy_shell::world_scene::SceneTarget>,
) {
    let view = if live.ending() { None } else { roster.scene.clone() };
    if target.0 != view {
        match &view {
            Some(v) => {
                let fields: Vec<_> =
                    SceneField::ALL.into_iter().filter(|&f| v.get(f).is_some()).map(SceneField::name).collect();
                if fields.is_empty() {
                    info!("scene: the instance's scene is empty: the level's own");
                } else {
                    info!("scene: the instance's scene in force: {}", fields.join(", "));
                }
            }
            None => info!("scene: no instance's scene (none replicated yet): the level's own"),
        }
        target.0 = view;
    }
}

pub fn props_target(
    live: Res<LiveSession>,
    roster: Res<ClientRoster>,
    rounds: Res<super::round::Rounds>,
    (clock, timeline): (Res<ssx_net::ServerClock>, Res<ssx_net::lightyear::prelude::LocalTimeline>),
    mut target: ResMut<ssx_bevy_shell::world_props::PropsTarget>,
) {
    let view = if live.ending() { None } else { roster.props.as_ref() };
    let time = rounds.step_clock(&clock, &timeline);
    let feed = target.network.get_or_insert_with(Default::default);
    if feed.view.as_ref() != view {
        feed.view = view.cloned();
    }
    feed.time = time;
}

pub fn props_end(live: Option<Res<LiveSession>>, mut target: ResMut<ssx_bevy_shell::world_props::PropsTarget>) {
    if live.is_some() {
        if !target.reserve_network {
            target.reserve_network = true;
        }
    } else if target.network.is_some() || target.reserve_network {
        (target.network, target.reserve_network) = (None, false);
    }
}

pub fn hold_frozen(
    said: Res<ServerSaid>,
    live: Res<LiveSession>,
    (ride, level): (Option<ResMut<Ride>>, Option<Res<LevelGame>>),
    mut state: ResMut<WorldOrders>,
) {
    let Some(mut ride) = ride else {
        state.holding = false;
        return;
    };
    let frozen = said.frozen && matches!(live.level, LiveLevel::Up | LiveLevel::Loading);
    let shell_holds = level.is_none_or(|l| l.holds_ride());
    if frozen {
        if !std::mem::replace(&mut state.holding, true) {
            info!("network: a server script freezes this rider at step {}", ride.steps);
        }
        ride.freeze(true, shell_holds);
    } else if std::mem::take(&mut state.holding) {
        info!("network: a server script lets this rider go at step {}", ride.steps);
        ride.freeze(false, shell_holds);
    }
}
