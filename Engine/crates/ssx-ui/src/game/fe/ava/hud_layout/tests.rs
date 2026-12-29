use super::input::{Device, Drag, Pointer, Repeat, Repeats, held, hold, pointer, pressed};
use super::*;
use crate::game::fe::menus::settings;
use crate::game::input::KEYBOARD_DEVICE;
use crate::game::input::reader::{self as r, DEVICES, PadValues};
use crate::game::loc::{Language, Localization};
use crate::game::values::UiValues;

#[cfg(feature = "net")]
mod chat;

struct Screen {
    fe: FrontEnd,
    values: UiValues,
    loc: Localization,
    nav: Vec<String>,
}

impl Screen {
    fn new() -> Self {
        let mut fe = FrontEnd::without_data(ssx_assets::career::CareerDb::default());
        fe.settings.from_pause = true;
        Screen { fe, values: UiValues::new(), loc: Localization::empty(Language::English), nav: Vec::new() }
    }

    fn call<R>(&mut self, f: impl FnOnce(&mut FrontEnd, &mut FeEnv) -> R) -> R {
        let (values, loc, nav_events) = (&mut self.values, &mut self.loc, &mut self.nav);
        let ridernet = &mut crate::game::ridernet::NoRiderNet::default();
        f(
            &mut self.fe,
            &mut FeEnv {
                values,
                loc,
                nav_events,
                nav_idle: true,
                ridernet,
                live_events: (&mut Default::default(), 0),
                geocache: &crate::game::geocache::GeoCache::new(0),
            },
        )
    }

    fn act(&mut self, action: &str, number: f64) {
        let param = ActionParam { number, ..Default::default() };
        self.call(|fe, env| super::action(fe, env, action, &param));
    }

    fn open() -> Self {
        let mut s = Screen::new();
        s.call(super::open);
        assert!(s.fe.ava.hud.open && s.nav == [OPEN_PAUSE]);
        let h = &mut s.fe.ava.hud;
        h.visible = layout::visible(16.0 / 9.0);
        let stage = RectF::new(1000.0, 10.0, 1200.0, 50.0);
        let rest = Rest::new(stage).unwrap();
        h.parts =
            vec![Part { element: h.focus, rest, moves: SideMoves::default(), stage, visible: h.visible, drawn: stage }];
        s
    }
}

fn words(cx: &mut Ctx, v: &Value) -> String {
    cx.to_string(v).map(|s| s.to_string()).unwrap_or_default()
}

fn time() -> &'static str {
    ELEMENTS[layout::element("time").unwrap()].id
}

#[test]
fn the_screen_is_a_pauses_only_and_no_server_sessions() {
    let mut s = Screen::new();
    assert!(offered(&s.fe));
    s.fe.network_session = true;
    assert!(!offered(&s.fe));
    s.call(super::open);
    assert!(!s.fe.ava.hud.open && s.nav.is_empty(), "refused in a server's session");
    assert_eq!(s.fe.ui_sounds.last(), Some(&SOUND_REFUSED));
    s.fe.network_session = false;
    s.fe.settings.from_pause = false;
    assert!(!offered(&s.fe));
}

#[test]
fn the_settings_menu_lists_the_hud_page_in_a_pause() {
    let menu = ssx_content::ui::flow::menus::MENUS.iter().find(|m| m.name == "settings").unwrap();
    assert_eq!(menu.entries, settings::ENTRIES);
    assert!(!menu.keep_one_of.contains(&"hud"), "the page is listed only in a pause: never the one kept open");
    let mut lib = ssx_gfx::testkit::empty_lib();
    let (mut vm, mut player) = (crate::avm1::Vm::new(), crate::display::Player::new());
    let mut cx = vm.ctx(&mut lib, &mut player);
    let mut s = Screen::new();
    let items = |s: &mut Screen, cx: &mut Ctx| {
        let list = settings::build(&s.fe, cx, &s.values, &mut s.loc, "dp_settings_menu").unwrap();
        let n = cx.get_member(&list, "length").unwrap_or_default();
        let n = cx.to_number(&n) as usize;
        (0..n)
            .map(|k| {
                let o = cx.get_member(&list, &k.to_string()).unwrap_or_default();
                let text = cx.get_member(&o, "strItem").unwrap_or_default();
                let enabled = cx.get_member(&o, "bEnabled").unwrap_or_default();
                let param = cx.get_member(&o, "eventAdvanceParam").unwrap_or_default();
                (words(cx, &text), cx.to_bool(&enabled), cx.to_number(&param) as i32)
            })
            .collect::<Vec<_>>()
    };
    let paused = items(&mut s, &mut cx);
    assert_eq!(paused.len(), 4);
    assert_eq!(paused[3], ("TXT_AVA_HUD".to_string(), true, 4));
    s.fe.network_session = true;
    assert_eq!(items(&mut s, &mut cx)[3], ("TXT_AVA_HUD_OFFLINE".to_string(), false, 4));
    s.fe.settings.from_pause = false;
    assert_eq!(items(&mut s, &mut cx).len(), 3, "the front end's settings have the disc's three pages");
}

#[test]
fn a_held_control_repeats_on_the_menus_schedule() {
    let dt = 1.0 / 120.0;
    let mut rep = Repeat::default();
    let mut fired = Vec::new();
    for k in 0..=150 {
        for _ in 0..rep.fires(1, dt) {
            fired.push(k as f32 * dt);
        }
    }
    let want = [0.330, 0.575, 0.735, 0.895, 1.055, 1.215];
    assert_eq!(fired.len(), want.len(), "{fired:?}");
    for (got, want) in fired.iter().zip(want) {
        assert!(*got >= want - 1e-4 && *got <= want + dt + 1e-4, "{fired:?}");
    }
    assert_eq!(rep.fires(-1, dt), 0, "the other way starts over");
    assert_eq!(rep.fires(0, dt), 0);
}

#[test]
fn the_bumpers_and_triggers_are_read_on_every_device() {
    let mut pads = [PadValues::default(); DEVICES];
    pads[usize::from(KEYBOARD_DEVICE)].buttons[r::RIGHT_SHOULDER] = 1.0;
    pads[1].buttons[r::LEFT_TRIGGER] = 1.0;
    assert_eq!(held(&pads), [1, -1]);
    pads[0].buttons[r::LEFT_SHOULDER] = 1.0;
    assert_eq!(held(&pads), [0, -1]);
}

#[test]
fn a_held_control_fades_and_sizes_while_editing() {
    let mut s = Screen::open();
    let dt = 1.0 / 30.0;
    for _ in 0..30 {
        hold(Some(&mut s.fe), [-1, 1], dt);
    }
    assert_eq!(s.fe.ava.hud.draft.get(time()), Placement::default(), "picked, not edited");
    s.act("A_AvaHudSelect", 0.0);
    assert!(s.fe.ava.hud.editing);
    for _ in 0..30 {
        hold(Some(&mut s.fe), [-1, 1], dt);
    }
    let p = s.fe.ava.hud.draft.get(time());
    assert_eq!((p.opacity, p.size), (100 - 4 * OPACITY_STEP, 100 + 4 * SIZE_STEP));
    s.fe.ava.hud.asking = true;
    hold(Some(&mut s.fe), [-1, 1], 1.0);
    assert_eq!(s.fe.ava.hud.draft.get(time()), p);
    assert_eq!(s.fe.ava.hud.repeat, Repeats::default());
}

#[test]
fn the_guide_shows_the_device_last_used() {
    let mut s = Screen::new();
    pressed(Some(&mut s.fe), Some(KEYBOARD_DEVICE));
    s.call(super::open);
    assert_eq!(s.fe.ava.hud.device, Device::Keyboard, "opened from the keyboard");
    let mut s = Screen::open();
    assert_eq!(s.fe.ava.hud.device, Device::Pad);
    pressed(Some(&mut s.fe), Some(KEYBOARD_DEVICE));
    assert_eq!(s.fe.ava.hud.device, Device::Keyboard);
    pressed(Some(&mut s.fe), None);
    assert_eq!(s.fe.ava.hud.device, Device::Keyboard, "no press this frame");
    pointer(&mut s.fe, Pointer { at: [10.0, 10.0], moved: true, ..Default::default() });
    assert_eq!(s.fe.ava.hud.device, Device::Mouse);
    pressed(Some(&mut s.fe), Some(2));
    assert_eq!(s.fe.ava.hud.device, Device::Pad);
}

#[test]
fn a_keyboard_player_edits_resets_and_saves() {
    let mut s = Screen::open();
    s.act("A_AvaHudMoveX", 1.0);
    assert_eq!(s.fe.ava.hud.draft.get(time()), Placement::default(), "picking moves no part");
    s.act("A_AvaHudSelect", 0.0);
    s.act("A_AvaHudMoveX", -1.0);
    s.act("A_AvaHudMoveX", -1.0);
    s.act("A_AvaHudStep", 0.0);
    s.act("A_AvaHudMoveY", 1.0);
    s.act("A_AvaHudSize", 1.0);
    s.act("A_AvaHudOpacity", -1.0);
    let p = s.fe.ava.hud.draft.get(time());
    assert_eq!((p.x, p.y, p.size, p.opacity), (-2.0 * GRID, GRID * COARSE, 100 + SIZE_STEP, 100 - OPACITY_STEP));
    assert_eq!(p.rest, Some(s.fe.ava.hud.parts[0].rest), "the box it was measured with is kept");
    s.act("A_AvaHudReset", 0.0);
    assert!(s.fe.ava.hud.draft.get(time()).is_default());
    s.act("A_AvaHudSize", 1.0);
    s.act("A_AvaHudBack", 0.0);
    assert!(!s.fe.ava.hud.editing && s.fe.ava.hud.open, "Back stops editing");
    s.act("A_AvaHudSave", 0.0);
    assert!(!s.fe.ava.hud.open);
    assert_eq!(s.nav.last().map(String::as_str), Some(CLOSE_PAUSE));
    assert_eq!(s.fe.ava.hud.saved.get(time()).size, 100 + SIZE_STEP);
    assert_eq!(s.fe.ava.hud.live(), &s.fe.ava.hud.saved);
}

#[test]
fn back_with_changes_asks_before_it_leaves() {
    let mut s = Screen::open();
    s.act("A_AvaHudSelect", 0.0);
    s.act("A_AvaHudSize", -1.0);
    s.act("A_AvaHudBack", 0.0);
    s.act("A_AvaHudBack", 0.0);
    assert!(s.fe.ava.hud.asking && s.fe.ava.hud.open);
    s.act("A_AvaHudBack", 0.0);
    assert!(!s.fe.ava.hud.asking && s.fe.ava.hud.open, "Keep Editing");
    s.act("A_AvaHudBack", 0.0);
    s.act("A_AvaHudReset", 0.0);
    assert!(!s.fe.ava.hud.open && s.fe.ava.hud.saved.is_default(), "Don't Save");
    let mut s = Screen::open();
    s.act("A_AvaHudResetAll", 0.0);
    s.act("A_AvaHudBack", 0.0);
    assert!(!s.fe.ava.hud.open && !s.fe.ava.hud.asking, "nothing changed: no question");
}

#[test]
fn a_screen_closed_under_it_saves_nothing() {
    let mut s = Screen::open();
    s.act("A_AvaHudSelect", 0.0);
    s.act("A_AvaHudSize", 1.0);
    hold(Some(&mut s.fe), [1, 0], 1.0 / 30.0);
    deactivate(&mut s.fe);
    let h = &s.fe.ava.hud;
    assert!(!h.open && h.saved.is_default() && h.live().is_default() && h.parts.is_empty());
    assert!(h.mouse.is_none() && h.repeat == Repeats::default());
}

#[test]
fn the_pointer_moves_sizes_and_fades_a_part() {
    let mut s = Screen::open();
    let at = |x: f32, y: f32| [x, y];
    let read =
        |at: [f32; 2], left: [bool; 2], middle: [bool; 2], wheel: i32| Pointer { at, moved: true, left, middle, wheel };
    assert!(!pointer(&mut s.fe, read(at(1100.0, 30.0), [true, true], [false; 2], 0)));
    assert!(s.fe.ava.hud.editing && matches!(s.fe.ava.hud.mouse, Some(Drag::Move { .. })));
    pointer(&mut s.fe, read(at(1100.0 - 19.0, 30.0 + 12.0), [false, true], [false; 2], 0));
    let p = s.fe.ava.hud.draft.get(time());
    assert_eq!((p.x, p.y), (-2.0 * GRID, 2.0 * GRID), "on the grid: −19 → −16, 12 → 16");
    pointer(&mut s.fe, read(at(1081.0, 42.0), [false, false], [false; 2], 0));
    assert!(s.fe.ava.hud.mouse.is_none());
    pointer(&mut s.fe, read(at(1090.0, 40.0), [false; 2], [false; 2], 2));
    assert_eq!(s.fe.ava.hud.draft.get(time()).size, 100 + 2 * SIZE_STEP);
    pointer(&mut s.fe, read(at(1090.0, 40.0), [false; 2], [true, true], 0));
    pointer(&mut s.fe, read(at(1050.0, 40.0), [false; 2], [false, true], 0));
    assert_eq!(s.fe.ava.hud.draft.get(time()).opacity, 80, "40 px left: 20 % less");
    pointer(&mut s.fe, read(at(1050.0, 40.0), [false; 2], [false; 2], 0));
    pointer(&mut s.fe, read(at(200.0, 600.0), [true, true], [false; 2], 0));
    assert!(!s.fe.ava.hud.editing, "a press on no part stops editing");
    s.fe.ava.hud.asking = true;
    assert!(pointer(&mut s.fe, read(at(1100.0, 30.0), [true, true], [false; 2], 0)), "the question's");
}

#[test]
fn the_wheel_and_the_middle_button_over_no_part_change_only_the_edited_one() {
    let mut s = Screen::open();
    let read =
        |at: [f32; 2], middle: [bool; 2], wheel: i32| Pointer { at, moved: true, left: [false; 2], middle, wheel };
    let nowhere = [200.0, 600.0];
    assert!(!s.fe.ava.hud.editing && s.fe.ava.hud.part_at(nowhere).is_none());
    let before = s.fe.ava.hud.draft.clone();
    pointer(&mut s.fe, read(nowhere, [true, true], 0));
    pointer(&mut s.fe, read([160.0, 600.0], [false, true], 0));
    pointer(&mut s.fe, read([160.0, 600.0], [false; 2], 2));
    let h = &s.fe.ava.hud;
    assert!(!h.editing && h.mouse.is_none() && h.draft == before, "picking out: nothing changes");
    s.act("A_AvaHudSelect", 0.0);
    assert!(s.fe.ava.hud.editing);
    pointer(&mut s.fe, read(nowhere, [true, true], 0));
    pointer(&mut s.fe, read([160.0, 600.0], [false, true], 0));
    pointer(&mut s.fe, read([160.0, 600.0], [false; 2], 0));
    pointer(&mut s.fe, read([160.0, 600.0], [false; 2], 1));
    let p = s.fe.ava.hud.draft.get(time());
    assert_eq!((p.opacity, p.size), (80, 100 + SIZE_STEP), "editing: the edited part, 40 px left and one step up");
}

#[test]
fn a_move_stops_at_the_windows_edge() {
    let mut s = Screen::open();
    s.act("A_AvaHudSelect", 0.0);
    for _ in 0..40 {
        s.act("A_AvaHudMoveX", 1.0);
    }
    assert_eq!(s.fe.ava.hud.draft.get(time()).x, 80.0);
    s.act("A_AvaHudMoveX", -1.0);
    assert_eq!(s.fe.ava.hud.draft.get(time()).x, 72.0);
}

#[test]
fn the_views_data_names_the_devices_controls() {
    let mut lib = ssx_gfx::testkit::empty_lib();
    let (mut vm, mut player) = (crate::avm1::Vm::new(), crate::display::Player::new());
    let mut cx = vm.ctx(&mut lib, &mut player);
    let mut s = Screen::open();
    let field = |s: &Screen, cx: &mut Ctx, k: &str| {
        let o = build(&s.fe, cx).unwrap();
        let v = cx.get_member(&o, k).unwrap_or_default();
        words(cx, &v)
    };
    assert_eq!(field(&s, &mut cx, "bPadGuide"), "true");
    assert_eq!(field(&s, &mut cx, "bKeysGuide"), "false");
    s.fe.ava.hud.device = Device::Keyboard;
    assert_eq!(field(&s, &mut cx, "bPadGuide"), "false");
    assert_eq!(field(&s, &mut cx, "keys"), "TXT_AVA_HUD_KEYS_CHOOSE");
    s.act("A_AvaHudSelect", 0.0);
    assert_eq!(field(&s, &mut cx, "bKeysEdit"), "true");
    assert_eq!(field(&s, &mut cx, "keys"), "TXT_AVA_HUD_KEYS_EDIT");
    assert_eq!(field(&s, &mut cx, "askKeep"), "Backspace: TXT_AVA_HUD_ASK_KEEP");
    s.fe.ava.hud.device = Device::Mouse;
    assert_eq!(field(&s, &mut cx, "keys"), "TXT_AVA_HUD_MOUSE");
    s.fe.ava.hud.open = false;
    assert!(build(&s.fe, &mut cx).is_none());
}

fn drawn_edges(cx: &Ctx, size: (u32, u32)) -> (f32, f32) {
    use crate::render::{Command, Renderer, ScaleMode};
    let extra = crate::game::display_class::hud_extra_for(size.0, size.1) as f32;
    let list = Renderer::new().build(cx.lib, cx.player, size, ScaleMode::ShowAll);
    let mut edges = (f32::MAX, f32::MIN);
    for c in &list.commands {
        let Command::Draw(d) = c else { continue };
        for v in &d.mesh.vertices {
            let x = d.transform.apply(v[0], v[1]).0 - extra;
            edges = (edges.0.min(x), edges.1.max(x));
        }
    }
    edges
}

fn shape_movie(lib: &mut crate::library::Library, path: &str, size: (i32, i32), at: (i32, i32)) -> usize {
    use crate::library::{Character, FrameDef, FrameTag, MovieDef, TimelineDef};
    use std::collections::HashMap;
    use std::sync::Arc;
    let id = lib.movies().len();
    let place = FrameTag::Place(Arc::new(ssx_gfx::testkit::at(1, 1, "mcShape", at.0, at.1, 1.0)));
    let shape = ssx_gfx::testkit::rect_shape(1, size.0 * 20, size.1 * 20);
    lib.insert_movie(MovieDef {
        path: path.into(),
        dir: String::new(),
        version: 8,
        frame_rate: 30.0,
        stage: RectF::new(0.0, 0.0, 25600.0, 14400.0),
        background: None,
        swf_name: "Shape".into(),
        root: Arc::new(TimelineDef {
            movie: id,
            id: 0,
            frames: vec![FrameDef { tags: vec![place], ..Default::default() }],
        }),
        chars: HashMap::from([(1, Character::Shape(Arc::new(shape)))]),
        exports: HashMap::new(),
        imports: HashMap::new(),
        scaling_grids: HashMap::new(),
    })
}

#[test]
fn both_standings_are_drawn_in_their_box_at_every_size_and_window() {
    let boards = [
        ("standings", "db_hud_leaderboard", "components/hud/leaderboard.gfx"),
        ("leaderboard", "db_hud_dynamic_leaderboard", "components/hud/dynamicleaderboard.gfx"),
    ];
    for (part, binding, path) in boards {
        for (window, extra) in [((1280, 720), 0.0), ((1720, 720), 220.0), ((2560, 720), 640.0)] {
            for (size, x) in [(50, 0.0), (100, 0.0), (100, -400.0), (150, -400.0), (200, -400.0), (200, 4096.0)] {
                let at = format!("{part}, {window:?}, {size} %, {x}");
                let mut lib = ssx_gfx::testkit::empty_lib();
                let movie = shape_movie(&mut lib, path, (200, 40), (950, 0));
                let (mut vm, mut player) = (crate::avm1::Vm::new(), crate::display::Player::new());
                vm.load_level(&mut lib, &mut player, movie, 0);
                player.hud_extra = crate::game::display_class::hud_extra_for(window.0, window.1);
                assert_eq!(player.hud_extra, extra);
                let root = player.levels[&0];
                let mut cx = vm.ctx(&mut lib, &mut player);

                let mut ui = crate::game::GameUi::for_tests(crate::game::nav::Nav::default());
                ui.set_window_ratio(window.0, window.1);
                let mut fe = FrontEnd::without_data(ssx_assets::career::CareerDb::default());
                (fe.ava.hud.loaded, fe.ava.hud.open) = (true, true);
                fe.ava.hud.draft.set(part, Placement { x, size, ..Placement::default() });
                ui.fe = Some(fe);
                ui.hud
                    .bind_for_tests(binding, crate::game::clip::Clip::resolve(&mut cx, "_level0").expect("the board"));
                for _ in 0..12 {
                    ui.place_hud(&mut cx);
                }
                let hud = &mut ui.fe.as_mut().expect("a front end").ava.hud;
                let element = layout::element(part).expect("a part");
                let shown = hud.part(element).unwrap_or_else(|| panic!("{at}: no box"));
                let (b, rest) = (shown.drawn, shown.rest);
                let near = |(l, r): (f32, f32)| (l - b.x0).abs() <= 1.0 && (r - b.x1).abs() <= 1.0;
                let edges = drawn_edges(&cx, window);
                assert!(near(edges), "{at}: drawn {edges:?}, its box {:?}", (b.x0, b.x1));
                assert!(((b.x1 - b.x0) - 2.0 * f32::from(size)).abs() <= 2.0, "{at}: {} wide", b.x1 - b.x0);
                assert!(b.x0 >= -extra as f32 - 1.0 && b.x1 <= 1280.0 + extra as f32 + 1.0, "{at}: on the screen");
                hud.open = false;
                hud.saved.set(part, Placement { x, size, rest: Some(rest), ..Placement::default() });
                ui.place_hud(&mut cx);
                assert_eq!(cx.player.hud_placements.contains_key(&root), (size, x) != (100, 0.0), "{at}");
                let edges = drawn_edges(&cx, window);
                assert!(near(edges), "{at}: drawn {edges:?} in the ride, its box {:?}", (b.x0, b.x1));
            }
        }
    }
}
