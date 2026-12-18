use ssx_content::manifest::Action;

use super::*;

fn action(id: &str, key: Option<&str>) -> Action {
    Action { id: id.into(), title: id.to_uppercase(), description: String::new(), key: key.map(str::to_string) }
}

fn package(name: &str, order: u64, actions: Vec<Action>, slots: Vec<(Slot, Slot)>) -> PackageActions {
    PackageActions { package: name.into(), title: name.to_uppercase(), about: String::new(), order, actions, slots }
}

fn bound(id: &str) -> Slot {
    Slot::Bound(id.into())
}

const N7: Input = Input::Key(KeyCode::Numpad7);
const M: Input = Input::Key(KeyCode::KeyM);
const LS: Input = Input::Pad(GamepadButton::LeftThumb);

#[test]
fn the_players_bindings_come_first_then_the_suggestions_in_order() {
    let car = package(
        "car",
        2,
        vec![action("horn", Some("num_7")), action("lights", Some("m")), action("wipers", Some("p"))],
        vec![(Slot::Untouched, bound("pad:ls")), (Slot::Untouched, Slot::Untouched), (Slot::Cleared, Slot::Untouched)],
    );
    let bus = package(
        "bus",
        1,
        vec![action("bell", Some("num_7")), action("door", None)],
        vec![(Slot::Untouched, Slot::Untouched), (bound("m"), bound("pad:b"))],
    );
    let van = package(
        "van",
        3,
        vec![action("beep", Some("u")), action("odd", None)],
        vec![(Slot::Untouched, Slot::Untouched), (bound("pad:up"), bound("k"))],
    );
    let menu_keys: BTreeMap<String, Input> = [("van".to_string(), Input::Key(KeyCode::KeyU))].into();
    let r = resolve(&[car, bus, van], &menu_keys);
    assert_eq!(r["bus"][0].key, Some(N7));
    assert_eq!(
        r["car"][0],
        Resolved { key: None, pad: Some(LS), held: Some((N7, Holder::Action("bus".into(), "bell".into()))) }
    );
    assert_eq!(r["bus"][1], Resolved { key: Some(M), pad: None, held: None });
    assert_eq!(r["car"][1].held, Some((M, Holder::Action("bus".into(), "door".into()))));
    assert_eq!(r["car"][2], Resolved::default());
    assert_eq!(r["van"][0].held, Some((Input::Key(KeyCode::KeyU), Holder::Menu("van".into()))));
    assert_eq!(r["van"][1], Resolved::default());
}

fn gate(open: bool) -> Gate {
    Gate { riding: open, hud: true, typing: false, menus: false, released: 0 }
}

fn actions_of(packages: Vec<PackageActions>) -> Actions {
    let resolved = resolve(&packages, &BTreeMap::new());
    Actions { inputs: by_input(&packages, &resolved), resolved, packages, ..Actions::default() }
}

fn events(a: &mut Actions) -> Vec<(String, bool)> {
    a.events.drain(..).map(|e| (e.action, e.down)).collect()
}

#[test]
fn an_action_is_down_while_one_of_its_inputs_is() {
    let car = package("car", 1, vec![action("horn", Some("num_7"))], vec![(Slot::Untouched, bound("pad:ls"))]);
    let mut a = actions_of(vec![car]);
    let mut keys = ButtonInput::<KeyCode>::default();
    let mut pad = Gamepad::default();
    let frame = |a: &mut Actions, keys: &mut ButtonInput<KeyCode>, pad: &mut Gamepad, open: bool| {
        a.frame(&gate(open), keys, &[&*pad]);
        keys.clear();
        pad.digital_mut().clear();
    };
    keys.press(KeyCode::Numpad7);
    frame(&mut a, &mut keys, &mut pad, false);
    frame(&mut a, &mut keys, &mut pad, true);
    assert!(events(&mut a).is_empty() && a.held.is_empty());
    keys.release(KeyCode::Numpad7);
    frame(&mut a, &mut keys, &mut pad, true);
    keys.press(KeyCode::Numpad7);
    frame(&mut a, &mut keys, &mut pad, true);
    assert_eq!(events(&mut a), [("horn".to_string(), true)]);
    pad.digital_mut().press(GamepadButton::LeftThumb);
    frame(&mut a, &mut keys, &mut pad, true);
    keys.release(KeyCode::Numpad7);
    frame(&mut a, &mut keys, &mut pad, true);
    assert!(events(&mut a).is_empty());
    let mut f = GameFrame::default();
    a.fill(&mut f);
    assert!(f.actions.held.contains(&("car".to_string(), "horn".to_string())));
    pad.digital_mut().release(GamepadButton::LeftThumb);
    frame(&mut a, &mut keys, &mut pad, true);
    assert_eq!(events(&mut a), [("horn".to_string(), false)]);
    keys.press(KeyCode::Numpad7);
    keys.release(KeyCode::Numpad7);
    frame(&mut a, &mut keys, &mut pad, true);
    assert_eq!(events(&mut a), [("horn".to_string(), true), ("horn".to_string(), false)]);
    keys.press(KeyCode::Numpad7);
    frame(&mut a, &mut keys, &mut pad, true);
    frame(&mut a, &mut keys, &mut pad, false);
    assert_eq!(events(&mut a), [("horn".to_string(), true), ("horn".to_string(), false)]);
    let mut f = GameFrame::default();
    a.fill(&mut f);
    assert!(f.actions.held.is_empty() && f.actions.events.is_empty());
}

#[test]
fn the_oldest_presses_go_past_the_bound() {
    let mut a = Actions::default();
    for k in 0..MAX_ACTION_EVENTS + 3 {
        a.push(ActionEvent { package: "car".into(), action: format!("a{k}"), down: true, engages: false, released: 0 });
    }
    assert_eq!((a.events.len(), a.dropped), (MAX_ACTION_EVENTS, 3));
    assert_eq!(a.events.front().map(|e| e.action.as_str()), Some("a3"));
}

fn heard(a: &mut Actions) -> Vec<(String, bool, bool)> {
    a.events.drain(..).map(|e| (e.action, e.down, e.engages)).collect()
}

#[test]
fn actions_are_heard_on_the_game_screens_and_their_press_answers_the_player() {
    let slots = vec![(Slot::Untouched, bound("pad:rs")), (Slot::Untouched, bound("pad:start"))];
    let car = package("car", 1, vec![action("open", None), action("menu", None)], slots);
    let mut a = actions_of(vec![car]);
    let keys = ButtonInput::<KeyCode>::default();
    let mut pad = Gamepad::default();
    let menus = Gate { riding: false, hud: false, typing: false, menus: true, released: 0 };
    let shut = Gate { menus: false, ..menus };
    let typing = Gate { typing: true, ..menus };
    let ride = gate(true);
    let mut step = |a: &mut Actions, g: &Gate, press: &[GamepadButton], release: &[GamepadButton]| {
        press.iter().for_each(|b| pad.digital_mut().press(*b));
        release.iter().for_each(|b| pad.digital_mut().release(*b));
        a.frame(g, &keys, &[&pad]);
        pad.digital_mut().clear();
        heard(a)
    };
    let (rs, start) = (GamepadButton::RightThumb, GamepadButton::Start);
    let ev = |a: &str, down, engages| (a.to_string(), down, engages);
    assert_eq!(step(&mut a, &menus, &[rs], &[]), [ev("open", true, true)]);
    assert_eq!(step(&mut a, &menus, &[], &[rs]), [ev("open", false, false)]);
    assert_eq!(step(&mut a, &menus, &[start], &[start]), [ev("menu", true, false), ev("menu", false, false)]);
    assert_eq!(step(&mut a, &ride, &[rs], &[]), [ev("open", true, true)]);
    assert_eq!(step(&mut a, &ride, &[start], &[start]), [ev("menu", true, false), ev("menu", false, false)]);
    assert_eq!(step(&mut a, &menus, &[], &[]), [ev("open", false, false)]);
    assert!(step(&mut a, &menus, &[], &[rs]).is_empty());
    assert_eq!(step(&mut a, &menus, &[rs], &[]), [ev("open", true, true)]);
    assert_eq!(step(&mut a, &shut, &[], &[]), [ev("open", false, false)]);
    assert!(step(&mut a, &shut, &[], &[rs]).is_empty());
    assert!(step(&mut a, &shut, &[rs], &[rs]).is_empty());
    assert!(step(&mut a, &typing, &[rs], &[rs]).is_empty());
    assert!(a.held.is_empty());
}
