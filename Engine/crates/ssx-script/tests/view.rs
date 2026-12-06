use std::sync::Arc;
use std::time::Duration;

use ssx_content::live::{ImageRef, LiveId};
use ssx_content::manifest::{Files, Scripts};
use ssx_script::host::game::view::{ViewReport, ViewsFrame};
use ssx_script::host::game::{Catalog, Draw, GameFrame};
use ssx_script::host::package::PackageScripts;
use ssx_script::host::{CommandOrigin, HostConfig, ScriptHost, Side};

fn package(name: &str, api: u32, src: &str) -> PackageScripts {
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
    p
}

fn host() -> ScriptHost {
    let h = ScriptHost::new(HostConfig::new(Side::Client)).unwrap();
    h.set_catalog(Arc::new(Catalog::default()));
    h
}

fn out(h: &ScriptHost, name: &str) -> Vec<String> {
    h.take_output(name).map(|o| o.lines).unwrap_or_default()
}

fn at(ms: u64, views: ViewsFrame) -> GameFrame {
    GameFrame { now: Duration::from_millis(ms), views: Arc::new(views), ..GameFrame::default() }
}

const OPEN: &str = "v = view.new{rider = 'ssx:character/elise', suit = 'ssx:gear/jacket/suit_default_elise', \
                    board = 'ssx:board/board_elise_default', anim = 'ssx:anim/anim_all/1_air_idle_wiggle', \
                    camera = {yaw = 20, pitch = 8}} \
                    print(typeof(v), tostring(v), v:image(), v == v, v:state()) \
                    addCommandHandler('a', function() print(v:state()) v:set{camera = {yaw = 90}} print(v:state()) end) \
                    addCommandHandler('b', function() v:set{rider = 'ssx:character/zoe'} print(v:state()) \
                        print(v:close(), v:close(), v:state()) print(pcall(v.set, v, {camera = {yaw = 1}})) end)";

#[test]
fn a_view_is_opened_turned_reported_and_closed() {
    let h = host();
    h.start(package("shop", 2, OPEN)).unwrap();
    assert_eq!(out(&h, "shop"), ["View\tview: shop:view/1\tshop:view/1\ttrue\tloading\tnil"]);
    let r = h.frame(at(16, ViewsFrame::default())).unwrap();
    let sync = r.orders.views.expect("every answer carries the wanted state");
    assert_eq!(sync.views.len(), 1);
    let w = &sync.views[0];
    assert_eq!((w.package.as_str(), w.n, w.spec.orbit.yaw, w.spec.orbit.pitch), ("shop", 1, 20.0, 8.0));
    let mut report = ViewsFrame::default();
    report.views.insert(("shop".into(), 1), (w.version, ViewReport::Shown));
    h.frame(at(32, report.clone())).unwrap();
    h.execute_command(CommandOrigin::Console, "a").unwrap();
    assert_eq!(out(&h, "shop"), ["shown\tnil", "shown\tnil"]);
    let r = h.frame(at(48, report)).unwrap();
    let w2 = &r.orders.views.unwrap().views[0];
    assert_eq!((w2.spec.orbit.yaw, w2.spec.orbit.pitch), (90.0, 0.0));
    assert_eq!(w2.spec.subject, w.spec.subject, "a camera alone keeps the subject");
    assert_eq!(w2.spec.clip, w.spec.clip);
    h.execute_command(CommandOrigin::Console, "b").unwrap();
    let lines = out(&h, "shop");
    assert_eq!(lines[..2], ["loading\tnil", "true\tfalse\tclosed\tnil"]);
    assert!(lines[2].starts_with("false") && lines[2].contains("View:set: the view is closed"), "{}", lines[2]);
    let r = h.frame(at(64, ViewsFrame::default())).unwrap();
    assert!(r.orders.views.unwrap().views.is_empty());
}

#[test]
fn hostile_options_are_refused() {
    let h = host();
    let probe = r#"
        local function try(t) local ok, e = pcall(view.new, t) print(ok and "opened" or e) end
        try({})
        try({rider = 'ssx:character/elise', suit = 'ssx:board/board_elise_default'})
        local many = {} for k = 1, 17 do many[k] = 'ssx:gear/jacket/a' end
        try({rider = 'ssx:character/elise', gear = many})
        try({rider = 'ssx:character/elise', gear = {1, 2}})
        try({rider = 'ssx:character/elise', gear = {x = 'ssx:gear/jacket/a'}})
        try({rider = 'ssx:character/elise', camera = {pitch = 120}})
        try({rider = 'ssx:character/elise', camera = {yaw = 0/0}})
        try({rider = 'ssx:character/elise', object = 'ssx:object/x'})
        try({rider = 'ssx:character/elise', bogus = 1})
        try({rider = 'ssx:character/elise', hold = 1})
        try({rider = 'ssx:character/../elise'})
        try({board = 'ssx:board/b'})
        try({model = 'ssx:model/m', anim = 'ssx:anim/a/b'})
        try({rider = 'ssx:character/elise', camera = {target = {x = 900, y = 900, z = 0}}})
        local v = view.new{rider = 'ssx:character/elise'}
        print(pcall(v.set, {camera = {yaw = 1}}))
        print(pcall(v.image, {}))
        print(pcall(image.renderModel, {name = '../x', width = 8, height = 8, rider = 'ssx:character/zoe'}))
        print(pcall(image.renderModel, {name = 'x', width = 2000, height = 8, rider = 'ssx:character/zoe'}))
        print(pcall(image.renderModel, {width = 8, height = 8, rider = 'ssx:character/zoe'}))
        print(pcall(image.remove, 'other:generated/x'))
        print(pcall(image.state, 'ssx:texture/x'))
    "#;
    h.start(package("shop", 2, probe)).unwrap();
    let lines = out(&h, "shop");
    let expect = [
        "nothing to show",
        "suit: ssx:board/board_elise_default is not a gear id",
        "at most 16 gear ids",
        "gear: a list of gear ids expected",
        "at most 16 gear ids",
        "pitch",
        "yaw",
        "one subject",
        "bogus",
        "hold goes with an anim",
        "rider",
        "suit, board and gear dress a rider",
        "only a rider or an item has a rig",
        "the target",
        "View:set",
        "call it on a view",
        "is not allowed",
        "width",
        "no name",
        "not one of this package's generated images",
        "unknown kind",
    ];
    assert_eq!(lines.len(), expect.len(), "{lines:#?}");
    for (line, e) in lines.iter().zip(expect) {
        assert!(line.contains(e) && !line.starts_with("opened") && !line.starts_with("true"), "{line} / {e}");
    }
    let r = h.frame(at(16, ViewsFrame::default())).unwrap();
    assert_eq!(r.orders.views.unwrap().views.len(), 1, "only the good view opened");
    h.start(package("old", 1, "print(view, image)")).unwrap();
    assert_eq!(out(&h, "old"), ["nil\tnil"]);
}

#[test]
fn live_ids_draw_renders_report_and_a_stop_lets_go() {
    let h = host();
    let src = r#"
        v = view.new{object = 'ssx:object/buddha_head_a_gameobject'}
        icon = image.renderModel{name = 'icons/zoe', width = 64, height = 32, rider = 'ssx:character/zoe'}
        image.renderModel{name = 'icons/mac', width = 8, height = 8, rider = 'ssx:character/mac'}
        print(icon, pcall(image.renderModel, {name = 'icons/x', width = 8, height = 8, rider = 'ssx:character/mac'}))
        addEventHandler('onClientRender', root, function()
            draw.image(0, 0, 100, 100, v:image())
            draw.image(0, 0, 64, 32, icon)
            print(pcall(draw.image, 0, 0, 8, 8, 'other:view/1'))
        end)
        addCommandHandler('c', function()
            print(image.state(icon)) print(image.state('shop:generated/icons/mac'))
        end)
    "#;
    h.start(package("shop", 2, src)).unwrap();
    let lines = out(&h, "shop");
    assert!(lines[0].starts_with("shop:generated/icons/zoe\tfalse") && lines[0].contains("in a second"), "{lines:?}");
    let r = h.frame(at(16, ViewsFrame::default())).unwrap();
    let draws: Vec<ImageRef> = r
        .orders
        .draws
        .unwrap()
        .into_iter()
        .filter_map(|(_, d)| match d {
            Draw::Image { texture, .. } => Some(texture),
            _ => None,
        })
        .collect();
    assert_eq!(
        draws,
        [
            ImageRef::Live(LiveId::view("shop", 1).unwrap()),
            ImageRef::Live(LiveId::generated("shop", "icons/zoe").unwrap())
        ]
    );
    assert!(out(&h, "shop")[0].contains("no open view or generated image"));
    let sync = r.orders.views.unwrap();
    assert_eq!(sync.images.len(), 2);
    let zoe = sync.images.iter().find(|i| i.name == "icons/zoe").unwrap();
    let mut report = ViewsFrame::default();
    report.images.insert(("shop".into(), "icons/zoe".into()), (zoe.serial, Ok([64, 32])));
    h.frame(at(32, report)).unwrap();
    h.execute_command(CommandOrigin::Console, "c").unwrap();
    let lines: Vec<String> = out(&h, "shop").into_iter().filter(|l| !l.starts_with("false")).collect();
    assert_eq!(lines, ["ready\tnil", "loading\tnil"]);
    h.stop("shop", "test");
    let r = h.frame(at(48, ViewsFrame::default())).unwrap();
    let sync = r.orders.views.unwrap();
    assert!(sync.views.is_empty() && sync.images.is_empty());
}
