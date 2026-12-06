use std::time::Duration;

use ssx_content::manifest::{Files, Scripts};
use ssx_script::Limits;
use ssx_script::host::game::screen::{AnchorView, CallDone, MovieCallView, ScreenFrame};
use ssx_script::host::game::{Draw, FrameReport, GameFrame};
use ssx_script::host::package::PackageScripts;
use ssx_script::host::{HostConfig, ScriptHost, Side};
use ssx_script::value::NetValue;

fn package(name: &str, src: &str) -> PackageScripts {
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
    p.api = 2;
    p
}

fn host() -> ScriptHost {
    let mut c = HostConfig::new(Side::Client);
    let b = &mut c.limits.budgets;
    (b.call, b.call_backstop) = (Limits::MAX_CHECKPOINTS, Duration::from_secs(2));
    (b.chain, b.chain_backstop) = (u64::MAX, Duration::from_secs(4));
    (b.tick, b.tick_checkpoints, b.tick_backstop) = (Duration::from_secs(4), u64::MAX, Duration::from_secs(4));
    c.limits.game.frame_bound = Duration::from_secs(4);
    ScriptHost::new(c).unwrap()
}

fn out(h: &ScriptHost, name: &str) -> Vec<String> {
    h.take_output(name).map(|o| o.lines).unwrap_or_default()
}

fn frame(h: &ScriptHost, t: u64, screen: ScreenFrame) -> FrameReport {
    h.frame(GameFrame { now: Duration::from_millis(t * 16), screen_ui: screen, ..GameFrame::default() }).unwrap()
}

const SHOP: &str = "pkg:ui/shop";
const EQUIPMENT: &str = "ssx:ui/views/equipment";
const MENU: &str = "mcEquipmentRoot.mcRiderMenu";

const LISTEN: &str = "addEventHandler('onClientMovieCall', root, function(m, n, ...) \
      print('call', m, n, select('#', ...), ...) end) \
    addEventHandler('onClientMovieResult', root, function(id, ok, v, why) print('result', id, ok, v, why) end) \
    addEventHandler('onClientAnchorChange', root, function(m, p, a, why) \
      print('anchor', m, p, a and a.kind, a and a.stage.width, a and a.item, a and a.transition, why) end)";

fn anchor(width: f32, item: i32) -> AnchorView {
    AnchorView {
        stage: [100.0, 200.0, width, 120.0],
        window: Some([150.0, 300.0, width * 1.5, 180.0]),
        visible: true,
        alpha: 1.0,
        kind: "list",
        transition: "shown",
        focus: Some((item, [100.0, 200.0 + 40.0 * item as f32, width, 40.0])),
    }
}

#[test]
fn a_movies_call_reaches_its_own_package_alone() {
    let h = host();
    h.start(package("pkg", LISTEN)).unwrap();
    h.start(package("other", LISTEN)).unwrap();
    let call = MovieCallView {
        movie: SHOP.into(),
        package: "pkg".into(),
        name: "buy".into(),
        args: vec![NetValue::Number(3.0), NetValue::String(b"board".to_vec())],
    };
    frame(&h, 1, ScreenFrame { calls: vec![call], ..ScreenFrame::default() });
    assert_eq!(out(&h, "pkg"), ["call\tpkg:ui/shop\tbuy\t2\t3\tboard"]);
    assert!(out(&h, "other").is_empty());
}

#[test]
fn a_call_is_ordered_and_its_outcome_raised() {
    let h = host();
    let src = format!(
        "{LISTEN} local sent = false addEventHandler('onClientRender', root, function() \
          if sent then return end sent = true \
          print('mine', screen.call('{SHOP}', 'setText', 'Hi', {{ n = 1 }})) \
          print('theirs', screen.call('other:ui/x', 'f')) \
          print('flood', pcall(screen.call, '{SHOP}', 'f', string.rep('x', 70000))) end)"
    );
    h.start(package("pkg", &src)).unwrap();
    let movies = vec![(SHOP.to_string(), "pkg".to_string())];
    let r = frame(&h, 1, ScreenFrame { movies: movies.clone(), ..ScreenFrame::default() });
    let lines = out(&h, "pkg");
    assert_eq!(lines[0], "mine\t1\tnil");
    assert_eq!(lines[1], "theirs\tnil\tother:ui/x is no movie of this package on the screen");
    assert!(lines[2].starts_with("flood\tfalse\t") && lines[2].contains("cannot be copied"), "{lines:?}");
    let c = &r.orders.screen_ui.calls;
    assert_eq!(c.len(), 1);
    assert_eq!((c[0].package.as_str(), c[0].id, c[0].movie.as_str(), c[0].name.as_str()), ("pkg", 1, SHOP, "setText"));
    assert_eq!(c[0].args[0], NetValue::String(b"Hi".to_vec()));
    let done =
        CallDone { package: "pkg".into(), id: 1, ok: true, value: NetValue::String(b"done".to_vec()), reason: None };
    let r = frame(&h, 2, ScreenFrame { movies, results: vec![done], ..ScreenFrame::default() });
    assert!(r.orders.screen_ui.calls.is_empty());
    assert_eq!(out(&h, "pkg"), ["result\t1\ttrue\tdone\tnil"]);
}

#[test]
fn a_watched_anchor_is_read_and_its_changes_raised() {
    let h = host();
    let src = format!(
        "{LISTEN} print('first', screen.anchor('{EQUIPMENT}', '{MENU}')) \
        addEventHandler('onClientRender', root, function() \
          local a = screen.anchor('{EQUIPMENT}', '{MENU}') if a then print('now', a.item, a.cell.y, a.window.x) end end)"
    );
    h.start(package("pkg", &src)).unwrap();
    h.start(package("other", LISTEN)).unwrap();
    assert_eq!(out(&h, "pkg"), ["first\tnil\tnot read yet: its state comes with onClientAnchorChange"]);
    let r = frame(&h, 1, ScreenFrame::default());
    let key = (EQUIPMENT.to_string(), MENU.to_string());
    assert_eq!(r.orders.screen_ui.read, std::slice::from_ref(&key));
    let read =
        |a: Result<AnchorView, String>| ScreenFrame { anchors: vec![(key.clone(), a)], ..ScreenFrame::default() };
    let change = |item: i32| {
        format!("anchor\tssx:ui/views/equipment\tmcEquipmentRoot.mcRiderMenu\tlist\t400\t{item}\tshown\tnil")
    };
    frame(&h, 2, read(Ok(anchor(400.0, 1))));
    assert_eq!(out(&h, "pkg"), [change(1), "now\t1\t240\t150".into()]);
    frame(&h, 3, read(Ok(anchor(400.0, 1))));
    assert_eq!(out(&h, "pkg"), ["now\t1\t240\t150"], "unchanged: not raised again");
    frame(&h, 4, read(Ok(anchor(400.0, 2))));
    assert_eq!(out(&h, "pkg"), [change(2), "now\t2\t280\t150".into()]);
    frame(&h, 5, read(Err("the screen is not shown".into())));
    assert_eq!(
        out(&h, "pkg"),
        ["anchor\tssx:ui/views/equipment\tmcEquipmentRoot.mcRiderMenu\tnil\tnil\tnil\tnil\tthe screen is not shown"]
    );
    assert!(out(&h, "other").is_empty(), "not watching");
}

#[test]
fn a_placement_draws_into_its_own_list() {
    let h = host();
    let src = format!(
        "print(screen.place('{EQUIPMENT}', '{MENU}', function(w, h, a) \
          draw.rect(0, 0, w, h, 0xFF000000) print('draw', w, h, a.item) end)) \
        addEventHandler('onClientRender', root, function() draw.rect(1, 1, 2, 2, 0xFFFFFFFF) end)"
    );
    h.start(package("pkg", &src)).unwrap();
    assert_eq!(out(&h, "pkg"), ["1\tnil"]);
    let key = (EQUIPMENT.to_string(), MENU.to_string());
    assert_eq!(frame(&h, 1, ScreenFrame::default()).orders.screen_ui.read, std::slice::from_ref(&key));
    let r = frame(&h, 2, ScreenFrame { anchors: vec![(key.clone(), Ok(anchor(400.0, 1)))], ..ScreenFrame::default() });
    let p = &r.orders.screen_ui.placed;
    assert_eq!(p.len(), 1);
    assert_eq!((p[0].package.as_str(), &p[0].anchor, p[0].size), ("pkg", &key, [400.0, 120.0]));
    assert_eq!(p[0].draws, [Draw::Rect { x: 0.0, y: 0.0, w: 400.0, h: 120.0, colour: 0xFF00_0000 }]);
    let hud = [("pkg".to_string(), Draw::Rect { x: 1.0, y: 1.0, w: 2.0, h: 2.0, colour: 0xFFFF_FFFF })];
    assert_eq!(r.orders.draws.unwrap(), hud);
    assert_eq!(out(&h, "pkg"), ["draw\t400\t120\t1"]);
    let hidden = AnchorView { visible: false, ..anchor(400.0, 1) };
    let r = frame(&h, 3, ScreenFrame { anchors: vec![(key, Ok(hidden))], ..ScreenFrame::default() });
    assert!(r.orders.screen_ui.placed.is_empty());
}

#[test]
fn a_hostile_package_meets_its_caps() {
    let h = host();
    let src = format!(
        "local n = 0 addEventHandler('onClientRender', root, function() n = n + 1 if n > 1 then return end \
          local places, calls = 0, 0 \
          for i = 1, 100 do screen.anchor('{EQUIPMENT}', 'a') end \
          print('read', select(2, screen.anchor('{EQUIPMENT}', 'a'))) \
          for i = 1, 40 do screen.anchor('{EQUIPMENT}', 'w' .. i) end \
          for i = 1, 20 do if screen.place('{EQUIPMENT}', 'p' .. i, function() end) then places = places + 1 end end \
          for i = 1, 80 do if screen.call('{SHOP}', 'f') then calls = calls + 1 end end \
          print('places', places, 'calls', calls) \
          print('long', pcall(screen.anchor, '{EQUIPMENT}', string.rep('a', 300))) \
          print('kind', pcall(screen.anchor, 'ssx:texture/x', 'a')) \
          print('unplace', screen.unplace(1), screen.unplace(999)) \
          print('deep', pcall(screen.place, '{EQUIPMENT}', string.rep('a.', 40) .. 'a', function() end)) \
          print('root', pcall(screen.anchor, '{EQUIPMENT}', '@focus')) end)"
    );
    h.start(package("pkg", &src)).unwrap();
    let movies = vec![(SHOP.to_string(), "pkg".to_string())];
    let r = frame(&h, 1, ScreenFrame { movies, ..ScreenFrame::default() });
    let lines = out(&h, "pkg");
    assert_eq!(lines[0], "read\tmore than 64 anchor reads in one frame");
    assert_eq!(lines[1], "places\t16\tcalls\t64");
    assert!(lines[2].starts_with("long\tfalse\t"), "{lines:?}");
    assert!(lines[3].starts_with("kind\tfalse\t") && lines[3].contains("no ui content id"), "{lines:?}");
    assert_eq!(lines[4], "unplace\ttrue\tfalse");
    assert!(lines[5].starts_with("deep\tfalse\t") && lines[5].contains("more than 16 segments"), "{lines:?}");
    assert!(lines[6].starts_with("root\tfalse\t") && lines[6].contains("never the root"), "{lines:?}");
    assert_eq!(r.orders.screen_ui.calls.len(), 64);
    assert_eq!(r.orders.screen_ui.read.len(), 1 + 15);
    assert_eq!(h.running(), ["pkg"]);
    assert!(h.stop("pkg", "test"));
    assert!(frame(&h, 2, ScreenFrame::default()).orders.screen_ui.read.is_empty());
}
