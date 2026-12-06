use std::sync::Arc;
use std::time::Duration;

use ssx_content::item::ItemId;
use ssx_content::manifest::{Declarations, Files, Scripts};
use ssx_script::Limits;
use ssx_script::host::game::GameFrame;
use ssx_script::host::game::career::CareerOp;
use ssx_script::host::game::items::{ImageRef, MadeView, WRITES_PER_SECOND};
use ssx_script::host::game::state::{ProfileView, ShellView};
use ssx_script::host::package::PackageScripts;
use ssx_script::host::{HostConfig, ScriptHost, Side};

fn config(side: Side) -> HostConfig {
    let mut c = HostConfig::new(side);
    let b = &mut c.limits.budgets;
    (b.call, b.call_backstop) = (Limits::MAX_CHECKPOINTS, Duration::from_secs(2));
    (b.chain, b.chain_backstop) = (u64::MAX, Duration::from_secs(4));
    (b.tick, b.tick_checkpoints, b.tick_backstop) = (Duration::from_secs(4), u64::MAX, Duration::from_secs(4));
    c.limits.game.frame_bound = Duration::from_secs(4);
    c
}

fn package(name: &str, side: Side, career: bool, src: &str) -> PackageScripts {
    let path = if side == Side::Server { "server/main.luau" } else { "client/main.luau" };
    let scripts =
        Scripts { client: vec!["client/*.luau".into()], server: vec!["server/*.luau".into()], shared: vec![] };
    let files = [(path.to_string(), src.to_string())];
    let limits = config(side).limits;
    let mut p =
        PackageScripts::from_memory(name, side, &scripts, &Files::default(), toml::Table::new(), &files, &limits)
            .unwrap();
    p.api = 2;
    p.grants = Declarations { career, ..Declarations::NONE };
    p
}

fn out(h: &ScriptHost, name: &str) -> Vec<String> {
    h.take_output(name).map(|o| o.lines).unwrap_or_default()
}

fn at(t: u64, state: &'static str, session: bool) -> GameFrame {
    let shell = ShellView { state, session, ..ShellView::default() };
    let deck = MadeView {
        id: ItemId::parse("kit:item/deck").unwrap(),
        title: "Deck".into(),
        base: "ssx:board/board_zoe_default".parse().unwrap(),
        kind: 1,
        slot: 0,
        level: 0,
        rarity: 1,
        cost: 1000,
        stats: Vec::new(),
        rider: None,
        owned: false,
        equipped: false,
        offered: false,
        textures: Vec::new(),
        look: None,
    };
    let profile = ProfileView { credits: 0, riders: Vec::new(), items: Vec::new(), made: vec![deck] };
    GameFrame { now: Duration::from_millis(t * 16), shell, profile: Some(Arc::new(profile)), ..GameFrame::default() }
}

#[test]
fn items_are_absent_without_the_declaration_and_for_a_server_resource() {
    let probe = "print(type(items), type(items and items.create), type(career and career.setCredits))";
    let client = ScriptHost::new(config(Side::Client)).unwrap();
    for (name, career, want) in [("none", false, "nil\tnil\tnil"), ("kit", true, "table\tfunction\tfunction")] {
        client.start(package(name, Side::Client, career, probe)).unwrap();
        assert_eq!(out(&client, name), [want], "client {name}");
    }
    let server = ScriptHost::new(config(Side::Server)).unwrap();
    server.start(package("srv", Side::Server, true, probe)).unwrap();
    assert_eq!(out(&server, "srv"), ["nil\tnil\tnil"], "a server resource");
}

#[test]
fn in_a_session_every_write_is_refused_and_nothing_ordered() {
    let h = ScriptHost::new(config(Side::Client)).unwrap();
    let src = r#"
        local spec = { name = "new", base = "ssx:board/board_zoe_default", title = "New", rarity = 1 }
        addEventHandler("onClientStateChange", root, function(new)
            print(new, #items.list())
            print(items.create(spec))
            print(items.update({ id = "kit:item/deck", title = "Other" }))
            print(items.offer("kit:item/deck"))
            print(items.remove("kit:item/deck"))
            print(items.restock({ { kind = 1 } }))
            for i = 1, 6 do
                local id, why = items.create({ name = "n" .. i, base = spec.base, title = "N", rarity = 1 })
                if id == nil then print(i, why) break end
            end
        end)
    "#;
    h.start(package("kit", Side::Client, true, src)).unwrap();
    h.frame(at(1, "boot", true)).unwrap();
    let r = h.frame(at(2, "menu", true)).unwrap();
    let session = "nil\tthe profile is not changed in a network session";
    let lines = out(&h, "kit");
    assert_eq!(lines[0], "menu\t1", "the list is read in a session");
    assert_eq!(lines[1..6], [session; 5]);
    assert_eq!(lines[6], "1\tthe profile is not changed in a network session", "the loop's first create");
    assert!(r.orders.career.writes.is_empty(), "{:?}", r.orders.career.writes);
    let r = h.frame(at(3, "main_menu", false)).unwrap();
    let lines = out(&h, "kit");
    assert_eq!(lines[0], "main_menu\t1");
    for (l, id) in lines[1..6].iter().zip(1..) {
        assert_eq!(l, &format!("{id}\tnil"), "ordered with its id");
    }
    assert_eq!(lines[6..], [format!("3\tat most {WRITES_PER_SECOND} items made or changed a second per package")]);
    assert_eq!(r.orders.career.writes.len(), 5 + 2);
}

#[test]
fn an_items_look_is_checked_as_look_set_checks_it() {
    let h = ScriptHost::new(config(Side::Client)).unwrap();
    let src = r#"
        local base = "ssx:board/board_zoe_default"
        local function make(name, look) return items.create({ name = name, base = base, title = "T", rarity = 1, look = look }) end
        addEventHandler("onClientStateChange", root, function(new)
            if new == "main_menu" then
                print(make("a", { shine = 1 }))
                print(make("b", { finish = { specular = 0/0, eccentricity = 1, rim = 1 } }))
                print(make("c", { glow = { intensity = 1000 } }))
                print(make("d", { hook = "shaders/other.wgsl", colour = 0x2040ff }))
                print(make("e", { masks = { { material = "deck_mat", image = "other:texture/mask" } } }))
                print(make("f", { masks = { { material = "deck_mat", image = "kit:texture/m1" },
                                            { material = "deck_mat", image = "kit:texture/m2" } } }))
                print(make("g", { colour = 0x2040ff, hook = "shaders/suit.wgsl",
                                  parts = { { colour = 0xff8800 }, { finish = { specular = 2, eccentricity = 30, rim = 0 } } },
                                  masks = { { material = "deck_mat", image = "kit:texture/m1" } } }))
            elseif new == "menu" then
                print(items.update({ id = "kit:item/deck", look = {} }))
                print(items.update({ id = "kit:item/deck", look = { glow = { colour = 0x00ff80, intensity = 4, always = true } } }))
                print(items.update({ id = "kit:item/deck", look = { colour = 0x1000000 } }))
            end
        end)
    "#;
    let mut p = package("kit", Side::Client, true, src);
    p.shaders.insert("shaders/suit.wgsl".into(), Ok(Arc::from(ssx_content::shader::CHARACTER_TEMPLATE)));
    h.start(p).unwrap();
    h.frame(at(1, "boot", false)).unwrap();
    let r = h.frame(at(2, "main_menu", false)).unwrap();
    let lines = out(&h, "kit");
    let refused = [
        "look has no field \"shine\"",
        "look.finish.specular: a finite number expected",
        "look.glow.intensity: 1000",
        "look.hook: shaders/other.wgsl is not a .wgsl file the package declares in [shaders]",
        "look.masks[1].image: other:texture/mask: another package's picture",
        "look.masks[2].material: deck_mat has a mask already",
    ];
    for (l, why) in lines.iter().zip(refused) {
        assert!(l.strip_prefix("nil\t").is_some_and(|r| r.starts_with(why)), "{l} (expected {why})");
    }
    assert_eq!(lines[6], "1\tnil", "the look that passes is ordered (the refused calls took no id)");
    assert_eq!(r.orders.career.writes.len(), 1);
    let CareerOp::CreateItem(spec) = &r.orders.career.writes[0].op else { panic!("a create") };
    let look = spec.look.as_ref().expect("the look ordered");
    assert_eq!(look.values.hook.as_deref(), Some("shaders/suit.wgsl"));
    assert_eq!((look.values.whole.colour, look.values.parts.len()), (Some(0x2040ff), 2));
    assert_eq!(look.masks.len(), 1);
    assert_eq!(
        (look.masks[0].material.as_str(), &look.masks[0].image),
        ("deck_mat", &ImageRef::Content("kit:texture/m1".parse().unwrap()))
    );
    let r = h.frame(at(1000, "menu", false)).unwrap();
    let lines = out(&h, "kit");
    assert_eq!(lines[..2], ["2\tnil", "3\tnil"]);
    assert!(
        lines[2].starts_with("nil\t") && lines[2].contains("look.colour: a colour 0xRRGGBB expected"),
        "{}",
        lines[2]
    );
    let looks: Vec<_> = r
        .orders
        .career
        .writes
        .iter()
        .map(|w| match &w.op {
            CareerOp::UpdateItem(u) => u.look.clone(),
            _ => panic!("an update"),
        })
        .collect();
    assert_eq!(looks.len(), 2);
    assert_eq!(looks[0], Some(None), "look = {{}} takes it off");
    let glow = looks[1].clone().flatten().expect("a look").values.whole.glow.expect("a glow");
    assert_eq!((glow.colour, glow.intensity, glow.always), (Some(0x00ff80), 4.0, true));
}
