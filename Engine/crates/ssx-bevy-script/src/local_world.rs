use bevy::prelude::*;
use ssx_script::host::server::ServerEvent;
use ssx_script::host::server::world::{Placement, PropChange, WireScene, WorldKind};

use super::local::{LOCAL_INSTANCE, LocalScripts};
use super::worker::LOCAL_CLIENT;
use ssx_bevy_shell::shell::relaunch::MapRelaunch;
use ssx_bevy_shell::world_props::{PropObjects, PropsFeed, PropsTarget};
use ssx_bevy_shell::world_scene::SceneTarget;
use ssx_bevy_ui::GameUiRes;
use ssx_bevy_world::ride::Ride;

pub(super) struct Shell<'a> {
    pub ui: &'a mut GameUiRes,
    pub holds: bool,
    pub relaunch: Option<&'a mut MapRelaunch>,
}

pub(super) fn apply(
    ride: &mut Ride,
    local: &mut LocalScripts,
    mut shell: Shell<'_>,
    target: &mut SceneTarget,
    (objects, props, new_ride): (&mut PropObjects, &mut PropsTarget, bool),
) {
    let shell_holds = shell.holds;
    local.prop_clock = local.prop_clock.saturating_add(1);
    let carried = shell.relaunch.as_deref().is_some_and(|r| r.launched);
    if new_ride && !carried && !local.props.reset().is_empty() {
        info!("scripts: local host: the props taken away with the level");
    }
    let orders: Vec<_> = local.world.drain(..).collect();
    for o in orders {
        let shown = ssx_core::text::shown(&o.package).to_string();
        let (call, (client, instance)) = (o.kind.call(), o.kind.target());
        let prop = match &o.kind {
            WorldKind::Prop { prop, .. } => Some(*prop),
            _ => None,
        };
        let outcome = order(ride, local, (&mut shell, objects), &o.package, o.kind);
        match &outcome {
            Ok(text) => info!("scripts: local host: {shown}: {text}"),
            Err(why) => info!("scripts: local host: {shown}: refused: {why}"),
        }
        local.round.push(ServerEvent::WorldOutcome {
            package: o.package,
            call,
            client,
            instance,
            done: outcome.is_ok(),
            reason: outcome.err(),
            prop,
        });
    }
    for package in std::mem::take(&mut local.withdrawn) {
        if local.scene.withdraw(&package) {
            info!("scripts: local host: {}: its scene taken back", ssx_core::text::shown(&package));
        }
        let gone = local.props.withdraw(&package, local.prop_clock);
        if !gone.is_empty() {
            info!("scripts: local host: {}: its {} props removed", ssx_core::text::shown(&package), gone.len());
        }
    }
    local.props.prune(local.prop_clock);
    if local.running.is_some() {
        let view = match local.props.view(local.prop_clock) {
            Ok(v) => Some(v),
            Err(why) => {
                warn!("scripts: local host: the props' view: {why}");
                props.local.as_ref().and_then(|f| f.view.clone())
            }
        };
        props.local = Some(PropsFeed { view, time: Some(f64::from(local.prop_clock)) });
    } else if props.local.is_some() {
        props.local = None;
    }
    if local.frozen {
        if !std::mem::replace(&mut local.holding, true) {
            info!("scripts: local host: the rider is frozen at step {}", ride.steps);
        }
        ride.freeze(true, shell_holds);
    } else if std::mem::take(&mut local.holding) {
        info!("scripts: local host: the rider is let go at step {}", ride.steps);
        ride.freeze(false, shell_holds);
    }
    if local.running.is_some() {
        let view = (!local.scene.is_empty()).then(|| local.scene.view());
        if target.0 != view {
            target.0 = view;
        }
        local.scene_shown = true;
    } else if std::mem::take(&mut local.scene_shown) {
        target.0 = None;
    }
}

fn state(ride: &Ride) -> &'static str {
    match (ride.session.event.result.is_some(), ride.go_step.is_some()) {
        (true, _) => "results",
        (false, false) => "countdown",
        (false, true) => "running",
    }
}

fn order(
    ride: &mut Ride,
    local: &mut LocalScripts,
    (shell, objects): (&mut Shell<'_>, &mut PropObjects),
    package: &str,
    kind: WorldKind,
) -> Result<String, String> {
    let ui = &mut *shell.ui;
    let instance = match &kind {
        WorldKind::Place { instance, .. }
        | WorldKind::Freeze { instance, .. }
        | WorldKind::Character { instance, .. }
        | WorldKind::Countdown { instance, .. }
        | WorldKind::Scene { instance, .. }
        | WorldKind::Prop { instance, .. } => *instance,
        WorldKind::Create(_) | WorldKind::Move { .. } => return Err(SINGLE.into()),
    };
    if instance != LOCAL_INSTANCE {
        return Err(format!("instance {instance} is not single player's ({LOCAL_INSTANCE})"));
    }
    let rounds = !matches!(ride.session.event.setup.event_type, None | Some(ssx_physics::event::EventType::FreeRide));
    match kind {
        WorldKind::Place { client, placement, .. } => {
            if client != LOCAL_CLIENT {
                return Err("the player is not single player's".into());
            }
            let round = local.round.round;
            match (rounds, state(ride), placement) {
                (true, "countdown", _) => Err(format!(
                    "round {round}'s countdown: its rider waits at its start for the GO (respawnRider restarts a run \
                     under way at its start)"
                )),
                (true, "running", Placement::At { .. }) => Err(format!(
                    "the rider's run of round {round} is under way: a round's run is a run of the map from its start"
                )),
                (_, _, Placement::Restart) => {
                    ui.fe_call(ssx_ui::game::fe::pause::do_restart);
                    Ok("respawnRider: the game's restart at the level's start".into())
                }
                (_, _, Placement::At { position, heading }) => {
                    let yaw = heading.to_radians();
                    let (at, facing) = (Vec3::from_array(position), Vec3::new(yaw.sin(), 0.0, yaw.cos()));
                    ride.place_next(at, facing)?;
                    ui.fe_call(ssx_ui::game::fe::pause::do_restart);
                    Ok(format!("spawnRider: the game's restart at {at:.2}"))
                }
            }
        }
        WorldKind::Freeze { client, frozen, .. } => {
            if client != LOCAL_CLIENT {
                return Err("the player is not single player's".into());
            }
            local.frozen = frozen;
            Ok(if frozen { "freezeRider: frozen" } else { "freezeRider: let go" }.into())
        }
        WorldKind::Countdown { round, .. } => {
            if round != local.round.round {
                return Err(format!("round {round} is not the level's (it is on round {})", local.round.round));
            }
            ui.fe_call(ssx_ui::game::fe::pause::do_restart);
            Ok("startCountdown: the game's restart into the level start".into())
        }
        WorldKind::Scene { change, .. } => {
            let field = change.field().name();
            match change.to_wire() {
                WireScene::Set(value) => {
                    local.scene.set(package, value).map_err(|e| e.to_string())?;
                    Ok(format!("the {field} set"))
                }
                WireScene::Clear { field: f, blend } => {
                    if !local.scene.clear(package, f, blend) {
                        return Err(format!("the package set no {field} to take back"));
                    }
                    Ok(format!("the package's {field} taken back"))
                }
            }
        }
        WorldKind::Character { client, character, .. } => {
            if client != LOCAL_CLIENT {
                return Err("the player is not single player's".into());
            }
            let relaunch =
                shell.relaunch.as_deref_mut().ok_or("this ride has no menus to launch the map again from")?;
            if rounds && matches!(state(ride), "countdown" | "running") {
                return Err(format!(
                    "the rider's run of round {} is under way (a character is set at a launch: after its run)",
                    local.round.round
                ));
            }
            let key = ssx_bevy_shell::shell::relaunch::rider_key(ui, &character.to_string())?;
            let fe = ui.fe.as_mut().ok_or("the game has no front end")?;
            fe.session_rider = Some(key);
            local.rider_set = true;
            if !relaunch.holds_host() {
                relaunch.asked = true;
            }
            Ok(format!("setRiderCharacter: {character} ({key:#010x}): the map is launched again with the rider"))
        }
        WorldKind::Prop { prop, change, .. } => {
            let at = local.prop_clock;
            match change {
                PropChange::Create { object, placement } => {
                    let name = object.to_string();
                    let o = objects.resolve(ride.big_root(), &name)?;
                    let shape = ssx_gameplay::instance::props::PropShape::new(&o.triangles)
                        .map_err(|e| format!("{name}: {e}"))?;
                    let t = placement.to_wire();
                    let id = local
                        .props
                        .create(prop.0, package, &name, std::sync::Arc::new(shape), t, (at, at))
                        .map_err(|e| e.0)?;
                    Ok(format!("createProp: prop {id} ({name}) placed at {:.2?} from step {at}", t.position))
                }
                PropChange::Move { placement } => {
                    local.props.moved(prop.0, package, placement.to_wire(), (at, at)).map_err(|e| e.0)?;
                    Ok(format!("moveProp: moved from step {at}"))
                }
                PropChange::Remove => {
                    local.props.remove(prop.0, package, at).map_err(|e| e.0)?;
                    Ok(format!("removeProp: removed from step {at}"))
                }
            }
        }
        WorldKind::Create(_) | WorldKind::Move { .. } => Err(SINGLE.into()),
    }
}

const SINGLE: &str = "single player has one instance, the level ridden";
