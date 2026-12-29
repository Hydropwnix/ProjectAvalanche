use super::*;
use crate::game::loc::Language;

fn loc(language: Language) -> Localization {
    let mut loc = Localization::empty(language);
    for (k, v) in crate::game::port::builtin_strings_in(language).expect("strings") {
        loc.add_port_string(&k, &v).expect("a string");
    }
    loc
}

fn said(language: Language, wanted: Prompts) -> Vec<(Option<&'static str>, String)> {
    texts(&mut loc(language), wanted).into_iter().flatten().map(|s| (s.key, s.text)).collect()
}

#[test]
fn the_prompts_name_the_key_of_the_players_device() {
    let keys = Prompts { chat: Some(0), join: true, pad: false };
    assert_eq!(
        said(Language::English, keys),
        [(Some("T"), "Chat".to_string()), (Some("F1"), "Quick Join".to_string())]
    );
    let pad = Prompts { pad: true, ..keys };
    assert_eq!(said(Language::English, pad), [(None, "Chat (hold)".to_string()), (None, "Quick Join".to_string())]);
    assert_eq!(said(Language::German, pad)[0], (None, "Chat (halten)".to_string()));
    assert!(said(Language::English, Prompts::default()).is_empty());
}

#[test]
fn the_homes_box_names_the_chats_key_alone() {
    let mut lib = ssx_gfx::testkit::empty_lib();
    let movie = ssx_gfx::testkit::hit_movie(&mut lib, Vec::new());
    let (mut vm, mut player) = (Vm::new(), Player::new());
    vm.load_level(&mut lib, &mut player, movie, 0);
    let clip = player.levels[&0];
    for (pad, key, text) in [(false, Some("T"), "Chat 3"), (true, None, "Chat (hold) 3")] {
        let wanted = Prompts { chat: Some(3), join: true, pad };
        assert_eq!(said(Language::English, Bar::Box(clip).names(wanted)), [(key, text.to_string())]);
        assert_eq!(Bar::Own(clip).names(wanted), wanted, "a screen's own bar has both");
    }
    assert!(!Bar::Box(clip).names(Prompts { join: true, ..Prompts::default() }).any(), "nothing to name");
}

#[test]
fn the_boxs_room_is_its_layouts() {
    use crate::author::Layout;
    let view = include_str!("../../../../../../assets/fe/views/ava_feedevents.json");
    let layout = Layout::parse("ava_feedevents.json", view).expect("the layout");
    let (root, inside) = (layout.symbol("AvaFeedEvents").unwrap(), layout.symbol("AvaFeedEventsBox").unwrap());
    let x = |s: &ssx_content::ui::layout::SymbolDef, name: &str| {
        s.children.iter().find(|c| c.instance == name).expect("a clip").x
    };
    let wide = |name: &str| layout.logic.panels.iter().find(|p| p.target == name).expect("a panel").width;
    let (home, friends) = (wide("mcBox.mcHomePanel"), wide("mcBox.mcPanel"));
    let [side, bar] = layout.logic.sides.as_slice() else { panic!("the box's and its bar's place by the page") };
    for (side, target) in [(side, "mcBox"), (bar, "mcCallouts")] {
        assert_eq!((side.target.as_str(), side.field.as_str(), side.both_right), (target, "bHome", true));
        assert_eq!(side.left, x(root, target));
    }
    assert_eq!(side.left + friends, side.right + home, "one right edge");
    assert_eq!(bar.left - side.left, bar.right - side.right, "the bar goes with the box");
    assert_eq!(side.right + home - x(inside, "txtTitle") - bar.right, BOX_ROOM);
    assert_eq!((layout.layer, layout.view.as_str()), ("LAYER_DYNAMIC_LEADERBOARD", BOX[1]));
}

#[test]
fn the_unread_lines_are_a_number_after_the_prompt_while_there_are_any() {
    let with = |n, pad| said(Language::English, Prompts { chat: Some(n), join: false, pad })[0].1.clone();
    assert_eq!([with(0, false), with(3, false), with(250, false)], ["Chat", "Chat 3", "Chat 99+"]);
    assert_eq!(with(3, true), "Chat (hold) 3");
}

#[test]
fn every_language_says_that_the_stick_is_held() {
    for language in Language::ALL {
        let of = |pad| said(language, Prompts { chat: Some(0), join: false, pad })[0].1.clone();
        let (key, stick) = (of(false), of(true));
        assert!(stick.len() > key.len() && stick.contains(&key), "{language:?}: {stick}");
    }
}

#[test]
fn a_prompt_is_drawn_from_its_icon_on() {
    use ssx_gfx::testkit::{empty_lib, hit_movie};
    let mut lib = empty_lib();
    let movie = hit_movie(&mut lib, Vec::new());
    let (mut vm, mut player) = (Vm::new(), Player::new());
    vm.load_level(&mut lib, &mut player, movie, 0);
    let root = player.levels[&0];
    let clip = player.create_empty_movie_clip(root, "mcAvaJoin", 1).expect("a clip");
    let mut cx = vm.ctx(&mut lib, &mut player);
    let mut at = Value::Object(cx.object_for(clip));
    for name in ["mcIcon", "mcIconXenon", "mcImageLoader", "mcContainer"] {
        let below = Value::Object(cx.new_object());
        cx.set_member(&at, name, below.clone()).unwrap();
        at = below;
    }
    let bar = Bar::After(clip);
    let set = |cx: &mut Ctx, alpha: f64, width: f64| {
        cx.set_member(&at, "_alpha", Value::Number(alpha)).unwrap();
        cx.set_member(&at, "_width", Value::Number(width)).unwrap();
    };
    let asked = |cx: &Ctx| Prompt { clip, style: STYLE_HUD, ready: true, shown: None, asked: cx.vm.time, up: false };
    let mut prompt = asked(&cx);
    set(&mut cx, 0.0, 0.0);
    assert!(!prompt.is_up(&mut cx, bar), "asked for");
    set(&mut cx, 0.0, 72.0);
    assert!(!prompt.is_up(&mut cx, bar), "loaded, not shown yet");
    set(&mut cx, 100.0, 36.0);
    assert!(prompt.is_up(&mut cx, bar));
    set(&mut cx, 0.0, 0.0);
    assert!(prompt.is_up(&mut cx, bar), "another icon loads: the text stands");
    let mut never = asked(&cx);
    cx.vm.time += ICON_WAIT / 2.0;
    assert!(!never.is_up(&mut cx, bar));
    cx.vm.time += ICON_WAIT;
    assert!(never.is_up(&mut cx, bar));
}

#[test]
fn the_sticks_icon_is_drawn_by_the_disc_in_the_bars_style() {
    fn log(cx: &mut Ctx, name: &str, this: Value, args: &[Value]) -> Result<Value, crate::avm1::Fault> {
        let before = cx.get_member(&this, "log")?;
        let (before, arg) = (cx.to_string(&before)?, cx.to_string(args.first().unwrap_or(&Value::Undefined))?);
        cx.set_member(&this, "log", Value::str(&format!("{before}{name} {arg};")))?;
        Ok(Value::Undefined)
    }
    let mut lib = ssx_gfx::testkit::empty_lib();
    let movie = ssx_gfx::testkit::hit_movie(&mut lib, Vec::new());
    let (mut vm, mut player) = (Vm::new(), Player::new());
    vm.load_level(&mut lib, &mut player, movie, 0);
    let clip = player.create_empty_movie_clip(player.levels[&0], "mcAvaChat", 1).expect("a clip");
    let mut cx = vm.ctx(&mut lib, &mut player);
    let label = Value::Object(cx.object_for(clip));
    let icon = Value::Object(cx.new_object());
    let set_style = cx.new_native(|cx, this, args| log(cx, "SetStyle", this, args));
    let set_icon = cx.new_native(|cx, this, args| log(cx, "SetButtonIcon", this, args));
    let set_text = cx.new_native(|cx, this, args| log(cx, "SetText", this, args));
    let width = cx.new_native(|_, _, _| Ok(Value::Number(80.0)));
    for (name, v) in [
        ("log", Value::str("")),
        ("mcIcon", icon.clone()),
        ("SetStyle", Value::Object(set_style)),
        ("SetButtonIcon", Value::Object(set_icon)),
        ("SetText", Value::Object(set_text)),
        ("GetButtonWidth", Value::Object(width)),
    ] {
        cx.set_member(&label, name, v).unwrap();
    }
    for style in [STYLE_HUD, STYLE_NORMAL] {
        cx.set_member(&label, "mStyle", Value::Number(style)).unwrap();
        cx.set_member(&label, "log", Value::str("")).unwrap();
        let bars = style_of(&mut cx, Bar::After(clip), &label, None);
        let mut prompt = Prompt { clip, style: bars, ready: true, shown: None, asked: 0.0, up: false };
        let want = Shown { key: None, text: "Chat (hold)".into() };
        assert_eq!(prompt.show(&mut cx, Bar::After(clip), want), Some(80.0));
        let said = cx.get_member(&label, "log").unwrap();
        let said = cx.to_string(&said).unwrap().to_string();
        assert_eq!(said, format!("SetStyle {style};SetButtonIcon {STICK_ICON};SetText Chat (hold);"));
        for name in ["_alpha", "_visible", "_x", "_y", "transform", "filters", "blendMode"] {
            assert!(cx.get_member(&icon, name).unwrap().is_nullish(), "{name} is the disc's");
        }
    }
}

#[test]
fn an_empty_bar_has_its_screens_style() {
    for name in ["equipment", "equipmentinventory", "settingsmenu", "activityfeedfriends"] {
        assert_eq!(screen_style(name), STYLE_NORMAL, "{name}");
    }
    for name in ["globalrange", "globalpeak", "explorerange", "exploreresults", "ava_hub"] {
        assert_eq!(screen_style(name), STYLE_HUD, "{name}");
    }
}
