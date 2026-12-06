use super::{Item, Kind, Menu, Page, Row, Tab, Value, limits, number_text, parse_number, stepped};

fn row(id: &str, kind: Kind) -> Row {
    Row {
        id: id.into(),
        label: id.into(),
        description: String::new(),
        enabled: true,
        picture: None,
        input: false,
        kind,
    }
}

fn menu(rows: Vec<Row>) -> Menu {
    Menu {
        package: "test.pkg".into(),
        title: "Test".into(),
        description: String::new(),
        pages: vec![Page { id: "main".into(), title: "Main".into(), subtitle: String::new(), rows }],
    }
}

fn checks(kind: Kind) -> bool {
    menu(vec![row("r", kind)]).check().is_ok()
}

fn items(n: usize) -> Vec<Item> {
    (0..n).map(|k| Item { id: format!("i{k}"), label: "x".into(), value: String::new(), picture: None }).collect()
}

#[test]
fn hostile_menus_are_refused() {
    let long = "x".repeat(limits::TITLE + 1);
    let mut m = menu(vec![]);
    m.title = long.clone();
    assert!(m.check().unwrap_err().why.contains("longer"));
    let mut m = menu(vec![]);
    m.package = "bad id/..".into();
    assert!(m.check().is_err());
    let mut m = menu(vec![]);
    m.description = "1\n2\n3\n4\n5".into();
    assert!(m.check().unwrap_err().why.contains("lines"));
    assert!(menu((0..=limits::ROWS).map(|k| row(&format!("r{k}"), Kind::Header)).collect()).check().is_err());
    assert!(menu(vec![row("a", Kind::Header), row("a", Kind::Header)]).check().is_err(), "two rows of one id");
    assert!(!checks(Kind::Label { value: "a\u{7}b".into() }), "a control character");
    assert!(!checks(Kind::Choice { values: vec!["a".into()], index: 1 }));
    assert!(!checks(Kind::Choice { values: vec![], index: 0 }));
    for (min, max, step, value) in
        [(0.0, 1.0, 0.0, 0.5), (1.0, 0.0, 0.1, 0.5), (f64::NAN, 1.0, 0.1, 0.5), (0.0, 1e12, 1e-3, 0.0)]
    {
        assert!(!checks(Kind::Slider { min, max, step, value, text: None }), "{min} {max} {step}");
    }
    assert!(!checks(Kind::Slider { min: 0.0, max: 1.0, step: 0.1, value: 2.0, text: None }), "a value out of range");
    assert!(!checks(Kind::Number { min: 0.0, max: 1.0, step: 0.1, decimals: limits::DECIMALS + 1, value: 0.0 }));
    assert!(!checks(Kind::Text { value: String::new(), max_len: 0 }));
    assert!(!checks(Kind::Text { value: "abc".into(), max_len: 2 }));
    assert!(!checks(Kind::Page { target: "nowhere".into() }));
    let list = |n: usize| Kind::List {
        tabs: vec![Tab { id: "t".into(), title: String::new(), items: items(n) }],
        search: true,
        tiles: false,
    };
    assert!(checks(list(limits::ITEMS)));
    assert!(!checks(list(limits::ITEMS + 1)));
    let two = vec![
        Tab { id: "a".into(), title: String::new(), items: items(1) },
        Tab { id: "b".into(), title: "B".into(), items: vec![] },
    ];
    assert!(!checks(Kind::List { tabs: two, search: false, tiles: true }), "an untitled tab beside another");
}

#[test]
fn colours_and_canvases_are_bounded() {
    assert!(checks(Kind::Colour { value: 0xFF8800, swatches: vec![], wheel: true }));
    assert!(!checks(Kind::Colour { value: 0x100_0000, swatches: vec![], wheel: true }));
    assert!(!checks(Kind::Colour { value: 0, swatches: vec![], wheel: false }), "no way to pick");
    assert!(!checks(Kind::Colour { value: 0, swatches: vec![0x100_0000], wheel: false }));
    assert!(!checks(Kind::Colour { value: 0, swatches: vec![0; limits::SWATCHES + 1], wheel: true }));
    assert!(checks(Kind::Canvas { rows: limits::CANVAS_ROWS }));
    assert!(!checks(Kind::Canvas { rows: 0 }) && !checks(Kind::Canvas { rows: limits::CANVAS_ROWS + 1 }));
    let mut rows: Vec<Row> = (0..limits::ROWS - 5).map(|k| row(&format!("r{k}"), Kind::Header)).collect();
    rows.push(row("canvas", Kind::Canvas { rows: 6 }));
    assert!(menu(rows).check().unwrap_err().why.contains("rows"), "a canvas's rows count against the page's");
}

#[test]
fn values_are_checked_as_the_rows_own() {
    let slider = Kind::Slider { min: 0.0, max: 100.0, step: 1.0, value: 50.0, text: None };
    let colour = Kind::Colour { value: 0, swatches: vec![0xFF0000], wheel: false };
    let mut m = menu(vec![row("toggle", Kind::Toggle { on: false }), row("slider", slider), row("colour", colour)]);
    m.set("main", "toggle", Value::Bool(true)).unwrap();
    assert!(matches!(m.row("main", "toggle").unwrap().kind, Kind::Toggle { on: true }));
    assert!(m.set("main", "toggle", Value::Index(0)).is_err());
    assert!(m.set("main", "slider", Value::Number(1000.0)).is_err());
    assert!(matches!(m.row("main", "slider").unwrap().kind, Kind::Slider { value: 50.0, .. }));
    m.set("main", "colour", Value::Colour(0x00FF00)).unwrap();
    assert!(m.set("main", "colour", Value::Colour(0x1FF_FFFF)).is_err());
    assert!(matches!(m.row("main", "colour").unwrap().kind, Kind::Colour { value: 0x00FF00, .. }));
    assert!(m.set("main", "nothing", Value::Bool(true)).is_err());
    m.check().unwrap();
}

#[test]
fn numbers_step_and_parse() {
    assert_eq!(stepped(100.0, 30.0, 150.0, 10.0, true), Some(110.0));
    assert_eq!(stepped(150.0, 30.0, 150.0, 10.0, true), None);
    assert_eq!(stepped(35.0, 30.0, 150.0, 10.0, false), Some(30.0), "off the grid: to its next point");
    assert_eq!(stepped(1.1, 0.5, 2.0, 0.1, true), Some(1.2));
    let mut v = 0.5;
    let mut seen = Vec::new();
    while let Some(next) = stepped(v, 0.5, 2.0, 0.1, true) {
        v = next;
        seen.push(v);
    }
    let want: Vec<f64> = (6..=20).map(|k| f64::from(k) / 10.0).collect();
    assert_eq!(seen, want, "every point written as its decimal, the last at the bound");
    assert_eq!(stepped(0.3, 0.0, 1.0, 0.1, false), Some(0.2));
    assert_eq!(stepped(1e15, 0.0, 2e15, 0.25, true), Some(1e15 + 0.25), "large values keep their quarter");
    assert_eq!(number_text(-0.0001, 2), "0.00");
    assert_eq!(parse_number(" 4,5 ", 0.0, 10.0, 1), Ok(4.5));
    assert!(parse_number("11", 0.0, 10.0, 0).is_err());
    assert!(parse_number("1e3", 0.0, 1e6, 0).is_err());
    assert!(parse_number("NaN", 0.0, 10.0, 0).is_err());
}

#[test]
fn a_binding_is_on_the_controls_page_only() {
    assert!(!checks(Kind::Binding));
    let mut m = menu(vec![row("horn", Kind::Binding)]);
    m.pages[0].id = super::CONTROLS_PAGE.into();
    assert!(m.check().is_ok());
    let r = &m.pages[0].rows[0];
    assert!(r.focusable() && !r.steps() && r.cells() == 1 && !r.hears_input());
    assert!(m.set(super::CONTROLS_PAGE, "horn", Value::Text("M".into())).unwrap_err().why.contains("no value"));
}
