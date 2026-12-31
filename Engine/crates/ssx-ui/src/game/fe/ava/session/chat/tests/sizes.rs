//! The rows at every text size of the setting, laid out in the chat's own view: a font without glyphs, whose characters
//! are half an em wide and whose lines are as high as the disc's font's, stands in for it.

use std::collections::HashMap;
use std::sync::Arc;

use super::*;
use crate::author::{BuildLayout, Layout};
use crate::avm1::Vm;
use crate::display::Player;
use crate::game::fe::ava::chat_settings::{Choice, TextSize};
use crate::game::port::feed;
use crate::geom::RectF;
use crate::library::{Character, FrameDef, Library, MovieDef, TimelineDef};
use ssx_formats::gfx::shape::Shape;
use ssx_formats::gfx::text::{Font, FontLayout};

/// Where the panel's lower fill starts in it (`ava_chat.json`, `mcFill`).
const FILL_Y: f64 = 14.0;
const VIEW: &str = include_str!("../../../../../../../../../assets/fe/views/ava_chat.json");

/// The ascent and descent of the disc's DIN Engschrift, of 1 024 units an em (`gfxfontlib.gfx`).
const METRICS: (i16, i16) = (959, 256);

/// A library with the view's font: its line's height (a `DefineFont3` has 20 units to each of the 1 024), one empty
/// glyph.
fn library(layout: &Layout) -> Library {
    let mut lib = ssx_gfx::testkit::empty_lib();
    let names = layout.symbols.iter().flat_map(|s| &s.children).filter_map(|c| match &c.kind {
        crate::author::ChildKind::Text(t) => Some(t.font.clone()),
        _ => None,
    });
    let names: std::collections::BTreeSet<_> = names.collect();
    assert!(!names.is_empty(), "a text");
    let font = |name| Font {
        version: 3,
        id: 1,
        flags: Font::WIDE_CODES,
        language: 0,
        name,
        glyphs: (b' '..=b'~').map(|_| Shape::default()).collect(),
        codes: (b' '..=b'~').map(u16::from).collect(),
        layout: Some(FontLayout {
            ascent: METRICS.0 * 20,
            descent: METRICS.1 * 20,
            leading: 0,
            advances: Vec::new(),
            bounds: Vec::new(),
            kerning: Vec::new(),
        }),
        unk_trailing_layout: None,
    };
    let id = lib.movies().len();
    lib.insert_movie(MovieDef {
        path: "gfxfontlib/na/gfxfontlib.gfx".into(),
        dir: String::new(),
        version: 8,
        frame_rate: 30.0,
        stage: RectF::new(0.0, 0.0, 100.0, 100.0),
        background: None,
        swf_name: "gfxfontlib".into(),
        root: Arc::new(TimelineDef { movie: id, id: 0, frames: vec![FrameDef::default()] }),
        chars: (1..).zip(names).map(|(i, name)| (i, Character::Font(Arc::new(font(name))))).collect(),
        exports: HashMap::new(),
        imports: HashMap::new(),
        scaling_grids: HashMap::new(),
    });
    lib.load_font_library("na").expect("the font library");
    let id = lib.movies().len();
    let sprite = TimelineDef { movie: id, id: 1, frames: vec![FrameDef::default()] };
    lib.insert_movie(MovieDef {
        path: "components/buttoncallout.gfx".into(),
        dir: "components/".into(),
        version: 8,
        frame_rate: 30.0,
        stage: RectF::new(0.0, 0.0, 100.0, 100.0),
        background: None,
        swf_name: "ButtonCallout".into(),
        root: Arc::new(TimelineDef { movie: id, id: 0, frames: vec![FrameDef::default()] }),
        chars: HashMap::from([(1, Character::Sprite(Arc::new(sprite)))]),
        exports: HashMap::from([("components.ButtonCallout".into(), 1)]),
        imports: HashMap::new(),
        scaling_grids: HashMap::new(),
    });
    lib
}

/// The rows of `shown` from the last one up as the view has them: (top, bottom, the text's height, its characters), and
/// the panel's (top, bottom) while it shows.
type Laid = (Vec<(f64, f64, f64, String)>, Option<(f64, f64)>);

/// The member at a dotted path.
fn at(cx: &mut Ctx, of: &Value, path: &str) -> Value {
    path.split('.').fold(of.clone(), |of, name| cx.get_member(&of, name).expect("a member"))
}

fn laid(shown: Shown) -> Laid {
    let layout = Layout::parse("ava_chat.json", VIEW).expect("the layout");
    let mut lib = library(&layout);
    let movie = layout.build(&mut lib, None).expect("the view's movie");
    let (mut vm, mut player) = (Vm::new(), Player::new());
    vm.load_level(&mut lib, &mut player, movie, 0);
    let root = player.levels[&0];
    let mut cx = vm.ctx(&mut lib, &mut player);
    let root = Value::Object(cx.object_for(root));
    let view = at(&mut cx, &root, "mView");
    let mut fe = FrontEnd::without_data(ssx_assets::career::CareerDb::default());
    fe.ava.session.chat.shown = shown;
    let mut loc = Localization::empty(crate::game::loc::Language::English);
    let value = build(&fe, &mut cx, &mut loc, DP).expect("the chat's data");
    feed::publish(&mut cx, &view, &layout.logic, &layout.logic.feeds[0].data, &value).expect("laid out");
    let get = |cx: &mut Ctx, path: &str, key: &str| {
        let clip = at(cx, &view, path);
        cx.get_member(&clip, key).unwrap_or_default()
    };
    let number = |cx: &mut Ctx, path: &str, key: &str| {
        let v = get(cx, path, key);
        cx.to_number(&v)
    };
    let mut rows = Vec::new();
    for row in layout.logic.feeds[0].rows.iter().rev() {
        let visible = get(&mut cx, row, "_visible");
        if !cx.to_bool(&visible) {
            continue;
        }
        let (text, strip) = (format!("{row}.txtLine"), format!("{row}.mcStrip"));
        let (y, high) = (number(&mut cx, row, "_y"), number(&mut cx, &strip, "_height"));
        let said = get(&mut cx, &text, "text");
        let said = cx.to_string(&said).expect("a string").to_string();
        rows.push((y, y + high, number(&mut cx, &text, "textHeight"), said));
    }
    let visible = get(&mut cx, "mcBox.mcPanel", "_visible");
    let panel = cx.to_bool(&visible).then(|| {
        let (y, fill) = (number(&mut cx, "mcBox.mcPanel", "_y"), number(&mut cx, "mcBox.mcPanel.mcFill", "_height"));
        (y, y + FILL_Y + fill)
    });
    (rows, panel)
}

fn sized(size: TextSize, shown: Shown) -> Shown {
    Shown { settings: ChatSettings { text_size: size, ..ChatSettings::default() }, ..shown }
}

/// A message over a ride has two lines at every size before it is cut, and never three.
#[test]
fn a_ride_s_message_has_two_lines_at_every_size() {
    for &(size, name, _) in TextSize::ALL {
        let points = f64::from(size.points());
        // (a line's height is whole twips, a text's whole pixels)
        let line = (f64::from(METRICS.0 + METRICS.1) / 1024.0 * points * 20.0).round() / 20.0;
        let high_of = |lines: f64| (lines * line).round();
        // (351 px less the gutters hold this many characters of half an em; the hanging indent takes one or two)
        let one = (347.0 / (points / 2.0)) as usize;
        for (chars, lines) in [(3, 1.0), (one + 4, 2.0), (one * 6, 2.0)] {
            let text: String = "abc ".chars().cycle().take(chars).collect();
            let row = Row { text, ..row(By::Notice, "") };
            let (rows, _) = laid(sized(size, Shown { rows: vec![row], ..Shown::default() }));
            let [(_, bottom, high, said)] = rows.as_slice() else { panic!("{name}: {rows:?}") };
            assert_eq!(*high, high_of(lines), "{name}, {chars} characters: {said:?}");
            assert_eq!(said.ends_with('\u{2026}'), chars > one * 2, "{name}: cut only where a third line would start");
            let foot = BOTTOM - (high_of(1.0) + ROW_GAP);
            assert!((bottom - foot).abs() < 0.1, "{name}: over the room of a line at the foot: {bottom}, {foot}");
        }
    }
}

/// The open chat's lines stand at the same place with the line being typed under them and without it, at every size: the
/// room kept for it is as high as it is. The panel ends under it either way.
#[test]
fn the_typed_line_s_room_is_its_own_height_at_every_size() {
    for &(size, name, _) in TextSize::ALL {
        let open = |foot: Foot| {
            let rows = vec![Row { text: "abc".into(), ..row(By::Notice, "") }];
            laid(sized(size, Shown { open: true, rows, foot, ..Shown::default() }))
        };
        let entry = Foot::Entry { channel: None, text: "a".into(), left: 200, empty: false, picks: false };
        let (with, without) = (open(entry), open(Foot::Nothing));
        assert_eq!((with.0.len(), without.0.len()), (2, 1), "{name}: {with:?} {without:?}");
        assert!((with.0[1].0 - without.0[0].0).abs() < 0.1, "{name}: {with:?} {without:?}");
        assert!((with.0[0].1 - 504.0).abs() < 0.1, "{name}: the typed line is at the foot: {with:?}");
        let (Some(a), Some(b)) = (with.1, without.1) else { panic!("{name}: a panel: {with:?} {without:?}") };
        assert!((a.0 - b.0).abs() < 0.1 && (a.1 - b.1).abs() < 0.1, "{name}: {a:?} {b:?}");
        assert!((a.1 - 510.0).abs() < 0.1, "{name}: six under the foot: {a:?}");
    }
}

/// The room the HUD layout keeps for the closed chat is the most the view draws of it, to three pixels: over every mix of four messages
/// of one and of two lines, with and without the session's banner, at every size.
#[test]
fn a_placed_chat_s_room_is_the_highest_the_rows_reach_at_every_size() {
    for &(size, name, _) in TextSize::ALL {
        for banner in ["", "Round 2"] {
            let mut highest = f64::INFINITY;
            for mix in 0..16u8 {
                let text = |k: u8| if mix & (1 << k) == 0 { "abc".to_string() } else { "abc ".repeat(40) };
                let rows = (0..4).map(|k| Row { text: text(k), ..row(By::Notice, "") }).collect();
                let shown =
                    Shown { rows, foot: Foot::Hint(PadKey::default()), banner: banner.into(), ..Shown::default() };
                let (rows, _) = laid(sized(size, shown));
                highest = rows.iter().map(|r| r.0).fold(highest, f64::min);
            }
            let room = sized(size, Shown { banner: banner.into(), ..Shown::default() }).lines();
            let over = highest - f64::from(room.y0);
            // (places are whole twentieths of a pixel)
            assert!((-0.1..3.0).contains(&over), "{name}, {banner:?}: {room:?}, drawn from {highest}");
        }
    }
}
