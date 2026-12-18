use core::time::Duration;

use ssx_gameplay::round::CycleRules;
use ssx_net::harness::{Io, Peers, round};
use ssx_net::lightyear::prelude::Disconnect;
use std::sync::Arc;

use ssx_gameplay::instance::props::PropShape;
use ssx_net::server::{
    InstanceSetup, Instances, PropCommand, SceneCommand, ServerStats, WorldCommand, WorldEvent, WorldInbox, WorldLog,
    WorldOrder,
};
use ssx_net::{ClientRoster, SaidOrder, ServerSaid};
use ssx_net_proto::props::PropTransform;
use ssx_net_proto::scene::{SceneField, SceneValue};
use ssx_net_proto::{
    Answer, ClientControl, Followed, GhostStyle, InstanceSpec, InstanceState, Mode, Ordered, Placement, Rewinds,
};

const FRAME: Duration = Duration::from_micros(16_667);
const CHARACTER: u32 = ssx_formats::attrib::fnv1(b"elise");
const LIGHTING: &str = "ssx:lighting/night_clear_lighting";

fn freeride() -> Peers {
    let mut peers = Peers::new(Io::Crossbeam, None, FRAME).expect("a server");
    peers.add_client(1).expect("client 0");
    peers.add_client(2).expect("client 1");
    let up = |p: &mut Peers| (0..2).all(|c| p.connected(c) && p.synced(c) && p.knows(c, 2));
    assert!(peers.steps_for(Duration::from_secs(10), up), "the two riders connect");
    for c in 0..2 {
        peers.dress(c, CHARACTER).expect("a look");
    }
    assert!(peers.steps_for(Duration::from_secs(10), |p| p.riding(0) && p.riding(1)), "both ready");
    peers
}

fn order(peers: &mut Peers, orders: Vec<WorldCommand>) -> Vec<WorldEvent> {
    let inbox = &mut peers.server.world_mut().resource_mut::<WorldInbox>().0;
    inbox.extend(orders.into_iter().map(|command| WorldOrder { package: "gm".into(), command }));
    peers.step();
    peers.server.world_mut().resource_mut::<WorldLog>().events.drain(..).collect()
}

fn link(peers: &mut Peers, c: usize) -> bevy_ecs::entity::Entity {
    peers.server_link(c).expect("the client's link")
}

fn said(peers: &Peers, c: usize) -> &ServerSaid {
    peers.clients[c].world().resource::<ServerSaid>()
}

fn roster(peers: &Peers, c: usize) -> &ClientRoster {
    peers.clients[c].world().resource::<ClientRoster>()
}

fn stats(peers: &Peers) -> ServerStats {
    peers.server.world().resource::<ServerStats>().clone()
}

fn outcome(events: &[WorldEvent]) -> Vec<(&'static str, bool, &str)> {
    events.iter().map(|e| (e.call, e.refused, e.text.as_str())).collect()
}

fn logged(peers: &mut Peers) -> Vec<WorldEvent> {
    peers.server.world_mut().resource_mut::<WorldLog>().events.drain(..).collect()
}

fn lighting() -> SceneCommand {
    SceneCommand::Set(SceneValue::Lighting { id: LIGHTING.into(), blend: 2.0 })
}

#[test]
fn orders_are_applied_by_the_instance_or_refused_with_its_reason() {
    let mut peers = freeride();
    let (l0, l1) = (link(&mut peers, 0), link(&mut peers, 1));
    let at = Placement::At { position: [1.0, 2.0, 3.0], heading: 90.0 };
    let events = order(
        &mut peers,
        vec![
            WorldCommand::Place { link: l0, instance: 1, placement: at },
            WorldCommand::Freeze { link: l1, instance: 1, frozen: true },
            WorldCommand::Character { link: l0, instance: 1, character: "ssx:character/zoe".into() },
            WorldCommand::Place { link: l1, instance: 2, placement: Placement::Restart },
            WorldCommand::Countdown { instance: 1, round: 0 },
            WorldCommand::Move { link: l0, to: 7 },
            WorldCommand::Scene { instance: 1, change: lighting() },
            WorldCommand::Scene { instance: 3, change: lighting() },
        ],
    );
    let got = outcome(&events);
    println!("{got:#?}");
    assert_eq!(
        got.iter().map(|g| (g.0, g.1)).collect::<Vec<_>>(),
        [
            ("spawnRider", false),
            ("freezeRider", false),
            ("setRiderCharacter", false),
            ("respawnRider", true),
            ("startCountdown", true),
            ("setPlayerInstance", true),
            ("setLighting", false),
            ("setLighting", true),
        ]
    );
    assert!(got[3].2.contains("is in instance 1 now, not 2"), "{}", got[3].2);
    assert!(got[4].2.contains("a freeride has no rounds"), "{}", got[4].2);
    assert!(got[7].2.contains("instance 3"), "{}", got[7].2);
    let s = stats(&peers);
    assert_eq!((s.world_applied, s.world_refused), (4, 4));
    let settles: Vec<bool> = events.iter().map(|e| e.settles).collect();
    assert_eq!(settles, [false, true, false, true, true, true, true, true]);
    let told = |p: &mut Peers| {
        said(p, 0).orders.len() == 2
            && said(p, 1).frozen
            && (0..2).all(|c| roster(p, c).scene.as_ref().is_some_and(|v| v.get(SceneField::Lighting).is_some()))
    };
    assert!(peers.steps_for(Duration::from_secs(5), told), "the orders and the scene reach the clients");
    let zoe = SaidOrder::Character("ssx:character/zoe".into());
    assert_eq!(said(&peers, 0).orders, [SaidOrder::Place { round: 0, placement: at, rerun: false }, zoe]);
    assert!(!said(&peers, 0).frozen && said(&peers, 1).orders.is_empty());
    let refused = Answer::refused(Ordered::Place, "no ground below the place");
    round::send(
        &mut peers,
        0,
        [ClientControl::Answered(refused), ClientControl::Answered(Answer::done(Ordered::Character))],
    );
    assert!(peers.steps_for(Duration::from_secs(5), |p| stats(p).world_answered == 2), "the answers are taken");
    let answers = logged(&mut peers);
    let got = outcome(&answers);
    println!("{got:#?}");
    assert_eq!(
        got.iter().map(|g| (g.0, g.1)).collect::<Vec<_>>(),
        [("spawnRider", true), ("setRiderCharacter", false)]
    );
    assert!(got[0].2.contains("no ground below the place"), "{}", got[0].2);
    assert!(answers.iter().all(|e| e.settles && e.instance == Some(1)), "{answers:?}");
    assert_eq!((stats(&peers).world_answer_refusals, stats(&peers).kicked), (1, 0));
    peers.add_client(3).expect("client 2");
    let late = |p: &mut Peers| {
        p.connected(2) && roster(p, 2).scene.as_ref().is_some_and(|v| v.get(SceneField::Lighting).is_some())
    };
    assert!(peers.steps_for(Duration::from_secs(10), late), "the late joiner gets the scene");
    let view = roster(&peers, 2).scene.clone().expect("the view");
    assert_eq!(view.get(SceneField::Lighting), Some(&SceneValue::Lighting { id: LIGHTING.into(), blend: 2.0 }));
    round::send(&mut peers, 1, [ClientControl::LevelLeft]);
    assert!(peers.steps_for(Duration::from_secs(5), |p| !said(p, 1).frozen), "the freeze ends with the level");
    let events = order(&mut peers, vec![WorldCommand::Withdraw]);
    assert_eq!(outcome(&events).iter().map(|g| (g.0, g.1)).collect::<Vec<_>>(), [("the package's stop", false)]);
    let back = |p: &mut Peers| {
        (0..3).all(|c| roster(p, c).scene.as_ref().is_some_and(|v| v.fields == [None, None, None, None]))
    };
    assert!(peers.steps_for(Duration::from_secs(5), back), "the map's own scene again");
    round::send(&mut peers, 2, [ClientControl::Answered(Answer::done(Ordered::Move))]);
    assert!(peers.steps_for(Duration::from_secs(5), |p| stats(p).kicked == 1), "the hostile answer ends its link");
}

const RULES: CycleRules =
    CycleRules { min_players: 2, lobby_wait: 0, load_timeout: 300, countdown: 90, round_limit: 1_800, results: 60 };

#[test]
fn a_rerun_holds_the_riders_control_messages_until_it_follows() {
    let mut peers = round::riders(2, Mode::Race, RULES, None).expect("two riders");
    for c in 0..2 {
        round::send(&mut peers, c, [ClientControl::Appearance(round::look()), ClientControl::Loaded { round: 0 }]);
    }
    let told = |p: &mut Peers| (0..2).all(|c| round::start(p, c).is_some());
    assert!(peers.steps_for(Duration::from_secs(20), told), "the start is told");
    let (r, t) = round::start(&peers, 0).expect("the start");
    let (l0, l1) = (link(&mut peers, 0), link(&mut peers, 1));
    let events = order(&mut peers, vec![WorldCommand::Place { link: l1, instance: 1, placement: Placement::Restart }]);
    assert!(events[0].refused && events[0].text.contains("countdown"), "{events:?}");
    for c in 0..2 {
        round::send(&mut peers, c, [ClientControl::StartAck { round: r }]);
    }
    let running = |p: &mut Peers| round::server_time(p, 0).is_some_and(|now| now >= f64::from(t) + 45.0);
    assert!(peers.steps_for(Duration::from_secs(30), running), "the GO and the jump");
    assert_eq!(round::instance(&peers, 0).map(|i| i.0), Some(InstanceState::Running));
    for c in 0..2 {
        round::send(&mut peers, c, [ssx_net::harness::ready(r)]);
    }
    peers.run_until(Duration::from_millis(500), |_| false);
    let at = Placement::At { position: [1.0, 2.0, 3.0], heading: 0.0 };
    let events = order(
        &mut peers,
        vec![
            WorldCommand::Freeze { link: l0, instance: 1, frozen: true },
            WorldCommand::Place { link: l1, instance: 1, placement: at },
            WorldCommand::Place { link: l1, instance: 1, placement: Placement::Restart },
        ],
    );
    let got = outcome(&events);
    println!("{got:#?}");
    assert_eq!(
        got.iter().map(|g| (g.0, g.1)).collect::<Vec<_>>(),
        [("freezeRider", false), ("spawnRider", true), ("respawnRider", false),]
    );
    assert!(got[1].2.contains("under way"), "{}", got[1].2);
    let rerun = |p: &mut Peers| {
        said(p, 0).frozen && matches!(said(p, 1).orders.front(), Some(SaidOrder::Place { rerun: true, .. }))
    };
    assert!(peers.steps_for(Duration::from_secs(5), rerun), "the freeze and the re-run reach their riders");
    let expected = SaidOrder::Place { round: r, placement: Placement::Restart, rerun: true };
    assert_eq!(said(&peers, 1).orders.front(), Some(&expected));
    assert_eq!(said(&peers, 1).start, None, "the re-run's start is its own: it comes after its Loaded");
    let events = order(&mut peers, vec![WorldCommand::Place { link: l1, instance: 1, placement: Placement::Restart }]);
    assert!(events[0].refused && events[0].text.contains("not followed"), "{events:?}");
    let before = stats(&peers);
    round::send(&mut peers, 1, [ClientControl::StartAck { round: r }, ClientControl::Followed(Followed::Rerun)]);
    let followed = |p: &mut Peers| stats(p).world_followed > before.world_followed;
    assert!(peers.steps_for(Duration::from_secs(5), followed), "the re-run is followed");
    let after = stats(&peers);
    assert_eq!(after.control_before_order, before.control_before_order + 1, "the control message before it dropped");
    assert_eq!(after.kicked, 0, "nobody is sent away for it");
    let starts = said(&peers, 1).starts;
    round::send(&mut peers, 1, [ClientControl::Loaded { round: r }]);
    let told = |p: &mut Peers| said(p, 1).start.is_some();
    assert!(peers.steps_for(Duration::from_secs(5), told), "the re-run's start is told");
    let (sr, st) = said(&peers, 1).start.expect("its start");
    let now = round::server_time(&peers, 1).expect("the server's time");
    assert!(
        sr == r && st > t + 90 && f64::from(st) <= now + 120.0,
        "the re-run's start {st} (the round's {t}, now {now})"
    );
    assert_eq!(said(&peers, 1).starts, starts + 1);
    assert_eq!(said(&peers, 0).start, Some((r, t)), "the other rider's start stays the round's");
    let events = order(&mut peers, vec![WorldCommand::Place { link: l1, instance: 1, placement: Placement::Restart }]);
    assert!(!events[0].refused, "followed: the next re-run is applied ({events:?})");
}

#[test]
fn an_instance_made_takes_a_moved_player_and_its_packages_stop_takes_it_down() {
    let mut peers = freeride();
    let l0 = link(&mut peers, 0);
    let spec = InstanceSpec::new("exp_rockies_peak_drop_1", Mode::Freeride, Rewinds::On, false, GhostStyle::Character)
        .expect("a spec");
    let setup = InstanceSetup { spec, capacity: 4, rounds: None };
    let events = order(
        &mut peers,
        vec![
            WorldCommand::Create { id: 2, setup: setup.clone() },
            WorldCommand::Create { id: 2, setup: setup.clone() },
            WorldCommand::Move { link: l0, to: 2 },
            WorldCommand::Place { link: l0, instance: 2, placement: Placement::Restart },
        ],
    );
    let got = outcome(&events);
    println!("{got:#?}");
    assert_eq!(
        got.iter().map(|g| (g.0, g.1)).collect::<Vec<_>>(),
        [("createInstance", false), ("createInstance", true), ("setPlayerInstance", false), ("respawnRider", true),]
    );
    assert!(got[3].2.contains("not followed"), "a placement waits for the move to be followed: {}", got[3].2);
    let moved =
        |p: &mut Peers| said(p, 0).moved == Some(2) && roster(p, 0).instance.as_ref().is_some_and(|i| i.id == 2);
    assert!(peers.steps_for(Duration::from_secs(5), moved), "the client is moved and the new instance replicates");
    assert!(roster(&peers, 1).instance.as_ref().is_some_and(|i| i.id == 1), "the other rider stays");
    round::send(&mut peers, 0, [ClientControl::Followed(Followed::Moved)]);
    peers.dress(0, CHARACTER).expect("a look");
    assert!(peers.steps_for(Duration::from_secs(5), |p| p.riding(0)), "ready in the new instance");
    let events = order(&mut peers, vec![WorldCommand::Place { link: l0, instance: 2, placement: Placement::Restart }]);
    assert!(!events[0].refused, "{events:?}");
    let room = |p: &Peers, id: u16| p.server.world().resource::<Instances>().by_id(id).map(|s| s.room);
    let made_in = room(&peers, 2).expect("instance 2's room");
    let events = order(&mut peers, vec![WorldCommand::Withdraw]);
    assert!(!events[0].refused, "{events:?}");
    let back = |p: &mut Peers| said(p, 0).moved == Some(1) && roster(p, 0).instance.as_ref().is_some_and(|i| i.id == 1);
    assert!(peers.steps_for(Duration::from_secs(5), back), "back in instance 1");
    assert_eq!(stats(&peers).kicked, 0);
    let events = order(&mut peers, vec![WorldCommand::Create { id: 3, setup }]);
    assert!(!events[0].refused, "{events:?}");
    assert_eq!(room(&peers, 3), Some(made_in), "the room taken down is given again");
    logged(&mut peers);
    let entity = peers.client_entities[0];
    peers.clients[0].world_mut().trigger(Disconnect { entity });
    let left = |p: &mut Peers| p.server.world().resource::<WorldLog>().events.len() == 3;
    assert!(peers.steps_for(Duration::from_secs(10), left), "the leave resolves the three orders");
    let resolved = logged(&mut peers);
    let got: Vec<_> = resolved.iter().map(|e| (e.call, e.refused, e.settles)).collect();
    assert_eq!(
        got,
        [("setPlayerInstance", true, true), ("respawnRider", true, true), ("the package's stop", true, false)],
        "{resolved:?}"
    );
    assert!(resolved.iter().all(|e| e.text.contains("the player left before its client answered")), "{resolved:?}");
}

fn unit_box() -> Arc<PropShape> {
    let v = glam::Vec3::new;
    let c = [v(0., 0., 0.), v(1., 0., 0.), v(1., 1., 0.), v(0., 1., 0.)];
    let t = [v(0., 0., 1.), v(1., 0., 1.), v(1., 1., 1.), v(0., 1., 1.)];
    let quad = |a, b, c, d| [[a, b, c], [a, c, d]];
    let quads = [
        quad(c[0], c[3], c[2], c[1]),
        quad(t[0], t[1], t[2], t[3]),
        quad(c[0], c[1], t[1], t[0]),
        quad(c[1], c[2], t[2], t[1]),
        quad(c[2], c[3], t[3], t[2]),
        quad(c[3], c[0], t[0], t[3]),
    ];
    let tris: Vec<_> = quads.into_iter().flatten().collect();
    Arc::new(PropShape::new(&tris).expect("a box"))
}

fn at(x: f32) -> PropTransform {
    PropTransform { position: [x, 0.0, 0.0], rotation: [0.0, 0.0, 0.0, 1.0], scale: 2.0 }
}

fn tick_of(e: &WorldEvent) -> u32 {
    e.text.rsplit("from tick ").next().and_then(|t| t.parse().ok()).expect("a tick")
}

#[test]
fn props_are_placed_ahead_and_replicate_and_a_packages_stop_removes_them() {
    let mut peers = freeride();
    let create = |key, x| WorldCommand::Prop {
        instance: 1,
        key,
        change: PropCommand::Create { object: "ssx:object/box".into(), shape: unit_box(), transform: at(x) },
    };
    let events = order(
        &mut peers,
        vec![
            create(11, 10.0),
            create(11, 20.0),
            WorldCommand::Prop {
                instance: 3,
                key: 12,
                change: PropCommand::Create { object: "ssx:object/box".into(), shape: unit_box(), transform: at(0.0) },
            },
            create(13, 30.0),
            WorldCommand::Prop { instance: 1, key: 14, change: PropCommand::Remove },
        ],
    );
    let got = outcome(&events);
    println!("{got:#?}");
    assert_eq!(
        got.iter().map(|g| (g.0, g.1)).collect::<Vec<_>>(),
        [
            ("createProp", false),
            ("createProp", true),
            ("createProp", true),
            ("createProp", false),
            ("removeProp", true)
        ]
    );
    assert!(got[1].2.contains("placed already"), "{}", got[1].2);
    assert!(got[2].2.contains("instance 3"), "{}", got[2].2);
    assert!(events.iter().all(|e| e.settles), "a prop order settles with the server's outcome");
    assert_eq!(events.iter().map(|e| e.prop).collect::<Vec<_>>(), [Some(11), Some(11), Some(12), Some(13), Some(14)]);
    let from = tick_of(&events[0]);
    assert!(from > 0, "placed from a tick ahead");
    let placed = |p: &mut Peers| (0..2).all(|c| roster(p, c).props.as_ref().is_some_and(|v| v.spans().len() == 2));
    assert!(peers.steps_for(Duration::from_secs(5), placed), "the props reach the riders");
    let view = roster(&peers, 0).props.clone().expect("the view");
    assert_eq!(view.objects(), ["ssx:object/box"]);
    assert!(view.spans().iter().all(|s| s.from == from && s.until.is_none()), "{view:?}");
    assert_eq!(view.spans()[0].transform, at(10.0));
    let events = order(
        &mut peers,
        vec![
            WorldCommand::Prop { instance: 1, key: 11, change: PropCommand::Move { transform: at(15.0) } },
            WorldCommand::Prop { instance: 1, key: 13, change: PropCommand::Remove },
        ],
    );
    assert_eq!(
        outcome(&events).iter().map(|g| (g.0, g.1)).collect::<Vec<_>>(),
        [("moveProp", false), ("removeProp", false)]
    );
    let (moved, removed) = (tick_of(&events[0]), tick_of(&events[1]));
    assert!(moved > from && removed >= moved, "orders take effect in their order: {from} {moved} {removed}");
    let changed = |p: &mut Peers| roster(p, 1).props.as_ref().is_some_and(|v| v.spans().len() == 3);
    assert!(peers.steps_for(Duration::from_secs(5), changed), "the move and the removal reach the riders");
    let view = roster(&peers, 1).props.clone().expect("the view");
    let spans: Vec<_> = view.spans().iter().map(|s| (s.transform.position[0], s.from, s.until)).collect();
    assert_eq!(spans, [(10.0, from, Some(moved)), (15.0, moved, None), (30.0, from, Some(removed))]);
    peers.add_client(3).expect("client 2");
    let late = |p: &mut Peers| p.connected(2) && roster(p, 2).props.as_ref().is_some_and(|v| !v.is_empty());
    assert!(peers.steps_for(Duration::from_secs(10), late), "the late joiner gets the props");
    let live = |v: &ssx_net_proto::props::PropsView| v.spans().iter().filter(|s| s.until.is_none()).count();
    assert_eq!(roster(&peers, 2).props.as_ref().map(live), Some(1));
    let events = order(&mut peers, vec![WorldCommand::Withdraw]);
    assert_eq!(outcome(&events).iter().map(|g| (g.0, g.1)).collect::<Vec<_>>(), [("the package's stop", false)]);
    let gone = |p: &mut Peers| (0..3).all(|c| roster(p, c).props.as_ref().is_some_and(|v| live(v) == 0));
    assert!(peers.steps_for(Duration::from_secs(5), gone), "the props are removed");
    assert_eq!(stats(&peers).props_view_failed, 0);
}
