use std::time::Duration;

use ssx_content::manifest::{Action, Files, Scripts};
use ssx_script::Limits;
use ssx_script::host::book::SettingsBook;
use ssx_script::host::book::actions::Bound;
use ssx_script::host::game::{ActionEvent, ActionsFrame, GameFrame};
use ssx_script::host::package::PackageScripts;
use ssx_script::host::{HostConfig, ScriptHost, Side};

fn action(id: &str) -> Action {
    Action { id: id.into(), title: id.to_uppercase(), description: String::new(), key: None }
}

fn package(name: &str, api: u32, actions: &[&str], src: &str) -> PackageScripts {
    let scripts = Scripts { client: vec!["client/**/*.luau".into()], server: vec![], shared: vec![] };
    let files = [("client/main.luau".to_string(), src.to_string())];
    let limits = HostConfig::new(Side::Client).limits;
    let mut p = PackageScripts::from_memory(
        name,
        Side::Client,
        &scripts,
        &Files::default(),
        toml::Table::new(),
        &files,
        &limits,
    )
    .unwrap();
    p.api = api;
    p.actions = actions.iter().map(|a| action(a)).collect();
    p
}

fn host(book: &SettingsBook) -> ScriptHost {
    let mut c = HostConfig::new(Side::Client);
    let b = &mut c.limits.budgets;
    (b.call, b.call_backstop) = (Limits::MAX_CHECKPOINTS, Duration::from_secs(2));
    (b.chain, b.chain_backstop) = (u64::MAX, Duration::from_secs(4));
    (b.tick, b.tick_checkpoints, b.tick_backstop) = (Duration::from_secs(4), u64::MAX, Duration::from_secs(4));
    c.limits.game.frame_bound = Duration::from_secs(4);
    c.book = Some(book.clone());
    ScriptHost::new(c).unwrap()
}

fn out(h: &ScriptHost, name: &str) -> Vec<String> {
    h.take_output(name).map(|o| o.lines).unwrap_or_default()
}

fn frame(t: u64, events: &[(&str, &str, bool)], held: &[(&str, &str)]) -> GameFrame {
    let events = events
        .iter()
        .map(|(p, a, down)| ActionEvent { package: (*p).into(), action: (*a).into(), down: *down })
        .collect();
    let held = held.iter().map(|(p, a)| ((*p).to_string(), (*a).to_string())).collect();
    GameFrame { now: Duration::from_millis(t * 16), actions: ActionsFrame { events, held }, ..GameFrame::default() }
}

#[test]
fn a_package_hears_its_own_actions() {
    let book = SettingsBook::new();
    let h = host(&book);
    let src = "addEventHandler('onClientAction', root, function(a, down) \
                 print(a, down, input.isDown('horn'), input.isDown('lights')) end)";
    h.start(package("car", 2, &["horn", "lights"], src)).unwrap();
    h.start(package("bus", 2, &["horn"], "addEventHandler('onClientAction', root, function(a) print('bus', a) end)"))
        .unwrap();
    assert!(book.has_actions("car") && book.has_actions("bus"));
    let events = [("car", "horn", true), ("bus", "horn", true), ("car", "lights", true), ("car", "horn", false)];
    h.frame(frame(1, &events, &[("car", "lights"), ("bus", "horn")])).unwrap();
    assert_eq!(
        out(&h, "car"),
        ["horn\ttrue\tfalse\ttrue", "lights\ttrue\tfalse\ttrue", "horn\tfalse\tfalse\ttrue"],
        "the held set is the frame's, read by the calling package"
    );
    assert_eq!(out(&h, "bus"), ["bus\thorn"]);
    h.stop("car", "test");
    assert!(!book.has_actions("car") && book.has_actions("bus"));
}

#[test]
fn the_binding_and_the_errors() {
    let book = SettingsBook::new();
    let h = host(&book);
    let src = "local function show() local b = input.getBinding('horn') \
                 print(b.key, b.keyName, b.pad, b.padName) end \
               show() \
               print(pcall(input.isDown, 'nope')) \
               print(pcall(input.getBinding, 'nope')) \
               addEventHandler('onClientAction', root, show)";
    h.start(package("car", 2, &["horn"], src)).unwrap();
    let lines = out(&h, "car");
    assert_eq!(lines[0], "nil\tnil\tnil\tnil", "nothing bound before the game's reading");
    assert!(lines[1].starts_with("false") && lines[1].contains("input.isDown") && lines[1].contains("nope"));
    assert!(lines[2].starts_with("false") && lines[2].contains("no action of this id"), "{}", lines[2]);
    let reading =
        Bound { key: Some(("num_7".into(), "Num 7".into())), pad: Some(("pad:ls".into(), "Pad LS Click".into())) };
    book.set_bound("car", vec![reading]).unwrap();
    h.frame(frame(1, &[("car", "horn", true)], &[("car", "horn")])).unwrap();
    assert_eq!(out(&h, "car"), ["num_7\tNum 7\tpad:ls\tPad LS Click"]);
    h.start(package("plain", 2, &[], "print(pcall(input.isDown, 'horn'))")).unwrap();
    let plain = out(&h, "plain");
    assert!(plain[0].starts_with("false") && plain[0].contains("declares no actions"), "{}", plain[0]);
    let one = "print(type(input)) print(pcall(addEventHandler, 'onClientAction', root, function() end))";
    h.start(package("one", 1, &[], one)).unwrap();
    let lines = out(&h, "one");
    assert_eq!(lines[0], "nil");
    assert!(lines[1].starts_with("false") && lines[1].contains("not declared"), "{}", lines[1]);
}
