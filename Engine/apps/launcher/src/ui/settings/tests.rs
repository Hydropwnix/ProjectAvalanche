use eframe::egui::{Context, Event, Id, Key as EKey, Pos2, Rect, pos2, vec2};

use super::controls;
use super::page::{self, Asked, State, View, control_id};
use super::table::{Button, Control, Group, Input, Key, Row, Table, Tables};
use crate::ui::SettingsTab;
use crate::ui::frame::Frame;
use crate::ui::nav::Dir;
use crate::ui::shell::opt_id;
use crate::ui::style as st;
use crate::ui::test_pass::{self as pass, SCREEN};

fn select(shown: &str, options: &[&str], on: Option<usize>) -> Control {
    Control::Select { shown: shown.to_owned(), options: options.iter().map(|o| (*o).to_owned()).collect(), on }
}

fn tables() -> Tables {
    let switches = (0..5u8).map(|i| Row::new(Key::Qol(i), "A switch", "Its line", Control::Switch(false)));
    let display = vec![
        Row::new(Key::Monitor, "Monitor", "Where the game opens", select("Primary", &["Primary", "Second"], Some(0))),
        Row::new(
            Key::Resolution,
            "Resolution",
            "Its size",
            select("1920 x 1080", &["1280 x 720", "1920 x 1080", "2560 x 1440"], Some(1)),
        ),
    ];
    let mut low = switches.collect::<Vec<_>>();
    low.push(Row::new(Key::Language, "Language", "Text", select("English", &["English", "French", "German"], None)));
    vec![
        (SettingsTab::Display, Table::new("Display", vec![Group::new("Window", display)])),
        (SettingsTab::Gameplay, Table::new("Gameplay", vec![Group::new("Low", low)])),
    ]
}

fn selects(tables: &Tables) -> Vec<(SettingsTab, Key, usize, Option<usize>)> {
    let mut out = Vec::new();
    for (tab, table) in tables {
        for row in table.rows() {
            if let Control::Select { options, on, .. } = &row.control {
                out.push((*tab, row.key, options.len(), *on));
            }
        }
    }
    out
}

fn frame(ctx: &Context, tables: &Tables, tab: SettingsTab, state: &mut State, events: Vec<Event>) -> Vec<Asked> {
    let view = View { tables, tab, reduce_motion: true };
    pass::frame(ctx, events, |ui| page::page(ui, &Frame::new(SCREEN, 1.0, false), &view, state))
}

fn picked(asked: &[Asked]) -> Option<(Key, Input)> {
    asked.iter().find_map(|a| a.input.clone())
}

fn rect(ctx: &Context, id: Id, what: &str) -> eframe::egui::Rect {
    pass::rect(ctx, id).unwrap_or_else(|| panic!("{what} was not drawn"))
}

const LIST: &str = "settings list";

#[test]
fn every_dropdown_opens_with_a_click_and_takes_the_option_clicked() {
    let tables = tables();
    for (tab, key, count, on) in selects(&tables) {
        let ctx = pass::ctx();
        let mut state = State::default();
        frame(&ctx, &tables, tab, &mut state, Vec::new());
        let at = rect(&ctx, control_id(tab, key), "the box").center();
        frame(&ctx, &tables, tab, &mut state, pass::press(at));
        frame(&ctx, &tables, tab, &mut state, pass::release(at));
        assert_eq!(state.list.map(|(k, _)| k), Some(key), "{key:?}: the click left the list shut");
        let want = count - 1;
        assert_ne!(Some(want), on, "{key:?}: the test needs another option than the value");
        let option = rect(&ctx, opt_id(LIST, want), "the option").center();
        frame(&ctx, &tables, tab, &mut state, pass::point(option));
        frame(&ctx, &tables, tab, &mut state, pass::press(option));
        let asked = frame(&ctx, &tables, tab, &mut state, pass::release(option));
        assert_eq!(picked(&asked), Some((key, Input::Pick(want))), "{key:?}");
        assert_eq!(state.list, None, "{key:?}: the list stays open after the pick");
    }
}

#[test]
fn every_dropdown_opens_with_enter_and_takes_a_pick_through_the_keys() {
    let tables = tables();
    for (tab, key, count, on) in selects(&tables) {
        let ctx = pass::ctx();
        let mut state = State::default();
        let id = control_id(tab, key);
        frame(&ctx, &tables, tab, &mut state, Vec::new());
        ctx.memory_mut(|m| m.request_focus(id));
        frame(&ctx, &tables, tab, &mut state, Vec::new());
        frame(&ctx, &tables, tab, &mut state, pass::key(EKey::Enter));
        assert_eq!(state.list.map(|(k, _)| k), Some(key), "{key:?}: Enter left the list shut");
        let first = on.unwrap_or(0);
        assert_eq!(pass::focused(&ctx), Some(opt_id(LIST, first)), "{key:?}: the keys are not on the value");
        frame(&ctx, &tables, tab, &mut state, Vec::new());
        pass::arrow(&ctx, Dir::Down);
        let next = (first + 1).min(count - 1);
        assert_eq!(pass::focused(&ctx), Some(opt_id(LIST, next)), "{key:?}: Down did not move in the list");
        let asked = frame(&ctx, &tables, tab, &mut state, pass::key(EKey::Enter));
        assert_eq!(picked(&asked), Some((key, Input::Pick(next))), "{key:?}");
        assert_eq!(state.list, None, "{key:?}");
        frame(&ctx, &tables, tab, &mut state, Vec::new());
        assert_eq!(pass::focused(&ctx), Some(id), "{key:?}: the keys did not go back to the box");
        frame(&ctx, &tables, tab, &mut state, pass::key(EKey::Enter));
        assert!(state.list.is_some(), "{key:?}: Enter did not open the list again");
        let asked = frame(&ctx, &tables, tab, &mut state, pass::key(EKey::Escape));
        assert_eq!((picked(&asked), state.list), (None, None), "{key:?}");
        frame(&ctx, &tables, tab, &mut state, Vec::new());
        assert_eq!(pass::focused(&ctx), Some(id), "{key:?}: Esc did not give the keys back to the box");
    }
}

#[test]
fn every_control_answers_the_pointer() {
    let segments = Control::Segments { options: vec![("First".into(), true), ("Second".into(), true)], on: Some(0) };
    let cases: [(&str, Control, Option<eframe::egui::Color32>); 7] = [
        ("an off switch", Control::Switch(false), None),
        ("an on switch", Control::Switch(true), Some(st::CYAN_HOVER)),
        ("a dropdown", select("English", &["English", "French"], Some(0)), Some(st::HOVER_LINE)),
        ("a segment not chosen", segments, None),
        ("a slider", Control::Slider { fraction: 0.5, shown: "50 %".into() }, Some(st::CYAN_HOVER)),
        ("a button", Control::Buttons(vec![Button::new("Run")]), Some(st::HOVER_LINE)),
        ("a primary button", Control::Buttons(vec![Button::new("Go").primary()]), Some(st::CYAN_HOVER)),
    ];
    for (name, control, colour) in cases {
        let ctx = pass::ctx();
        st::set_reduce_motion(&ctx, true);
        let size = vec2(controls::width(&ctx, &control), controls::height(&ctx, &control));
        let rect = Rect::from_min_size(pos2(100.0, 100.0), size);
        let on: Pos2 = match &control {
            Control::Segments { .. } => pos2(rect.max.x - 6.0, rect.center().y),
            Control::Slider { .. } => pos2(rect.min.x + 40.0, rect.center().y),
            _ => rect.center(),
        };
        let look = |at: Pos2| {
            let draw = |ui: &mut eframe::egui::Ui| {
                controls::draw(ui, Id::new("control"), rect, &control);
            };
            pass::painted(&ctx, pass::point(at), draw);
            pass::painted(&ctx, Vec::new(), draw)
        };
        let rest = look(pos2(4.0, 4.0));
        let hovered = look(on);
        assert_ne!(rest, hovered, "{name}: nothing changes under the pointer");
        if let Some(colour) = colour {
            let c = format!("{colour:?}");
            assert!(hovered.contains(&c) && !rest.contains(&c), "{name}: the hover's colour {c} is not shown");
        }
    }
}

#[test]
fn a_rows_log_wraps_in_its_box() {
    let log = pass::long_log();
    let row = Row::new(Key::GameLog, "Output", "Of the last start", Control::Buttons(vec![Button::new("Copy")]))
        .log(Some(log.clone()));
    let tables = vec![(SettingsTab::Troubleshooting, Table::new("Troubleshooting", vec![Group::new("", vec![row])]))];
    let ctx = pass::ctx();
    let mut state = State::default();
    frame(&ctx, &tables, SettingsTab::Troubleshooting, &mut state, Vec::new());
    let view = View { tables: &tables, tab: SettingsTab::Troubleshooting, reduce_motion: true };
    let painted = pass::texts(&ctx, Vec::new(), |ui| {
        page::page(ui, &Frame::new(SCREEN, 1.0, false), &view, &mut state);
    });
    let rows: Vec<_> = painted.iter().filter(|p| p.text.len() > 3 && log.contains(p.text.as_str())).collect();
    assert!(rows.len() > log.lines().count(), "the log did not wrap: {} rows", rows.len());
    for p in &rows {
        assert!(
            p.rect.max.x <= p.clip.max.x + 0.5,
            "a row passes its box ({:?} over {:?}): {:?}",
            p.rect,
            p.clip,
            p.text
        );
    }
    let unspaced = |t: &str| t.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let drawn: String = rows.iter().map(|p| unspaced(&p.text)).collect();
    assert_eq!(drawn, unspaced(&log), "the rows are not the log's lines");
}

#[test]
fn a_long_log_scrolls_to_its_end_wrapped() {
    let mut log: Vec<String> =
        (0..300).map(|i| format!("line {i}: {}", pass::long_log().lines().nth(i % 5).unwrap_or(""))).collect();
    log.push("the very last line".to_owned());
    let log = log.join("\n");
    let row = Row::new(Key::GameLog, "Output", "Of the last start", Control::Buttons(vec![Button::new("Copy")]))
        .log(Some(log.clone()));
    let tables = vec![(SettingsTab::Troubleshooting, Table::new("Troubleshooting", vec![Group::new("", vec![row])]))];
    let ctx = pass::ctx();
    let mut state = State::default();
    for _ in 0..3 {
        frame(&ctx, &tables, SettingsTab::Troubleshooting, &mut state, Vec::new());
    }
    let view = View { tables: &tables, tab: SettingsTab::Troubleshooting, reduce_motion: true };
    let painted = pass::texts(&ctx, Vec::new(), |ui| {
        page::page(ui, &Frame::new(SCREEN, 1.0, false), &view, &mut state);
    });
    let rows: Vec<_> = painted.iter().filter(|p| p.text.len() > 3 && log.contains(p.text.as_str())).collect();
    assert!(rows.iter().any(|p| p.text == "the very last line"), "the log's end is not in sight");
    for p in &rows {
        let room = p.clip.max.x - super::scroll::BAR + 0.5;
        assert!(p.rect.max.x <= room, "a row reaches under the bar ({:?}, clip {:?}): {:?}", p.rect, p.clip, p.text);
    }
}
