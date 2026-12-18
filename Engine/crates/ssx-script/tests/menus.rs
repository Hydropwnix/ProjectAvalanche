use std::time::Duration;

use ssx_content::manifest::{Files, Scripts};
use ssx_content::menu::{CanvasKey, Edit, Event, InputKind, Kind, Value};
use ssx_script::Limits;
use ssx_script::host::game::ui::UiFrame;
use ssx_script::host::game::{Draw, FrameReport, GameFrame};
use ssx_script::host::package::PackageScripts;
use ssx_script::host::{HostConfig, ScriptHost, Side};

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

fn frame(h: &ScriptHost, t: u64, ui: UiFrame) -> FrameReport {
    h.frame(GameFrame { now: Duration::from_millis(t * 16), ui, ..GameFrame::default() }).unwrap()
}

fn shown(package: &str, page: &str) -> UiFrame {
    UiFrame { shown: Some((package.into(), page.into())), ..UiFrame::default() }
}

const MENU: &str = "local on, n = false, 0 \
    print(pcall(ui.menu, { pages = { { id = 'main', title = 'MAIN', rows = { \
      { id = 'on', kind = 'toggle', label = 'On', get = function() return on end, \
        set = function(v) on = v print('set', v) end }, \
      { id = 'mode', kind = 'choice', values = { 'a', 'b', 'c' }, get = function() return 3 end, \
        set = function(v) print('choice', v) end }, \
      { id = 'go', kind = 'action', run = function() print('run') end }, \
      { id = 'songs', kind = 'list', search = true, items = { { id = 's1', label = 'One' } }, \
        get = function() n = n + 1 return { { id = 's' .. n, label = 'Song ' .. n } } end, \
        pick = function(tab, item) print('pick', tab, item) end }, \
      { id = 'view', kind = 'canvas', rows = 2, input = true, \
        draw = function(w, h, f) draw.rect(0, 0, w, h, 0xFF000000) print('draw', w, h, f) end, \
        run = function(k) print('key', k) end } } } } })) \
    addEventHandler('onClientMenuOpen', root, function(p) print('open', p) end) \
    addEventHandler('onClientMenuClose', root, function() print('close') end) \
    addEventHandler('onClientMenuRowInput', root, function(p, r, dx, dy, k) print('input', p, r, dx, dy, k) end)";

#[test]
fn a_menu_reaches_the_game_at_most_every_quarter_second() {
    let h = host();
    h.start(package("pkg", MENU)).unwrap();
    assert_eq!(out(&h, "pkg"), ["true\ttrue"]);
    let r = frame(&h, 1, UiFrame::default());
    let menus = r.orders.ui.menus.expect("sent");
    assert_eq!(menus.len(), 1);
    let m = menus[0].menu.as_ref().unwrap();
    assert_eq!((m.package.as_str(), m.title.as_str(), menus[0].title.as_str()), ("pkg", "pkg", "pkg"));
    assert_eq!(m.pages[0].rows.len(), 5);
    h.start(package(
        "again",
        "ui.menu({ title = 'Again', pages = { { id = 'p', title = 'P', rows = {} } } }) \
        addEventHandler('onClientRender', root, function() ui.menu({ title = 'Again', pages = { \
        { id = 'p', title = 'P', rows = {} } } }) end)",
    ))
    .unwrap();
    assert!(frame(&h, 2, UiFrame::default()).orders.ui.menus.is_none());
    let menus = (3..=20).find_map(|t| frame(&h, t, UiFrame::default()).orders.ui.menus).expect("sent again");
    let titles: Vec<_> = menus.iter().map(|o| o.menu.as_ref().unwrap().title.clone()).collect();
    assert_eq!(titles, ["Again", "pkg"]);
}

#[test]
fn the_players_events_are_answered_by_the_callbacks() {
    let h = host();
    h.start(package("pkg", MENU)).unwrap();
    out(&h, "pkg");
    let edit =
        |row: &str, edit: Edit| Event::Edit { package: "pkg".into(), page: "main".into(), row: row.into(), edit };
    let events = vec![
        Event::Opened { package: "pkg".into(), page: "main".into() },
        edit("on", Edit::Toggle(true)),
        edit("mode", Edit::Choice(1)),
        edit("go", Edit::Action),
        edit("songs", Edit::Pick { tab: "all".into(), item: "s1".into() }),
        edit("view", Edit::Canvas(CanvasKey::Right)),
        Event::RowInput {
            package: "pkg".into(),
            page: "main".into(),
            row: "view".into(),
            dx: 3.0,
            dy: -2.0,
            kind: InputKind::Drag,
        },
        Event::Closed { package: "pkg".into() },
        Event::Closed { package: "other".into() },
    ];
    frame(&h, 1, UiFrame { events, ..UiFrame::default() });
    assert_eq!(
        out(&h, "pkg"),
        [
            "open\tmain",
            "set\ttrue",
            "choice\t2",
            "run",
            "pick\tall\ts1",
            "key\tright",
            "input\tmain\tview\t3\t-2\tdrag",
            "close"
        ]
    );
}

#[test]
fn the_shown_page_is_read_and_its_canvas_drawn() {
    let h = host();
    h.start(package("pkg", MENU)).unwrap();
    out(&h, "pkg");
    let mut ui = shown("pkg", "main");
    ui.events = vec![Event::Opened { package: "pkg".into(), page: "main".into() }];
    ui.canvases = vec![ssx_script::host::game::ui::CanvasView {
        package: "pkg".into(),
        page: "main".into(),
        row: "view".into(),
        width: 640.0,
        height: 72.0,
        focused: true,
    }];
    let r = frame(&h, 1, ui.clone());
    let values: Vec<_> = r.orders.ui.values.iter().map(|v| (v.row.as_str(), v.value.clone())).collect();
    assert!(values.contains(&("mode", Value::Index(2))), "{values:?}");
    assert!(values.iter().any(|(row, v)| *row == "songs" && matches!(v, Value::Tabs(t) if t[0].items[0].id == "s1")));
    assert!(!values.iter().any(|(row, _)| *row == "on"), "unchanged: not sent");
    let c = &r.orders.ui.canvases[0];
    assert_eq!(c.draws, [Draw::Rect { x: 0.0, y: 0.0, w: 640.0, h: 72.0, colour: 0xFF00_0000 }]);
    ui.events.clear();
    let r = frame(&h, 2, ui);
    assert!(!r.orders.ui.values.iter().any(|v| v.row == "songs"));
    assert!(out(&h, "pkg").iter().all(|l| l.starts_with("open") || l.starts_with("draw\t640\t72\ttrue")));
}

#[test]
fn a_failing_callback_is_told_once() {
    let h = host();
    let src = "local ok = false \
        print(pcall(ui.menu, { pages = { { id = 'main', title = 'MAIN', rows = { \
          { id = 'fails', kind = 'label', get = function() if ok then return 'fine' end error('this get fails') end }, \
          { id = 'wrong', kind = 'toggle', get = function() return 'yes' end }, \
          { id = 'view', kind = 'canvas', rows = 1, \
            draw = function(w, h) if not ok then error('this draw fails') end end } } } } })) \
        addEventHandler('onClientMenuOpen', root, function() ok = not ok end)";
    h.start(package("pkg", src)).unwrap();
    out(&h, "pkg");
    let mut ui = shown("pkg", "main");
    ui.canvases = vec![ssx_script::host::game::ui::CanvasView {
        package: "pkg".into(),
        page: "main".into(),
        row: "view".into(),
        width: 640.0,
        height: 36.0,
        focused: false,
    }];
    let count = |lines: &[String], what: &str| lines.iter().filter(|l| l.contains(what)).count();
    let mut lines = Vec::new();
    for t in 1..=30 {
        frame(&h, t, ui.clone());
        lines.extend(out(&h, "pkg"));
    }
    assert_eq!(count(&lines, "this get fails"), 1, "{lines:?}");
    assert_eq!(count(&lines, "this draw fails"), 1, "{lines:?}");
    assert_eq!(count(&lines, "true or false expected"), 1, "{lines:?}");
    for (t, flip) in [(31, true), (32, false), (33, true), (34, false)] {
        let mut u = ui.clone();
        if flip {
            u.events = vec![Event::Opened { package: "pkg".into(), page: "main".into() }];
        }
        frame(&h, t, u);
        lines.extend(out(&h, "pkg"));
    }
    assert_eq!(count(&lines, "this get fails"), 2, "{lines:?}");
    assert_eq!(count(&lines, "this draw fails"), 2, "{lines:?}");
    assert_eq!(count(&lines, "true or false expected"), 1, "the same refusal, never answered right: {lines:?}");
}

#[test]
fn a_hostile_spec_is_refused_with_its_place() {
    let h = host();
    let src = "local function rows(n) local t = {} for k = 1, n do t[k] = { id = 'r' .. k, kind = 'label' } end return t end \
        local function try(s) local ok, why = pcall(ui.menu, s) print(ok, why) end \
        try({ pages = { { id = 'p', title = 'P', rows = rows(10000) } } }) \
        local pages = {} for k = 1, 40 do pages[k] = { id = 'p' .. k, title = 'P', rows = {} } end try({ pages = pages }) \
        local items = {} for k = 1, 10001 do items[k] = { id = 'i' .. k, label = 'x' } end \
        try({ pages = { { id = 'p', title = 'P', rows = { { id = 'l', kind = 'list', items = items } } } } }) \
        try({ pages = { { id = 'p', title = 'P', rows = { { id = 'l', kind = 'label', label = string.rep('x', 65) } } } } }) \
        try(setmetatable({ pages = {} }, {})) \
        local c = { id = 'p', title = 'P' } c.rows = { c } try({ pages = { c } }) \
        try({ pages = { { id = 'p', title = 'P', rows = {}, evil = 1 } } }) \
        try({ pages = { { id = '_settings', title = 'P', rows = {} } } }) \
        try({ pages = { { id = 'p', title = 'P', rows = { { id = '_x', kind = 'label' } } } } }) \
        try({ pages = { { id = 'p', title = 'P', rows = { { id = 'x', kind = 'label', picture = 'other:view/1' } } } } }) \
        try({ pages = { { id = 'p', title = 'P', rows = { { id = 'x', kind = 'label', picture = 'other:generated/a' } } } } }) \
        try({ pages = { { id = 'p', title = 'P', rows = { { id = 'x', kind = 'label', picture = 'pkg:view/0' } } } } }) \
        try({ pages = { { id = 'p', title = 'P', rows = { { id = 'x', kind = 'label', picture = 'pkg:view/1' } } } } }) \
        try({ pages = { { id = 'p', title = 'P', rows = { { id = 'x', kind = 'label', picture = 'pkg:generated/cover.v1' } } } } })";
    h.start(package("pkg", src)).unwrap();
    let lines = out(&h, "pkg");
    assert_eq!(lines.len(), 14, "{lines:#?}");
    let refused = ["rows", "pages", "items", "64", "metatable", "", "evil", "_", "_", "other", "other", "number"];
    for (k, want) in refused.iter().enumerate() {
        assert!(lines[k].starts_with("false"), "{k}: {}", lines[k]);
        assert!(lines[k].contains(want), "{k}: {}", lines[k]);
    }
    assert_eq!(lines[12..], ["true\ttrue", "true\ttrue"]);
    let menus = frame(&h, 1, UiFrame::default()).orders.ui.menus.unwrap();
    assert!(matches!(&menus[0].menu.as_ref().unwrap().pages[0].rows[0].kind, Kind::Label { .. }));
}

#[test]
fn a_looping_callback_stops_its_package_and_its_menu_goes() {
    let h = ScriptHost::new(HostConfig::new(Side::Client)).unwrap();
    let spin = "ui.menu({ pages = { { id = 'main', title = 'M', rows = { \
        { id = 'spin', kind = 'label', get = function() while true do end end } } } } })";
    h.start(package("spin", spin)).unwrap();
    h.start(package("calm", "ui.menu({ pages = { { id = 'main', title = 'M', rows = {} } } })")).unwrap();
    assert_eq!(frame(&h, 1, UiFrame::default()).orders.ui.menus.map(|m| m.len()), Some(2));
    frame(&h, 2, shown("spin", "main"));
    assert_eq!(h.running(), ["calm"]);
    let menus = (3..=40).find_map(|t| frame(&h, t, UiFrame::default()).orders.ui.menus).expect("sent again");
    assert_eq!(menus.iter().map(|m| m.package.as_str()).collect::<Vec<_>>(), ["calm"]);
}
