use std::collections::HashMap;
use std::sync::Arc;

use ssx_formats::gfx::text::EditText;
use ssx_formats::gfx::types::Rect;
use ssx_gfx::testkit::{at, empty_lib, place};

use super::*;
use crate::avm1::Vm;
use crate::display::Player;
use crate::game::hud::with_hud;
use crate::geom::RectF;
use crate::library::{Character, FrameDef, FrameTag, MovieDef, TimelineDef};

const FIELD: u16 = 1;
const TITLE_CLIP: u16 = 2;
const PICTURE: u16 = 3;
const TIMER: u16 = 4;

fn timeline(id: u16, tags: Vec<FrameTag>) -> TimelineDef {
    TimelineDef { movie: 0, id, frames: vec![FrameDef { tags, ..Default::default() }] }
}

fn timer() -> MovieDef {
    let field = EditText {
        id: FIELD,
        bounds: Rect { x_min: 0, x_max: 1_440, y_min: 0, y_max: 480 },
        flags1: 0x80 | EditText::READ_ONLY,
        flags2: 0,
        font_id: None,
        font_class: None,
        font_height: Some(400),
        color: None,
        max_length: None,
        layout: None,
        variable_name: String::new(),
        initial_text: Some("Event Timer".into()),
    };
    let sprite = |id, tags| (id, Character::Sprite(Arc::new(timeline(id, tags))));
    let chars = HashMap::from([
        (FIELD, Character::EditText(Arc::new(field))),
        sprite(TITLE_CLIP, vec![place(at(1, FIELD, "txtLabel", 0, 0, 1.0))]),
        sprite(PICTURE, Vec::new()),
        sprite(
            TIMER,
            vec![place(at(1, TITLE_CLIP, "mcTitle", 40, 5, 1.0)), place(at(2, PICTURE, "mcSponsor", 80, 72, 1.0))],
        ),
    ]);
    MovieDef {
        path: "timer.gfx".into(),
        dir: String::new(),
        version: 8,
        frame_rate: 30.0,
        stage: RectF::new(0.0, 0.0, 25600.0, 14400.0),
        background: None,
        swf_name: "Timer".into(),
        root: Arc::new(timeline(0, vec![place(at(1, TIMER, "mcTimerContainer", 967, 52, 1.0))])),
        chars,
        exports: HashMap::new(),
        imports: HashMap::new(),
        scaling_grids: HashMap::new(),
    }
}

const AT: &str = "_level0.mcTimerContainer";

fn hud(cx: &mut Ctx) -> HudProvider {
    let mut hud = HudProvider::default();
    let parts = [CONTAINER, TITLE].into_iter().zip(["", ".mcTitle.txtLabel"]);
    let clips: Vec<(&str, Clip)> =
        parts.map(|(name, at)| (name, Clip::resolve(cx, &format!("{AT}{at}")).expect("placed"))).collect();
    with_hud(&[], |_, env| {
        for (name, clip) in clips {
            assert!(hud.bind(cx, env, name, clip), "{name}");
        }
    });
    hud
}

fn seen(cx: &mut Ctx, path: &str) -> Option<(String, f64, f64)> {
    let mut clip = Clip::resolve(cx, &format!("{AT}.{CLIP}"))?;
    let mut field = Clip::resolve(cx, path)?;
    let at = (clip.get_number(cx, "_x") + field.get_number(cx, "_x"), clip.get_number(cx, "_y"));
    clip.visible(cx).then(|| (field.text(cx), at.0, at.1))
}

#[test]
fn the_number_stands_under_the_timer_s_title_with_its_picture_and_without() {
    let mut lib = empty_lib();
    let movie = lib.insert_movie(timer());
    let (mut vm, mut player) = (Vm::new(), Player::new());
    vm.load_level(&mut lib, &mut player, movie, 0);
    let mut cx = vm.ctx(&mut lib, &mut player);
    let mut hud = hud(&mut cx);
    let mut line = Line::default();
    let field = format!("{AT}.{CLIP}.txtLabel");
    line.draw(&mut cx, &mut hud, None);
    assert_eq!(seen(&mut cx, &field), None, "nothing is made before there is a number");
    line.draw(&mut cx, &mut hud, Some("Other Riders Here: 2"));
    let place = (40.0 + 72.0 - WIDTH, 5.0 + UNDER);
    let (text, x, y) = seen(&mut cx, &field).expect("the line");
    assert_eq!((text.as_str(), (x, y)), ("Other Riders Here: 2", place));
    let mut picture = Clip::resolve(&mut cx, &format!("{AT}.mcSponsor")).expect("the picture");
    for shown in [true, false] {
        picture.set_visible(&mut cx, shown);
        line.draw(&mut cx, &mut hud, Some("Other Riders Here: 3"));
        let (text, x, y) = seen(&mut cx, &field).expect("the line");
        assert_eq!((text.as_str(), (x, y)), ("Other Riders Here: 3", place));
    }
    let mut title = Clip::resolve(&mut cx, &format!("{AT}.mcTitle.txtLabel")).expect("the title");
    assert_eq!((title.text(&mut cx).as_str(), title.visible(&mut cx)), ("Event Timer", true));
    line.draw(&mut cx, &mut hud, None);
    assert_eq!(seen(&mut cx, &field), None);
    vm.load_level(&mut lib, &mut player, movie, 0);
    let mut cx = vm.ctx(&mut lib, &mut player);
    let mut hud = self::hud(&mut cx);
    assert_eq!(seen(&mut cx, &field), None);
    line.draw(&mut cx, &mut hud, Some("Other Riders Here: 3"));
    assert_eq!(seen(&mut cx, &field).map(|s| s.0).as_deref(), Some("Other Riders Here: 3"));
}
