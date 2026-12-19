use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use ssx_content::item::generated::GeneratedId;
use ssx_content::live::view::GeneratedLook;
use ssx_content::manifest::{Declarations, Files, Scripts};
use ssx_script::Limits;
use ssx_script::host::game::career::{CareerOp, Named};
use ssx_script::host::game::reads::{
    EquipmentView, EventView, FrontEndView, HudView, ItemRecordView, ItemsView, LoadoutView, PadAxes, WornView,
};
use ssx_script::host::game::state::{ProfileView, ShellView};
use ssx_script::host::game::ui::{PAD_ICONS, PadView};
use ssx_script::host::game::{GameFrame, LocalState, RideEvent, RiderView};
use ssx_script::host::package::PackageScripts;
use ssx_script::host::{HostConfig, ScriptHost, Side};
use ssx_script::value::NetValue;

fn config() -> HostConfig {
    let mut c = HostConfig::new(Side::Client);
    let b = &mut c.limits.budgets;
    (b.call, b.call_backstop) = (Limits::MAX_CHECKPOINTS, Duration::from_secs(2));
    (b.chain, b.chain_backstop) = (u64::MAX, Duration::from_secs(4));
    (b.tick, b.tick_checkpoints, b.tick_backstop) = (Duration::from_secs(4), u64::MAX, Duration::from_secs(4));
    c.limits.game.frame_bound = Duration::from_secs(4);
    c
}

fn package(name: &str, career: bool, src: &str) -> PackageScripts {
    let scripts = Scripts { client: vec!["client/*.luau".into()], server: vec![], shared: vec![] };
    let files = [("client/main.luau".to_string(), src.to_string())];
    let limits = config().limits;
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
    p.grants = Declarations { career, ..Declarations::NONE };
    p
}

fn out(h: &ScriptHost, name: &str) -> Vec<String> {
    h.take_output(name).map(|o| o.lines).unwrap_or_default()
}

static NAMES: &[(u16, &str)] = &[
    (0xE5, "HUD_ComboLevel"),
    (0xE9, "HUD_ComboTrickPoints"),
    (0x130, "HUD_Score"),
    (0x142, "HUD_TrickGrabName"),
    (0x14A, "HUD_TrickTier"),
    (0x1F0, "EQUIPMENT_current_state"),
];

fn s(v: &str) -> NetValue {
    NetValue::String(v.as_bytes().to_vec())
}

fn hud(score: f64, trick: &str, points: f64) -> HudView {
    let running = if trick.is_empty() { 0.0 } else { 1.0 };
    let mut values = BTreeMap::new();
    values.insert(0x130, NetValue::Number(score));
    values.insert(0x142, s(trick));
    values.insert(0x14A, NetValue::Number(2.0 * running));
    values.insert(0xE9, NetValue::Number(points));
    values.insert(0xE5, NetValue::Number(3.0 * running));
    values.insert(0x1F0, NetValue::Number(2.0));
    let mut objects = BTreeMap::new();
    objects.insert("hud_message", NetValue::Table(vec![(s("title"), s("Checkpoint"))]));
    HudView { names: NAMES, values, objects }
}

const ZOE: &str = "ssx:character/zoe";
const BOARD: &str = "ssx:board/board_zoe_default";

fn front_end(focus: usize) -> FrontEndView {
    let items = vec![BOARD.to_string(), "ssx:item/7".to_string(), String::new()];
    let record = ItemRecordView {
        title: "Lv 3 Board".into(),
        kind: 1,
        slot: 0,
        level: 3,
        rarity: 1,
        cost: 900,
        stats: vec![(11, 40)],
        rider: None,
        owned: true,
        equipped: false,
        offered: false,
    };
    let offer = GeneratedLook { id: GeneratedId(1_000_004), kind: 1, slot: 0, rider: 0, descriptions: [1, 2] };
    let equipment = EquipmentView {
        step: "gear",
        rider: Some(ZOE.into()),
        kind: Some(1),
        slot: 0,
        focus: Some(("items", focus + 1, items[focus].clone())),
        items,
        store: vec!["ssx:item/1000004".into()],
        inventory: Vec::new(),
        event: Some(EventView { id: "ssx:event/alps0101".into(), drop: "ssx:drop/alps0101".into(), mode: "race" }),
    };
    let loadout = LoadoutView { rider: ZOE.into(), worn: vec![WornView { kind: 1, slot: 0, id: BOARD.into() }] };
    let mut records = BTreeMap::new();
    records.insert("ssx:item/7".to_string(), record);
    let items = Arc::new(ItemsView { loadouts: vec![loadout], records, offers: vec![offer] });
    FrontEndView { equipment: Some(equipment), items }
}

fn profile() -> ProfileView {
    let owned = GeneratedLook { id: GeneratedId(7), kind: 1, slot: 0, rider: 0, descriptions: [3, 4] };
    ProfileView { credits: 5000, riders: Vec::new(), items: Vec::new(), made: Vec::new(), generated: vec![owned] }
}

fn menu(t: u64, focus: usize, x: f32) -> GameFrame {
    GameFrame {
        now: Duration::from_millis(t * 16),
        shell: ShellView { state: "main_menu", ..ShellView::default() },
        profile: Some(Arc::new(profile())),
        front_end: Some(Arc::new(front_end(focus))),
        hud: Some(Arc::new(hud(0.0, "", 0.0))),
        pad_axes: Some(PadAxes::checked([x, 0.5], [0.0, -1.0], [0.0, 0.25])),
        ..GameFrame::default()
    }
}

fn ride(t: u64, trick: &str, points: f64, events: Vec<RideEvent>) -> GameFrame {
    let state = LocalState {
        velocity: [0.0, 0.0, 10.0],
        speed: 10.0,
        air: true,
        grind: false,
        trick: None,
        score: 0.0,
        health: 1.0,
        finished: false,
    };
    GameFrame {
        now: Duration::from_millis(t * 16),
        shell: ShellView { state: "level", ..ShellView::default() },
        riders: vec![RiderView { key: 0, name: "Zoe".into(), position: [0.0; 3], local: Some(state), shown: true }],
        hud: Some(Arc::new(hud(1500.0, trick, points))),
        events,
        ..GameFrame::default()
    }
}

#[test]
fn the_front_ends_reads_are_a_players_packages_alone() {
    let probe = r#"
        addEventHandler("onClientRender", root, function()
            local p = ui.getPad()
            print(type(equipment), type(hud), p.sticks and p.sticks.left.x, p.triggers and p.triggers.right)
            print(pcall(hud.getValue, "HUD_Score"))
            print(pcall(hud.getValue, "EQUIPMENT_current_state"))
        end)
    "#;
    let h = ScriptHost::new(config()).unwrap();
    h.start(package("own", false, probe)).unwrap();
    let dir = std::env::temp_dir().join(format!("ssx-reads-server-{}", std::process::id()));
    h.start_server_resource(package("srv", false, probe), &dir).unwrap();
    h.frame(menu(1, 0, 0.75)).unwrap();
    assert_eq!(out(&h, "own"), ["table\ttable\t0.75\t0.25", "true\t0", "true\t2"]);
    let srv = out(&h, "srv");
    assert_eq!(srv[..2], ["nil\ttable\tnil\tnil", "true\t0"]);
    assert!(
        srv[2].starts_with("false") && srv[2].contains("a server's resource reads the HUD's values alone"),
        "{srv:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_pads_icons_are_the_games_setting_apart_from_its_kind() {
    let probe = r#"
        addEventHandler("onClientRender", root, function()
            local p = ui.getPad()
            print(p.input, p.kind, p.icons)
        end)
    "#;
    let h = ScriptHost::new(config()).unwrap();
    h.start(package("own", false, probe)).unwrap();
    h.frame(menu(1, 0, 0.0)).unwrap();
    let mut f = menu(2, 0, 0.0);
    f.ui.pad = PadView { input: "pad", kind: "xbox", icons: PAD_ICONS[1] };
    h.frame(f).unwrap();
    let mut f = menu(3, 0, 0.0);
    f.ui.pad = PadView { input: "pad", kind: "playstation", icons: PAD_ICONS[0] };
    h.frame(f).unwrap();
    assert_eq!(out(&h, "own"), ["keyboard\tnone\txbox", "pad\txbox\tplaystation", "pad\tplaystation\txbox"]);
}

#[test]
fn every_argument_is_checked() {
    let src = r#"
        addEventHandler("onClientRender", root, function()
            for _, id in { "ssx:character/zoe", "ssx:item/07", "ssx:item/4294967296", "ssx:item/x", 7, "../x" } do
                print((select(2, pcall(equipment.getItem, id))))
            end
            for _, n in { string.rep("H", 65), "HUD_Nothing", "KEYBOARD_Text", "USER_gamertag", 7 } do
                print((select(2, pcall(hud.getValue, n))))
            end
            print((select(2, pcall(hud.getObject, "fe_data"))))
            print(equipment.getItem("ssx:item/7").title, (pcall(equipment.getItem, " ssx:item/7")))
        end)
    "#;
    let h = ScriptHost::new(config()).unwrap();
    h.start(package("own", false, src)).unwrap();
    h.frame(menu(1, 0, 0.0)).unwrap();
    let lines = out(&h, "own");
    assert_eq!(lines.len(), 13, "{lines:?}");
    assert!(lines[0].contains("is not an item"), "{}", lines[0]);
    for l in &lines[1..12] {
        assert!(!l.is_empty() && l != "nil", "a refusal with its reason: {lines:?}");
    }
    assert!(lines[7].contains("not a value of the game's table"), "{}", lines[7]);
    assert!(lines[8].contains("not readable") && lines[9].contains("not readable"), "{lines:?}");
    assert_eq!(lines[12], "Lv 3 Board\tfalse");
}

#[test]
fn the_reads_a_frame_are_capped() {
    let src = r#"
        addEventHandler("onClientRender", root, function()
            local n, why = 0, nil
            for i = 1, 70 do
                local ok, e = pcall(equipment.getState)
                if not ok then why = e break end
                n = i
            end
            local m = 0
            for i = 1, 70 do
                if not pcall(hud.getValue, "HUD_Score") then break end
                m = i
            end
            print(n, m, why)
        end)
    "#;
    let h = ScriptHost::new(config()).unwrap();
    h.start(package("a", false, src)).unwrap();
    h.start(package("b", false, src)).unwrap();
    h.frame(menu(1, 0, 0.0)).unwrap();
    h.frame(menu(2, 0, 0.0)).unwrap();
    for p in ["a", "b"] {
        let lines = out(&h, p);
        assert_eq!(lines.len(), 2, "{lines:?}");
        for l in &lines {
            assert!(l.starts_with("64\t64\t") && l.contains("more than 64 front-end reads in one frame"), "{l}");
        }
    }
}

#[test]
fn a_read_is_a_copy_of_the_frame_handed() {
    let src = r#"
        local kept
        addEventHandler("onClientRender", root, function()
            local s = equipment.getState()
            if kept then print(kept.focus.index, kept.items[1], s.focus.index, s.focus.id, s.event.mode) end
            if not kept then
                kept = s
                kept.items[1] = "changed"
            end
            local l = equipment.getLoadouts()
            l[1].rider = "x"
            print(equipment.getLoadouts()[1].rider, #s.store, s.store[1], s.step, s.kind)
        end)
    "#;
    let h = ScriptHost::new(config()).unwrap();
    h.start(package("own", false, src)).unwrap();
    h.frame(menu(1, 0, 0.0)).unwrap();
    h.frame(menu(2, 1, 0.0)).unwrap();
    let lines = out(&h, "own");
    let row = "ssx:character/zoe\t1\tssx:item/1000004\tgear\t1";
    assert_eq!(lines, [row, "1\tchanged\t2\tssx:item/7\trace", row]);
}

#[test]
fn a_generated_item_is_written_by_its_id() {
    let src = r#"
        addEventHandler("onClientStateChange", root, function()
            print(career.sell("ssx:item/7"))
            print(career.buy("ssx:item/1000004"))
            print(career.sell("ssx:item/8"))
            print(career.buy("ssx:item/1000005"))
            print(career.grantItem("ssx:item/7"))
        end)
    "#;
    let h = ScriptHost::new(config()).unwrap();
    h.start(package("kit", true, src)).unwrap();
    let boot = GameFrame { shell: ShellView { state: "boot", ..ShellView::default() }, ..GameFrame::default() };
    h.frame(boot).unwrap();
    let r = h.frame(menu(1, 0, 0.0)).unwrap();
    let lines = out(&h, "kit");
    assert_eq!(lines[..2], ["1\tnil", "2\tnil"], "{lines:?}");
    assert!(lines[2].contains("no such item in the profile"), "{}", lines[2]);
    assert!(lines[3].contains("no such offer on the store's lists"), "{}", lines[3]);
    assert!(lines[4].starts_with("nil") && lines[4].contains("a generated item is not granted"), "{}", lines[4]);
    let ops: Vec<&CareerOp> = r.orders.career.writes.iter().map(|o| &o.op).collect();
    assert!(
        matches!(
            ops[..],
            [CareerOp::Sell(Named::Generated(GeneratedId(7))), CareerOp::Buy(Named::Generated(GeneratedId(1_000_004)))]
        ),
        "{ops:?}"
    );
}

#[test]
fn the_running_trick_and_the_combos_end_are_events() {
    let src = r#"
        addEventHandler("onClientTrickUpdate", root, function(name, tier, points, combo)
            print("update", name, tier, points, combo, source == getLocalRider())
        end)
        addEventHandler("onClientComboEnd", root, function(ok, trick, bonus, total, combo)
            print("end", ok, trick, bonus, total, combo)
        end)
    "#;
    let h = ScriptHost::new(config()).unwrap();
    h.start(package("own", false, src)).unwrap();
    h.frame(ride(1, "", 0.0, Vec::new())).unwrap();
    h.frame(ride(2, "Method", 250.0, Vec::new())).unwrap();
    h.frame(ride(3, "Method", 250.0, Vec::new())).unwrap();
    let end = RideEvent::ComboEnd {
        success: true,
        trick_points: 250.0,
        bonus_points: f64::NAN,
        total_points: 1e300,
        combo: u32::MAX,
    };
    h.frame(ride(4, "", 0.0, vec![end])).unwrap();
    let lines = out(&h, "own");
    assert_eq!(
        lines,
        ["update\tMethod\t2\t250\t3\ttrue", "end\ttrue\t250\t0\t1000000000000\t1048576", "update\t\t0\t0\t0\ttrue"],
    );
}
