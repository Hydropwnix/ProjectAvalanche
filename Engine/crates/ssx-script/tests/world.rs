use std::sync::Arc;
use std::time::Duration;

use ssx_content::ContentId;
use ssx_content::manifest::{Files, Scripts};
use ssx_script::Limits;
use ssx_script::host::game::{Catalog, ContentMeta};
use ssx_script::host::limits::Budgets;
use ssx_script::host::loopback::Loopback;
use ssx_script::host::package::PackageScripts;
use ssx_script::host::server::rights::{Decision, Holder, PRIVILEGED, Rights};
use ssx_script::host::server::world::{
    NewInstance, Placement, PropChange, PropPlacement, SceneChange, SceneField, WeatherSet, WorldKind, WorldOrder,
};
use ssx_script::host::server::{InstanceFrame, PlayerView, ServerEvent, ServerFrame};
use ssx_script::host::{ClientId, CommandOrigin, HostConfig, ScriptHost, Side};

fn config(side: Side) -> HostConfig {
    let mut c = HostConfig::new(side);
    let b: &mut Budgets = &mut c.limits.budgets;
    (b.call, b.call_backstop) = (Limits::MAX_CHECKPOINTS, Duration::from_secs(2));
    (b.chain, b.chain_backstop) = (u64::MAX, Duration::from_secs(4));
    (b.tick, b.tick_checkpoints, b.tick_backstop) = (Duration::from_secs(4), u64::MAX, Duration::from_secs(4));
    c
}

fn server(name: &str, src: &str, world: bool) -> PackageScripts {
    on_command(name, "go", src, world)
}

fn on_command(name: &str, command: &str, src: &str, world: bool) -> PackageScripts {
    let scripts = Scripts { client: vec![], server: vec!["server/*.luau".into()], shared: vec![] };
    let src = format!("addCommandHandler('{command}', function()\n{src}\nend)");
    let files = [("server/main.luau".to_string(), src)];
    let limits = config(Side::Server).limits;
    let mut p = PackageScripts::from_memory(
        name,
        Side::Server,
        &scripts,
        &Files::default(),
        toml::Table::new(),
        &files,
        &limits,
    )
    .unwrap();
    p.grants.world = world;
    p
}

fn out(h: &ScriptHost, name: &str) -> Vec<String> {
    h.take_output(name).map(|o| o.lines).unwrap_or_default()
}

fn id(s: &str) -> ContentId {
    s.parse().unwrap()
}

struct Granted(Vec<(&'static str, &'static str)>);

impl Rights for Granted {
    fn check(&self, holder: Holder<'_>, right: &str) -> Result<Decision, String> {
        let default = right.strip_prefix("function.").is_some_and(|f| !PRIVILEGED.contains(&f));
        let allowed = match holder {
            Holder::Package(name) => default || self.0.iter().any(|(p, r)| *p == name && *r == right),
            Holder::Player(_) => false,
        };
        Ok(Decision { allowed, why: if allowed { "allowed".into() } else { "nothing grants it".into() } })
    }

    fn generation(&self) -> u64 {
        0
    }

    fn reason(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

struct Denied(&'static str);

impl Rights for Denied {
    fn check(&self, holder: Holder<'_>, right: &str) -> Result<Decision, String> {
        let default = right.strip_prefix("function.").is_some_and(|f| !PRIVILEGED.contains(&f));
        let allowed = matches!(holder, Holder::Package(_)) && default && right != format!("function.{}", self.0);
        Ok(Decision { allowed, why: if allowed { "allowed".into() } else { "a group denies it".into() } })
    }

    fn generation(&self) -> u64 {
        0
    }

    fn reason(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

fn catalog() -> Arc<Catalog> {
    let mut c = Catalog::default();
    let meta = ContentMeta { source: "ssx".into(), layer: "L0 base" };
    for i in [
        "ssx:lighting/alps_dawn",
        "ssx:lighting/alps_night",
        "ssx:postfx/whiteout",
        "ava:sky/storm",
        "ssx:character/elise",
        "ava:gamemode/tag",
        "ava:lighting/own",
        "ssx:object/box",
        "ssx:object/rail",
    ] {
        c.ids.insert(id(i), meta.clone());
    }
    Arc::new(c)
}

fn player(client: ClientId, instance: u16, rider: u16, progress: &'static str) -> PlayerView {
    PlayerView {
        client,
        name: format!("P{}", client.0),
        instance: Some(instance),
        rider: Some(rider),
        progress,
        status: "riding",
        ping_ms: 40,
        position: Some([0.0; 3]),
        velocity: Some([0.0; 3]),
        run: None,
    }
}

fn instance(id: u16, mode: &str, state: &'static str) -> InstanceFrame {
    InstanceFrame {
        id,
        mode: mode.into(),
        drop: "alps0101".into(),
        state,
        round: 2,
        clock_ms: 0.0,
        standings: Vec::new(),
        scene: Vec::new(),
        props: Vec::new(),
    }
}

struct Session {
    s: Loopback,
    a: ClientId,
    b: ClientId,
    frame: ServerFrame,
}

const PRELUDE: &str = "local P = getPlayers(); local a, b = P[1], P[2]\n\
                       local I = getInstances(); local i1, i2 = I[1], I[2]\n";

fn session(packages: &[(&str, &str, bool)]) -> Session {
    let mut s = Loopback::new(config(Side::Server)).unwrap();
    s.server.set_catalog(catalog());
    for (name, src, world) in packages {
        s.server.start(server(name, &format!("{PRELUDE}{src}"), *world)).unwrap();
    }
    let (a, _) = s.connect(ScriptHost::new(config(Side::Client)).unwrap(), "P1").unwrap();
    let (b, _) = s.connect(ScriptHost::new(config(Side::Client)).unwrap(), "P2").unwrap();
    let frame = ServerFrame {
        now: Duration::from_millis(33),
        instances: vec![instance(1, "race", "lobby"), instance(2, "freeride", "running")],
        players: vec![player(a, 1, 0, "loaded"), player(b, 2, 0, "dressed")],
        events: Vec::new(),
        making: Vec::new(),
    };
    s.server.server_frame(frame.clone()).unwrap();
    Session { s, a, b, frame }
}

impl Session {
    fn go(&mut self, package: &str) -> (Vec<String>, Vec<WorldOrder>) {
        self.s.server.execute_command(CommandOrigin::Console, "go").unwrap();
        let printed = out(&self.s.server, package);
        self.frame.now += Duration::from_millis(33);
        let orders = self.s.server.server_frame(self.frame.clone()).unwrap();
        (printed, orders.world)
    }
}

fn order(package: &str, kind: WorldKind) -> WorldOrder {
    WorldOrder { package: package.into(), kind }
}

#[test]
fn rider_orders_are_ordered_or_refused_with_their_reason() {
    let src = "print(spawnRider(a, {x = 1, y = 2, z = 3}, 90))\n\
               print(respawnRider(a))\n\
               print(respawnRider(b))\n\
               print(freezeRider(a))\n\
               print(freezeRider(a, false))\n\
               print(setRiderCharacter(a, 'ssx:character/elise'))\n\
               print(setRiderCharacter(b, 'ssx:character/moby'))";
    let mut t = session(&[("gm", src, true)]);
    let before = t.s.server.element_count();
    let (lines, orders) = t.go("gm");
    let answers: Vec<&String> = lines.iter().filter(|l| !l.contains(": refused: ")).collect();
    assert_eq!(answers[0], "true\tnil");
    assert_eq!(answers[1], "false\tthe rider has a placement this tick already");
    assert_eq!(answers[2], "false\tthe player's level is not up (its progress is dressed)");
    assert_eq!(answers[3], "true\tnil");
    assert_eq!(answers[4], "false\tthe rider has a freeze order this tick already");
    assert_eq!(answers[5], "true\tnil");
    assert_eq!(answers[6], "false\tssx:character/moby: the session's content has no such rider");
    assert_eq!(lines.iter().filter(|l| l.contains(": refused: ")).count(), 4, "each refusal noted: {lines:?}");
    let a = t.a;
    let at = Placement::At { position: [1.0, 2.0, 3.0], heading: 90.0 };
    assert_eq!(
        orders,
        [
            order("gm", WorldKind::Place { client: a, instance: 1, placement: at }),
            order("gm", WorldKind::Freeze { client: a, instance: 1, frozen: true }),
            order("gm", WorldKind::Character { client: a, instance: 1, character: id("ssx:character/elise") }),
        ]
    );
    assert_eq!(t.s.server.element_count(), before, "the host applies none of them");
}

#[test]
fn scene_calls_order_changes_and_refuse_with_their_reason() {
    let src = "print(setLighting(i1, 'ssx:lighting/alps_night', 2.5))\n\
               print(setLighting(i1, 'ava:lighting/own'))\n\
               print(setLighting(i1, 'ssx:lighting/alps_noon'))\n\
               print(setSky(i1, 'ava:sky/storm'))\n\
               print(setWeather(i2, {precipitation = 0.5, windDirection = {x = 0, y = 0, z = 0.5}}))\n\
               print(setWeather(i2, {}))\n\
               print(setWeather(i2, {windDirection = {x = 0, y = 0, z = 0}}))\n\
               print(setPostFx(i1, nil, 1))\n\
               print(pcall(setLighting, i1, 'ssx:lighting/alps_dawn', 61))";
    let mut t = session(&[("gm", src, true)]);
    let (lines, orders) = t.go("gm");
    let answers: Vec<&String> = lines.iter().filter(|l| !l.contains(": refused: ")).collect();
    assert_eq!(answers[0], "true\tnil");
    assert!(answers[1].starts_with("false\tava:lighting/own: a lighting preset of the disc by id"), "{answers:?}");
    assert_eq!(answers[2], "false\tssx:lighting/alps_noon: the session's content has no such lighting");
    assert_eq!(answers[3], "true\tnil");
    assert_eq!(answers[4], "true\tnil");
    assert_eq!(answers[5], "false\tthe weather names no channel (precipitation, windSpeed, windDirection)");
    assert_eq!(answers[6], "false\tthe wind direction is no direction (its length is 0)");
    assert_eq!(answers[7], "true\tnil");
    assert!(answers[8].starts_with("false\t") && answers[8].contains("bad argument #3"), "{answers:?}");
    let weather = WeatherSet { precipitation: Some(0.5), wind_speed: None, wind_direction: Some([0.0, 0.0, 1.0]) };
    let lighting = SceneChange::Lighting { id: id("ssx:lighting/alps_night"), blend: 2.5 };
    assert_eq!(
        orders,
        [
            order("gm", WorldKind::Scene { instance: 1, change: lighting }),
            order("gm", WorldKind::Scene { instance: 1, change: SceneChange::Sky { id: id("ava:sky/storm") } }),
            order("gm", WorldKind::Scene { instance: 2, change: SceneChange::Weather(weather) }),
            order(
                "gm",
                WorldKind::Scene { instance: 1, change: SceneChange::Clear { field: SceneField::PostFx, blend: 1.0 } }
            ),
        ]
    );
}

#[test]
fn the_caps_refuse_with_their_reason_and_free_again() {
    let scene = "for k = 1, 5 do print(setLighting(i1, k % 2 == 0 and 'ssx:lighting/alps_dawn' or 'ssx:lighting/alps_night')) end";
    let mut t = session(&[("one", scene, true), ("two", scene, true), ("three", scene, true)]);
    t.s.server.execute_command(CommandOrigin::Console, "go").unwrap();
    let all: Vec<String> = ["one", "two", "three"]
        .iter()
        .flat_map(|p| out(&t.s.server, p))
        .filter(|l| !l.contains(": refused: "))
        .collect();
    assert_eq!(all.iter().filter(|l| *l == "true\tnil").count(), 8, "{all:?}");
    assert!(all[4].contains("made 4 scene changes in the last second (at most 4)"), "{all:?}");
    assert!(all[14].contains("scene changes of instance 1 in the last second (at most 8)"), "{all:?}");
    t.frame.now += Duration::from_millis(1100);
    t.s.server.server_frame(t.frame.clone()).unwrap();
    let (lines, _) = t.go("one");
    assert_eq!(lines.iter().filter(|l| *l == "true\tnil").count(), 4, "{lines:?}");

    let src = "print(freezeRider(a)); print(freezeRider(b))";
    let mut t = session(&[("gm", src, true)]);
    let mut answers = Vec::new();
    for _ in 0..9 {
        answers.extend(t.go("gm").0.into_iter().filter(|l| !l.contains(": refused: ")));
    }
    assert_eq!(answers.iter().filter(|l| *l == "true\tnil").count(), 16, "{answers:?}");
    assert_eq!(answers[16], "false\tthe package gave 16 rider orders in the last second (at most 16)");
    let src = "print(respawnRider(a))";
    let mut t = session(&[("gm", src, true)]);
    let mut answers = Vec::new();
    for _ in 0..3 {
        answers.extend(t.go("gm").0.into_iter().filter(|l| !l.contains(": refused: ")));
    }
    assert_eq!(answers[..2], ["true\tnil", "true\tnil"]);
    assert_eq!(answers[2], "false\tthe rider was placed 2 times in the last second (at most 2)");
}

#[test]
fn the_rights_decide_and_create_instance_is_privileged() {
    let src = "print(setSky(i1, 'ava:sky/storm'))";
    let mut t = session(&[("gm", src, true)]);
    t.s.server.set_rights(Arc::new(Denied("setSky")));
    let (lines, orders) = t.go("gm");
    assert!(
        lines.iter().any(|l| l.contains("access denied: gm does not hold function.setSky: a group denies it")),
        "{lines:?}"
    );
    assert!(orders.is_empty());

    let src = "local i, why = createInstance({mode = 'race', capacity = 12}, 'alps0101', 'ava:map/bowl')\n\
               print(tostring(i ~= nil), why)\n\
               if i then print(#getInstances(), getElementType(i)) end";
    let mut t = session(&[("gm", src, true)]);
    let (lines, orders) = t.go("gm");
    assert!(lines[1].starts_with("false\tgm does not hold function.createInstance: this host has no ACL"), "{lines:?}");
    assert!(orders.is_empty());
    t.s.server.set_rights(Arc::new(Granted(vec![("gm", "function.createInstance")])));
    let (lines, orders) = t.go("gm");
    assert_eq!(lines, ["true\tnil", "3\tinstance"]);
    let made = NewInstance {
        id: 3,
        mode: "race".into(),
        levels: vec!["alps0101".into(), "ava:map/bowl".into()],
        capacity: Some(12),
        gamemode: None,
    };
    assert_eq!(orders, [order("gm", WorldKind::Create(made))]);
    t.s.server.start(on_command("count", "n", "print(#getInstances())", true)).unwrap();
    t.s.server.execute_command(CommandOrigin::Console, "n").unwrap();
    assert_eq!(out(&t.s.server, "count"), ["3"], "kept while the server applies it");
    t.frame.now += Duration::from_millis(33);
    t.s.server.server_frame(t.frame.clone()).unwrap();
    t.s.server.execute_command(CommandOrigin::Console, "n").unwrap();
    assert_eq!(out(&t.s.server, "count"), ["2"], "the frame after lacks it: let go");
}

#[test]
fn moves_countdowns_and_single_player() {
    let src = "print(setPlayerInstance(a, i2))\n\
               print(setPlayerInstance(b, i2))\n\
               print(startCountdown(i1))\n\
               print(startCountdown(i2))";
    let mut t = session(&[("gm", src, true)]);
    let (lines, orders) = t.go("gm");
    let answers: Vec<&String> = lines.iter().filter(|l| !l.contains(": refused: ")).collect();
    assert_eq!(answers[0], "true\tnil");
    assert_eq!(answers[1], "false\tthe player is in instance 2 already");
    assert_eq!(answers[2], "true\tnil");
    assert_eq!(answers[3], "false\ta freeride has no rounds");
    let a = t.a;
    assert_eq!(
        orders,
        [
            order("gm", WorldKind::Move { client: a, to: 2 }),
            order("gm", WorldKind::Countdown { instance: 1, round: 2 })
        ]
    );
    let (lines, _) = t.go("gm");
    assert!(lines.iter().any(|l| l.starts_with("false\tthe player was moved 0.0")), "{lines:?}");

    let src = "print(setPlayerInstance(a, i2)); print(startCountdown(i1)); \
               print(setRiderCharacter(a, 'ssx:character/elise'))";
    let mut t = session(&[("gm", src, true)]);
    t.s.server.set_single_player();
    t.frame.instances[0].state = "running";
    t.s.server.server_frame(t.frame.clone()).unwrap();
    let (lines, orders) = t.go("gm");
    let answers: Vec<&String> = lines.iter().filter(|l| !l.contains(": refused: ")).collect();
    assert_eq!(answers[0], "false\tsingle player has one instance, the level ridden");
    assert_eq!(answers[1], "true\tnil");
    assert_eq!(answers[2], "true\tnil");
    let elise: ContentId = "ssx:character/elise".parse().unwrap();
    assert_eq!(
        orders,
        [
            order("gm", WorldKind::Countdown { instance: 1, round: 2 }),
            order("gm", WorldKind::Character { client: a, instance: 1, character: elise })
        ]
    );
}

#[test]
fn an_orders_outcome_reaches_its_package_alone() {
    let handler = "addEventHandler('onWorldOrder', root, function(call, player, instance, done, reason)\n\
                   print(call, player == a, instance == i1, instance == nil, done, reason) end)";
    let mut t = session(&[("gm", handler, true)]);
    let other = on_command("other", "go2", &format!("{PRELUDE}{handler}"), true);
    t.s.server.start(other).unwrap();
    t.s.server.execute_command(CommandOrigin::Console, "go").unwrap();
    t.s.server.execute_command(CommandOrigin::Console, "go2").unwrap();
    let outcome = |package: &str, call, client, instance, reason: Option<&str>| ServerEvent::WorldOutcome {
        package: package.into(),
        call,
        client,
        instance,
        done: reason.is_none(),
        reason: reason.map(str::to_string),
        prop: None,
    };
    let long = format!("no ground\u{7} {}", "x".repeat(300));
    t.frame.events = vec![
        outcome("gm", "spawnRider", Some(t.a), Some(1), Some(&long)),
        outcome("gm", "setPostFx", None, Some(1), None),
        outcome("gm", "createInstance", None, Some(9), Some("the level is not on this server")),
        outcome("other", "freezeRider", Some(t.b), Some(2), None),
        outcome("gm", "print", None, None, None),
        outcome("stopped", "spawnRider", Some(t.a), Some(1), None),
    ];
    t.frame.now += Duration::from_millis(33);
    t.s.server.server_frame(t.frame.clone()).unwrap();
    t.frame.events.clear();
    let gm = out(&t.s.server, "gm");
    let reason = format!("no ground {}", "x".repeat(256 - "no ground ".len()));
    assert_eq!(
        gm,
        [
            format!("spawnRider\ttrue\ttrue\tfalse\tfalse\t{reason}"),
            "setPostFx\tfalse\ttrue\tfalse\ttrue\tnil".to_string(),
            "createInstance\tfalse\tfalse\ttrue\tfalse\tthe level is not on this server".to_string(),
        ]
    );
    assert_eq!(out(&t.s.server, "other"), ["freezeRider\tfalse\tfalse\tfalse\ttrue\tnil"]);
}

#[test]
fn the_calls_need_world_and_a_stop_withdraws() {
    let src = "print(type(setLighting), type(spawnRider), type(createInstance))";
    let mut t = session(&[("plain", src, false)]);
    assert_eq!(t.go("plain").0, ["nil\tnil\tnil"]);

    let src = "print(setLighting(i1, 'ssx:lighting/alps_night'))";
    let mut t = session(&[("gm", src, true)]);
    let (_, orders) = t.go("gm");
    assert_eq!(orders.len(), 1);
    t.frame.instances[0].scene = vec![(SceneField::Lighting, "gm".into())];
    t.s.server.server_frame(t.frame.clone()).unwrap();
    t.s.server.execute_command(CommandOrigin::Console, "go").unwrap();
    t.s.server.stop("gm", "test");
    t.frame.now += Duration::from_millis(33);
    let orders = t.s.server.server_frame(t.frame.clone()).unwrap();
    assert!(orders.world.is_empty(), "its order not yet handed out is dropped");
    assert_eq!(orders.withdrawn, ["gm"]);
    let _ = t.b;
}

fn package(name: &str, src: &str) -> PackageScripts {
    let scripts = Scripts { client: vec![], server: vec!["server/*.luau".into()], shared: vec![] };
    let files = [("server/main.luau".to_string(), src.to_string())];
    let limits = config(Side::Server).limits;
    let mut p = PackageScripts::from_memory(
        name,
        Side::Server,
        &scripts,
        &Files::default(),
        toml::Table::new(),
        &files,
        &limits,
    )
    .unwrap();
    p.grants.world = true;
    p
}

const PROPS: &str = "addCommandHandler('make', function()\n\
                       local i1 = getInstances()[1]\n\
                       box = createProp(i1, 'ssx:object/box', {x = 1, y = 2, z = 3}, {x = 0, y = 90, z = 0}, 2)\n\
                       print(box ~= nil)\n\
                       print(createProp(i1, 'ssx:object/none', {x = 0, y = 0, z = 0}))\n\
                       rail = createProp(i1, 'ssx:object/rail', {x = 5, y = 0, z = 0})\n\
                     end)\n\
                     addCommandHandler('move', function()\n\
                       print(moveProp(box, {x = 2, y = 2, z = 3}))\n\
                       print(moveProp(box, {x = 3, y = 2, z = 3}))\n\
                       print(moveProp(getInstances()[1], {x = 3, y = 2, z = 3}))\n\
                     end)\n\
                     addCommandHandler('alive', function() print(isElement(box), isElement(rail)) end)\n\
                     addCommandHandler('drop', function() print(removeProp(box)) print(isElement(box)) end)\n\
                     addCommandHandler('flood', function()\n\
                       local i1, why = getInstances()[1], nil\n\
                       for k = 1, 20 do local p, w = createProp(i1, 'ssx:object/box', {x = k, y = 0, z = 0}) why = w or why end\n\
                       print(why)\n\
                     end)\n\
                     addEventHandler('onWorldOrder', root, function(call, player, instance, done, reason, prop)\n\
                       print(call, done, reason, prop == box, prop == rail, prop == nil)\n\
                     end)";

#[test]
fn props_are_placed_moved_and_removed_through_their_elements() {
    let mut t = session(&[]);
    t.s.server.start(package("gm", PROPS)).unwrap();
    let run = |t: &mut Session, command: &str| {
        t.s.server.execute_command(CommandOrigin::Console, command).unwrap();
        let printed: Vec<String> = out(&t.s.server, "gm").into_iter().filter(|l| !l.contains(": refused: ")).collect();
        t.frame.now += Duration::from_millis(33);
        let orders = t.s.server.server_frame(t.frame.clone()).unwrap();
        t.frame.events.clear();
        (printed, orders.world)
    };
    let (lines, orders) = run(&mut t, "make");
    assert_eq!(lines[0], "true");
    assert_eq!(lines[1], "nil\tssx:object/none: the session's content has no such object");
    let [box_order, rail_order] = &orders[..] else { panic!("{orders:?}") };
    let WorldKind::Prop { instance: 1, prop: bx, change: PropChange::Create { object, placement } } = &box_order.kind
    else {
        panic!("{box_order:?}")
    };
    assert_eq!(*object, id("ssx:object/box"));
    assert_eq!(*placement, PropPlacement::of([1.0, 2.0, 3.0], [0.0, 90.0, 0.0], 2.0));
    let h = std::f32::consts::FRAC_1_SQRT_2;
    let q = placement.rotation;
    assert!((q[0]).abs() < 1e-6 && (q[1] - h).abs() < 1e-6 && q[2].abs() < 1e-6 && (q[3] - h).abs() < 1e-6, "{q:?}");
    let WorldKind::Prop { prop: rail, .. } = rail_order.kind else { panic!("{rail_order:?}") };
    let (lines, orders) = run(&mut t, "move");
    assert_eq!(lines[0], "true\tnil");
    assert_eq!(lines[1], "false\tthe prop has a move this tick already");
    assert!(lines[2].starts_with("false\telement ") && lines[2].ends_with(" is not a prop"), "{lines:?}");
    let moved = PropPlacement::of([2.0, 2.0, 3.0], [0.0; 3], 1.0);
    let change = PropChange::Move { placement: moved };
    assert_eq!(orders, [order("gm", WorldKind::Prop { instance: 1, prop: *bx, change })]);
    let outcome = |prop, done: bool| ServerEvent::WorldOutcome {
        package: "gm".into(),
        call: "createProp",
        client: None,
        instance: Some(1),
        done,
        reason: (!done).then(|| "too large".to_string()),
        prop: Some(prop),
    };
    t.frame.events = vec![outcome(*bx, true), outcome(rail, false)];
    t.frame.instances[0].props = vec![*bx];
    t.frame.now += Duration::from_millis(33);
    t.s.server.server_frame(t.frame.clone()).unwrap();
    t.frame.events.clear();
    let told = ["createProp\ttrue\tnil\ttrue\tfalse\tfalse", "createProp\tfalse\ttoo large\tfalse\ttrue\tfalse"];
    assert_eq!(out(&t.s.server, "gm"), told);
    assert_eq!(run(&mut t, "alive").0, ["true\tfalse"]);
    t.frame.instances[0].props.clear();
    run(&mut t, "alive");
    assert_eq!(run(&mut t, "alive").0, ["false\tfalse"]);
    let (_, orders) = run(&mut t, "make");
    let WorldKind::Prop { prop: bx, .. } = orders[0].kind else { panic!("{orders:?}") };
    let (lines, orders) = run(&mut t, "drop");
    assert_eq!(lines, ["true\tnil", "false"]);
    assert_eq!(orders, [order("gm", WorldKind::Prop { instance: 1, prop: bx, change: PropChange::Remove })]);
    t.frame.now += Duration::from_secs(1);
    t.s.server.server_frame(t.frame.clone()).unwrap();
    let (lines, orders) = run(&mut t, "flood");
    assert_eq!(lines, ["the package gave 16 prop orders in the last second (at most 16)"]);
    assert_eq!(orders.len(), 16);
    t.s.server.stop("gm", "test");
    t.frame.now += Duration::from_millis(33);
    let orders = t.s.server.server_frame(t.frame.clone()).unwrap();
    assert!(orders.world.is_empty(), "{:?}", orders.world);
    assert_eq!(orders.withdrawn, ["gm"]);
}
