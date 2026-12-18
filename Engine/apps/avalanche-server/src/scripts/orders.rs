use bevy::prelude::*;
use ssx_net::server::{PropCommand, SceneCommand, WorldCommand, WorldInbox, WorldLog, WorldOrder};
use ssx_script::host::ClientId;
use ssx_script::host::server::ServerEvent;
use ssx_script::host::server::world::{self as host, Placement, PropChange, SceneChange, WorldKind};
use ssx_script::value::ElementId;

use super::create::InstanceChecks;
use super::world::Pending;
use crate::systems::ServerFacts;

const _: () = assert!(host::MAX_CAPACITY == ssx_net::limits::MAX_CLIENTS as i64);
const _: () = assert!(host::MAX_ROTATION == crate::game_config::MAX_ROTATION);

#[derive(Resource, Default)]
pub struct FromScripts {
    pub orders: Vec<host::WorldOrder>,
    pub withdrawn: Vec<String>,
    pub held: Vec<host::WorldOrder>,
}

// PORT(choice): 256 orders (8 s of every package's prop orders at the host's bound of 32 a second); the console had no
// scripts.
const MAX_HELD_PROPS: usize = 256;

pub(crate) fn script_field(f: ssx_net_proto::scene::SceneField) -> host::SceneField {
    host::SceneField::of_wire(f)
}

fn scene_command(change: SceneChange) -> SceneCommand {
    match change.to_wire() {
        host::WireScene::Set(value) => SceneCommand::Set(value),
        host::WireScene::Clear { field, blend } => SceneCommand::Clear { field, blend },
    }
}

struct PropContent<'a> {
    content: Option<&'a ssx_assets::content::GameContent>,
    generation: u64,
    shapes: &'a mut super::props::PropShapes,
}

fn command(
    kind: WorldKind,
    package: &str,
    (pending, props): (&Pending, Option<&mut PropContent>),
    checks: &mut InstanceChecks,
    (maps, max_players): (Option<&crate::maps::ServerMaps>, u16),
) -> Result<Option<WorldCommand>, String> {
    let link = |client: ssx_script::host::ClientId| pending.link(client.0).ok_or("the player has left");
    Ok(Some(match kind {
        WorldKind::Place { client, instance, placement } => {
            let placement = match placement {
                Placement::Restart => ssx_net_proto::Placement::Restart,
                Placement::At { position, heading } => ssx_net_proto::Placement::At { position, heading },
            };
            WorldCommand::Place { link: link(client)?, instance, placement }
        }
        WorldKind::Freeze { client, instance, frozen } => {
            WorldCommand::Freeze { link: link(client)?, instance, frozen }
        }
        WorldKind::Character { client, instance, character } => {
            WorldCommand::Character { link: link(client)?, instance, character: character.to_string() }
        }
        WorldKind::Countdown { instance, round } => WorldCommand::Countdown { instance, round },
        WorldKind::Create(new) => {
            checks.ask(maps, package, new, max_players);
            return Ok(None);
        }
        WorldKind::Move { client, to } => WorldCommand::Move { link: link(client)?, to },
        WorldKind::Scene { instance, change } => WorldCommand::Scene { instance, change: scene_command(change) },
        WorldKind::Prop { instance, prop, change } => {
            let change = match change {
                PropChange::Create { object, placement } => {
                    let p = props.ok_or("the server's content is being changed")?;
                    let content = p.content.ok_or("the server has no content to place objects from")?;
                    let shape = p.shapes.shape(content, p.generation, &object)?;
                    PropCommand::Create { object: object.to_string(), shape, transform: placement.to_wire() }
                }
                PropChange::Move { placement } => PropCommand::Move { transform: placement.to_wire() },
                PropChange::Remove => PropCommand::Remove,
            };
            WorldCommand::Prop { instance, key: prop.0, change }
        }
    }))
}

type Server<'a> = (ResMut<'a, Pending>, Option<ResMut<'a, crate::maps::ServerMaps>>, Res<'a, ServerFacts>);
type Content<'a> = (Option<Res<'a, crate::resources::ServerResources>>, ResMut<'a, super::props::PropShapes>);

fn outcome(
    pending: &mut Pending,
    package: &str,
    call: &'static str,
    target: (Option<u32>, Option<u16>, Option<u64>),
    refusal: Option<&str>,
) {
    let (client, instance, prop) = target;
    pending.outcome(ServerEvent::WorldOutcome {
        package: package.to_string(),
        call,
        client: client.map(ClientId),
        instance,
        done: refusal.is_none(),
        reason: refusal.map(str::to_string),
        prop: prop.map(ElementId),
    });
}

fn prop_of(kind: &WorldKind) -> Option<u64> {
    match kind {
        WorldKind::Prop { prop, .. } => Some(prop.0),
        _ => None,
    }
}

pub fn hand_over(
    mut from: ResMut<FromScripts>,
    (mut pending, mut maps, facts): Server,
    (resources, mut shapes): Content,
    mut checks: ResMut<InstanceChecks>,
    (mut inbox, mut log): (ResMut<WorldInbox>, ResMut<WorldLog>),
) {
    for package in std::mem::take(&mut from.withdrawn) {
        checks.package_stopped(&package);
        from.held.retain(|o| o.package != package);
        inbox.0.push(WorldOrder { package, command: WorldCommand::Withdraw });
    }
    let settled = resources.as_deref().map(|r| r.settled().try_reading());
    let mut props = match (&settled, resources.as_deref()) {
        (Some(Some((_, generation))), Some(r)) => {
            Some(PropContent { content: r.content().map(|c| &**c), generation: *generation, shapes: &mut shapes })
        }
        (Some(None), _) => None,
        _ => Some(PropContent { content: None, generation: 0, shapes: &mut shapes }),
    };
    let mut orders = std::mem::take(&mut from.held);
    orders.append(&mut from.orders);
    for o in orders {
        let call = o.kind.call();
        let (client, instance) = o.kind.target();
        let target = (client.map(|c| c.0), instance, prop_of(&o.kind));
        if props.is_none() && matches!(o.kind, WorldKind::Prop { .. }) {
            if from.held.len() < MAX_HELD_PROPS {
                from.held.push(o);
                continue;
            }
            let why = format!("the server's content is being changed and holds {MAX_HELD_PROPS} prop orders already");
            info!("scripts: {}: {call}: refused: {why}", ssx_core::text::shown(&o.package));
            outcome(&mut pending, &o.package, call, target, Some(&why));
            continue;
        }
        let read = (&*pending, props.as_mut());
        match command(o.kind, &o.package, read, &mut checks, (maps.as_deref(), facts.max_players)) {
            Ok(Some(command)) => inbox.0.push(WorldOrder { package: o.package, command }),
            Ok(None) => {}
            Err(why) => {
                info!("scripts: {}: {call}: refused: {why}", ssx_core::text::shown(&o.package));
                outcome(&mut pending, &o.package, call, target, Some(&why));
            }
        }
    }
    drop(settled);
    for c in checks.answers() {
        let package = ssx_core::text::shown(&c.package);
        match c.result {
            Ok(setup) => {
                if let Some(m) = maps.as_deref_mut() {
                    m.titles.extend(c.titles);
                    m.gamemode_titles.extend(c.gamemode_titles);
                }
                inbox.0.push(WorldOrder { package: c.package, command: WorldCommand::Create { id: c.id, setup } });
            }
            Err(why) => {
                info!("scripts: {package}: createInstance: instance {}: refused: {why}", c.id);
                outcome(&mut pending, &c.package, "createInstance", (None, Some(c.id), None), Some(&why));
            }
        }
    }
    for e in log.events.drain(..) {
        let package = ssx_core::text::shown(&e.package);
        let text = ssx_core::text::shown(&e.text);
        if e.refused {
            info!("scripts: {package}: {}: refused: {text}", e.call);
        } else {
            info!("scripts: {package}: {}: {text}", e.call);
        }
        if e.settles {
            let refusal = e.refused.then_some(e.text.as_str());
            outcome(&mut pending, &e.package, e.call, (e.client, e.instance, e.prop), refusal);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_privileged_calls_are_denied_by_default() {
        for name in ssx_script::host::server::rights::PRIVILEGED {
            let right = format!("function.{name}");
            assert!(ssx_net_ops::acl::RESOURCE_DENIED.contains(&right.as_str()), "{right}");
        }
        assert!(ssx_script::host::server::rights::PRIVILEGED.contains(&"createInstance"));
    }
}
