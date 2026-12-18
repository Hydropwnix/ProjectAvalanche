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
        .map(|(p, a, down)| ActionEvent {
            package: (*p).into(),
            action: (*a).into(),
            down: *down,
            engages: false,
            released: 0,
        })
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

fn on_menus(t: u64, events: &[(&str, &str, bool, bool)], released: u32) -> GameFrame {
    use ssx_script::host::game::MenuKeysFrame;
    let events = events
        .iter()
        .map(|&(p, a, down, engages)| ActionEvent { package: p.into(), action: a.into(), down, engages, released })
        .collect();
    GameFrame {
        now: Duration::from_millis(t * 16),
        actions: ActionsFrame { events, held: Default::default() },
        menu_keys: MenuKeysFrame { riding: false, open: true, ride: false, released },
        ..GameFrame::default()
    }
}

#[test]
fn an_actions_press_on_the_menus_lets_its_own_package_alone_take_the_menu_keys() {
    let book = SettingsBook::new();
    let h = host(&book);
    let other = "addEvent('poke') addEventHandler('poke', root, function() print('poked', captureMenuKeys(true)) end) \
                 addEventHandler('onClientAction', root, function(a, down) print('own', a, captureMenuKeys(true)) end)";
    h.start(package("other", 2, &["peek"], other)).unwrap();
    let player = "addEventHandler('onClientAction', root, function(a, down) \
                    triggerEvent('poke', root) print(a, down, captureMenuKeys(true)) end) \
                  addEventHandler('onClientRender', root, function() \
                    local held, why = captureMenuKeys(true) if not held then print('render', why) end end)";
    h.start(package("player", 2, &["open"], player)).unwrap();
    let held = |f: GameFrame| h.frame(f).unwrap().orders.menu_keys;
    let refused = |l: &str| l.contains("false\tonly in answer to the player");
    assert_eq!(held(on_menus(1, &[("player", "open", true, false), ("player", "open", false, false)], 0)), None);
    let lines = out(&h, "player");
    assert!(lines.iter().filter(|l| l.starts_with("open")).all(|l| refused(l)), "{lines:?}");
    assert!(lines.iter().any(|l| l.starts_with("render") && l.contains("only in answer")), "{lines:?}");
    let poked = out(&h, "other");
    assert!(poked.len() == 2 && poked.iter().all(|l| refused(l)), "{poked:?}");
    assert_eq!(held(on_menus(2, &[("player", "open", true, true)], 0)), Some(0));
    let poked = out(&h, "other");
    assert!(poked.len() == 1 && refused(&poked[0]) && poked[0].starts_with("poked"), "{poked:?}");
    assert!(poked[0].ends_with("or of the package's own action (its onClientAction)"), "{poked:?}");
    assert!(out(&h, "player").contains(&"open\ttrue\ttrue\tnil".to_string()));
    assert_eq!(held(on_menus(3, &[], 1)), None);
    let _ = (out(&h, "player"), out(&h, "other"));
    assert_eq!(held(on_menus(4, &[("other", "peek", true, true)], 1)), Some(1));
    assert_eq!(out(&h, "other"), ["own\tpeek\ttrue\tnil"]);
    assert!(out(&h, "player").iter().all(|l| l.starts_with("render")), "the player's package heard no action");
    let mut late = on_menus(5, &[("player", "open", true, true)], 1);
    late.menu_keys.released = 2;
    assert_eq!(held(late), None);
    assert!(out(&h, "player").iter().any(|l| l.starts_with("open") && refused(l)));
}
