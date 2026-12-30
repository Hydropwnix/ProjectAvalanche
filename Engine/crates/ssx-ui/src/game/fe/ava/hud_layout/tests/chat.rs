use super::*;
use crate::display::{InstanceId, Player};
use crate::game::fe::ava::session::chat::{self, OverRide};

const LINES: RectF = RectF { x0: 96.0, y0: 274.0, x1: 459.0, y1: 504.0 };
const ROOM: RectF = RectF { x0: 96.0, y0: 206.0, x1: 459.0, y1: 510.0 };
const CLOSED: OverRide = OverRide { lines: LINES, panel: None };
const OPEN: OverRide = OverRide { lines: LINES, panel: Some(ROOM) };

fn drawn(player: &Player, id: InstanceId, r: RectF) -> RectF {
    let world = player.world_matrix(id);
    let m = player.hud_placements.get(&id).map_or(world, |p| p.matrix().mul(&world));
    let b = RectF::new(r.x0 * 20.0, r.y0 * 20.0, r.x1 * 20.0, r.y1 * 20.0).transform(&m);
    RectF::new(b.x0 / 20.0, b.y0 / 20.0, b.x1 / 20.0, b.y1 / 20.0)
}

fn within(r: &RectF, v: &RectF) -> bool {
    r.x0 >= v.x0 - 0.5 && r.y0 >= v.y0 - 0.5 && r.x1 <= v.x1 + 0.5 && r.y1 <= v.y1 + 0.5
}

#[test]
fn closed_and_open_it_stays_on_the_screen_and_only_its_lines_fade() {
    for window in [(960, 720), (1152, 720), (1280, 720), (1720, 720), (2560, 720)] {
        for size in [50, 100, 150, 200] {
            for (x, y) in [(0.0, 0.0), (4096.0, -4096.0), (-4096.0, 4096.0), (300.0, -200.0), (0.0, 216.0)] {
                let at = format!("{window:?}, {size} %, {x}, {y}");
                let (mut lib, mut vm, mut player) =
                    (ssx_gfx::testkit::empty_lib(), crate::avm1::Vm::new(), Player::new());
                let movie = shape_movie(&mut lib, "views/ava_chat.swf", (363, 230), (96, 274));
                vm.load_level(&mut lib, &mut player, movie, 0);
                let id = player.levels[&0];
                let mut ui = crate::game::GameUi::for_tests(crate::game::nav::Nav::default());
                ui.set_window_ratio(window.0, window.1);
                let mut fe = FrontEnd::without_data(ssx_assets::career::CareerDb::default());
                (fe.ava.hud.loaded, fe.ava.hud.open) = (true, true);
                let p = Placement { x, y, size, opacity: 40, rest: None };
                fe.ava.hud.draft.set(layout::CHAT, p);
                ui.fe = Some(fe);
                let mut cx = vm.ctx(&mut lib, &mut player);
                for _ in 0..12 {
                    ui.place_hud(&mut cx);
                    ui.place_chat_at(&mut cx, Some((id, CLOSED)));
                }
                let visible = layout::visible(f64::from(window.0) / f64::from(window.1));
                let hud = &mut ui.fe.as_mut().expect("a front end").ava.hud;
                let part = *hud.part(layout::element(layout::CHAT).expect("a part")).expect("its box");
                let b = drawn(cx.player, id, LINES);
                assert!(within(&b, &visible), "{at}: the lines at {b:?}");
                assert!(within(&b, &part.drawn) && within(&part.drawn, &b), "{at}: {b:?}, its box {:?}", part.drawn);

                hud.open = false;
                hud.saved.set(layout::CHAT, Placement { rest: Some(part.rest), ..p });
                ui.place_hud(&mut cx);
                ui.place_chat_at(&mut cx, Some((id, CLOSED)));
                assert_eq!(drawn(cx.player, id, LINES), b, "{at}: closed in the ride");
                assert_eq!(cx.player.hud_placements[&id].alpha, 0.4, "{at}");
                ui.place_hud(&mut cx);
                ui.place_chat_at(&mut cx, Some((id, OPEN)));
                let open = drawn(cx.player, id, ROOM);
                assert!(within(&open, &visible), "{at}: open at {open:?}");
                assert_eq!(cx.player.hud_placements[&id].alpha, 1.0, "{at}: the open chat is not faded");
                let large = RectF { y0: 230.0, ..LINES };
                for rest in [Some(part.rest), None] {
                    let hud = &mut ui.fe.as_mut().expect("a front end").ava.hud;
                    hud.saved.set(layout::CHAT, Placement { rest, ..p });
                    ui.place_hud(&mut cx);
                    ui.place_chat_at(&mut cx, Some((id, OverRide { lines: large, panel: None })));
                    let b = drawn(cx.player, id, large);
                    assert!(within(&b, &visible), "{at}: larger lines at {b:?}, box {rest:?}");
                }
                ui.place_hud(&mut cx);
                ui.place_chat_at(&mut cx, None);
                assert!(cx.player.hud_placements.is_empty(), "{at}");
            }
        }
    }
}

#[test]
fn it_shows_its_example_on_the_screen_and_does_not_open_there() {
    for online in [false, true] {
        let mut s = Screen::new();
        s.fe.ava.social.on = online;
        (s.fe.ava.session.chat.up, s.fe.ava.session.chat.active) = (online, true);
        s.call(chat::update);
        assert_eq!(s.fe.ava.session.chat.rows_shown(), 0, "online {online}");
        s.call(super::super::open);
        s.call(chat::update);
        assert_eq!(s.fe.ava.session.chat.rows_shown(), chat::IDLE_ROWS, "online {online}");
        assert!(s.fe.ava.session.chat.over_ride().is_some_and(|o| o.panel.is_none()));
        assert!(!s.call(|fe, env| chat::open_text(fe, env, true)) && !s.call(chat::open_quick), "online {online}");
        assert!(!s.fe.ava.session.chat.asked);
        s.act("A_AvaHudBack", 0.0);
        assert!(!s.fe.ava.hud.open);
        chat::deactivate(&mut s.fe);
        chat::activate(&mut s.fe);
        s.call(chat::update);
        assert_eq!(s.fe.ava.session.chat.rows_shown(), 0, "online {online}: the example is gone");
        assert_eq!(s.call(|fe, env| chat::open_text(fe, env, true)), online);
    }
}
