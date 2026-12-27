use ssx_assets::career::CareerDb;
use ssx_physics::executable::Executable;

use super::{OPTIONS, RECOMMENDATION, action, activate, build, deactivate, items};
use crate::avm1::value::Value;
use crate::game::fe::recommend::{self, Candidate, kind};
use crate::game::fe::{FeEnv, FrontEnd, progression, screens};
use crate::game::liveevents::cache::EventCache;
use crate::game::loc::{Language, Localization};
use crate::game::ridernet::NoRiderNet;
use crate::game::values::UiValues;

const OLD_DROP: u32 = 0x0062_0001;
const SHOWN: u16 = 0xC6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Buffer {
    Fresh,
    HeldLive,
    Swept,
}

struct Menu {
    fe: FrontEnd,
    values: UiValues,
    loc: Localization,
    cache: EventCache,
    nav: Vec<String>,
    old: Option<u32>,
}

impl Menu {
    fn with_env<R>(&mut self, f: impl FnOnce(&mut FrontEnd, &mut FeEnv) -> R) -> R {
        let mut ridernet = NoRiderNet::default();
        let geocache = crate::game::geocache::GeoCache::new(0);
        let mut env = FeEnv {
            values: &mut self.values,
            loc: &mut self.loc,
            nav_events: &mut self.nav,
            nav_idle: true,
            ridernet: &mut ridernet,
            live_events: (&mut self.cache, 0),
            geocache: &geocache,
        };
        f(&mut self.fe, &mut env)
    }

    fn act(&mut self, name: &str) {
        self.with_env(|fe, env| action(fe, env, name));
    }

    fn noted(&self, from: usize, text: &str) -> bool {
        self.fe.log[from..].iter().any(|l| l.contains(text))
    }
}

fn menu(buffer: Buffer) -> Menu {
    let mut m = Menu {
        fe: FrontEnd::without_data(CareerDb::default()),
        values: UiValues::new(),
        loc: Localization::empty(Language::English),
        cache: EventCache::default(),
        nav: Vec::new(),
        old: None,
    };
    m.values.set_int(OPTIONS, 0x19);
    if buffer != Buffer::Fresh {
        let c = Candidate::new(kind::FIRST_TRACKS, 1.0, OLD_DROP);
        let c = m.fe.recommend.objects.make(c).expect("below the cap");
        m.fe.recommend.objects.hold(c.id);
        let card = recommend::fill(&m.fe, &m.values, &mut m.loc, 0, &c);
        assert_eq!(card.id, c.id);
        m.fe.recommend.list.reserve(recommend::COUNT);
        m.fe.recommend.list.push(card);
        m.old = Some(c.id);
    }
    if buffer == Buffer::Swept {
        deactivate(&mut m.fe);
        recommend::sweep(&mut m.fe);
    }
    m.with_env(activate);
    assert_eq!((m.fe.recommend.list.len(), m.fe.recommend.list.capacity()), (0, recommend::COUNT));
    m
}

fn word(m: &Menu) -> u32 {
    m.old.unwrap_or(0)
}

fn live(buffer: Buffer) -> bool {
    buffer == Buffer::HeldLive
}

const BUFFERS: [Buffer; 3] = [Buffer::Fresh, Buffer::HeldLive, Buffer::Swept];

#[test]
fn the_item_is_offered_with_no_suggestion() {
    for b in BUFFERS {
        let m = menu(b);
        assert!(items(&m.fe, &m.values).contains(&RECOMMENDATION), "{b:?}");
    }
}

fn status(m: &mut Menu) -> (f64, f64, bool) {
    let mut lib = crate::display::tests::empty_lib();
    let (mut vm, mut player) = (crate::avm1::Vm::new(), crate::display::Player::new());
    let mut cx = vm.ctx(&mut lib, &mut player);
    let o = build(&m.fe, &mut cx, &m.values, &mut m.loc, "dp_post_race_menu_status").expect("the object");
    let mut get = |k: &str| cx.get_member(&o, k).unwrap_or_default();
    let (n, i, panel) = (get("numRecommendations"), get("recommendationIndex"), get("recommendationPanel"));
    (cx.to_number(&n), cx.to_number(&i), matches!(panel, Value::Bool(true)))
}

#[test]
fn highlight_and_next_read_slot_zero_and_show_the_panel() {
    for b in BUFFERS {
        for event in ["A_MenuRecommendationHighlight", "A_MenuNextRecommendation"] {
            let mut m = menu(b);
            let from = m.fe.log.len();
            m.act(event);
            assert_eq!((m.fe.post_race.index, m.fe.post_race.selected), (0, word(&m)), "{b:?} {event}");
            assert_eq!(m.fe.post_race.panel, 1, "{b:?} {event}");
            assert_eq!(m.fe.publish.last().map(String::as_str), Some("dp_post_race_menu_status"), "{b:?} {event}");
            assert_eq!(status(&mut m), (0.0, 0.0, true), "{b:?} {event}");
            let message = format!("message 0x82549A5E {{{}}} — no candidate under the id", word(&m));
            assert_eq!(m.noted(from, &message), !live(b), "{b:?} {event}");
            let shown = (m.values.bool(SHOWN), m.fe.recommend.flow_drop);
            assert_eq!(shown, if live(b) { (true, OLD_DROP) } else { (false, 0) }, "{b:?} {event}");
        }
    }
}

#[test]
fn a_takes_the_word_the_highlight_read() {
    for b in BUFFERS {
        let mut m = menu(b);
        m.act("A_MenuRecommendationHighlight");
        m.act("A_GameRecommendation");
        assert!(m.fe.post_race.chosen, "{b:?}");
        assert_eq!(m.fe.recommend.chosen, Some(word(&m)), "{b:?}");
        assert_eq!(m.fe.screen, screens::id::QUIT_STAGE, "{b:?}");
        let objects = m.fe.recommend.objects.len();
        deactivate(&mut m.fe);
        assert_eq!(m.fe.recommend.objects.len(), objects, "{b:?}: no clear");
    }
}

#[test]
fn the_quit_return_accepts_no_candidate_after_the_levels_sweeps() {
    for b in BUFFERS {
        let mut m = menu(b);
        m.act("A_MenuRecommendationHighlight");
        m.act("A_GameRecommendation");
        deactivate(&mut m.fe);
        recommend::sweep(&mut m.fe);
        m.fe.recommend.flow_drop = 0;
        let from = m.fe.log.len();
        m.with_env(progression::quit_return);
        let message = format!("message 0xCC4A7421 {{{}, 1}} — no candidate under the id", word(&m));
        assert!(m.noted(from, &message), "{b:?}");
        assert_eq!((m.fe.recommend.chosen, m.fe.recommend.flow_drop), (None, 0), "{b:?}");
        assert!(m.fe.recommend.objects.is_empty(), "{b:?}");
    }
}

#[test]
fn the_accept_finds_an_unswept_candidate_under_a_stale_word() {
    let mut m = menu(Buffer::HeldLive);
    m.act("A_MenuRecommendationHighlight");
    m.act("A_GameRecommendation");
    deactivate(&mut m.fe);
    m.fe.recommend.flow_drop = 0;
    let from = m.fe.log.len();
    m.with_env(progression::quit_return);
    assert!(m.noted(from, &format!("message 0x8983A20F {{0xe, {OLD_DROP:#010x}}}")));
    assert_eq!(m.fe.recommend.flow_drop, OLD_DROP);
    recommend::sweep(&mut m.fe);
    assert!(m.fe.recommend.objects.is_empty());
}

const RIDDEN: u32 = 0xF808_BEF8;

fn quit_after_a(buffer: Buffer, sweep: bool) -> Menu {
    let mut m = menu(buffer);
    m.fe.current_drop = RIDDEN;
    m.act("A_MenuRecommendationHighlight");
    m.act("A_GameRecommendation");
    deactivate(&mut m.fe);
    if sweep {
        recommend::sweep(&mut m.fe);
    }
    m.fe.recommend.flow_drop = 0;
    m.with_env(progression::quit_return);
    m
}

#[test]
fn the_quit_return_with_no_candidate_opens_the_way_out() {
    for b in BUFFERS {
        let mut m = quit_after_a(b, true);
        assert_eq!(m.fe.screen, screens::id::QUIT_STAGE, "{b:?}");
        assert_eq!(m.fe.quit_back.open, Some((crate::game::fe::flow::DropScreen::Explore, RIDDEN)), "{b:?}");
        m.fe.ava.hub.on = true;
        m.nav.clear();
        m.with_env(crate::game::fe::quit_back::update);
        assert_eq!(m.nav, [crate::game::fe::quit_back::ENABLE], "{b:?}");
    }
}

#[test]
fn a_found_suggestion_opens_no_way_out() {
    let mut m = quit_after_a(Buffer::HeldLive, false);
    assert_eq!(m.fe.screen, screens::id::EXPLORE_DROP);
    assert_eq!(m.fe.recommend.flow_drop, OLD_DROP);
    assert_eq!(m.fe.quit_back.open, None);
    m.fe.ava.hub.on = true;
    m.nav.clear();
    m.with_env(crate::game::fe::quit_back::update);
    assert!(m.nav.is_empty(), "{:?}", m.nav);
}

#[test]
fn b_or_back_on_the_quit_s_loading_screen_leaves_the_dead_end() {
    use crate::game::input::{Button, SCRIPT_DEVICE};
    for button in [Button::DigitalTwo, Button::Select] {
        let m = quit_after_a(Buffer::Fresh, true);
        let mut ui = crate::game::GameUi::for_tests(crate::game::nav::Nav::default());
        ui.values = m.values;
        ui.fe = Some(m.fe);
        let mut lib = crate::display::tests::empty_lib();
        let (mut vm, mut player) = (crate::avm1::Vm::new(), crate::display::Player::new());
        for _ in 0..10 {
            ui.update(&mut vm, &mut lib, &mut player, 1.0 / 30.0);
        }
        let fe = ui.fe.as_ref().expect("the front end");
        assert_eq!(fe.screen, screens::id::QUIT_STAGE, "{button:?}: the dead end holds without a press");
        assert!(ui.press(SCRIPT_DEVICE, button));
        for _ in 0..10 {
            ui.update(&mut vm, &mut lib, &mut player, 1.0 / 30.0);
        }
        let fe = ui.fe.as_ref().expect("the front end");
        assert_eq!(fe.screen, screens::id::EXPLORE_DROP, "{button:?}: {:?}", fe.log);
        let to_screen = "GoToScreen(0xe) → go_to_exploredrop";
        assert!(fe.log.iter().any(|l| l.ends_with(to_screen)), "{button:?}: {:?}", fe.log);
    }
}

#[test]
fn a_head_to_head_event_offers_play_again() {
    let restart = |executable: Executable, mode: i64, h2h: bool| {
        let mut fe = FrontEnd::without_data(CareerDb::default());
        (fe.executable, fe.game_mode) = (executable, mode);
        let mut v = UiValues::new();
        v.set_int(OPTIONS, 1);
        v.set_int(crate::game::fe::pause::LIVEEVENT_REMAINING_MS, 60_000);
        v.set_bool(crate::game::liveevents::ui::IS_HEAD_TO_HEAD_EVENT, h2h);
        let items = items(&fe, &v);
        let r: Vec<_> = items.iter().filter(|i| i.advance == "A_GameRestartStage").collect();
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].highlight, r[0].icon), ("A_TrackDropHighlighted", 2));
        r[0].key
    };
    assert_eq!(restart(Executable::TITLE_UPDATE_3_02, 3, true), "TXT_LE_RESULTS_PLAYAGAIN");
    assert_eq!(restart(Executable::TITLE_UPDATE_3_02, 3, false), "TXT_LE_RESULTS_RESTART");
    assert_eq!(restart(Executable::TITLE_UPDATE_3_02, 1, true), "TXT_LE_RESULTS_RESTART", "not game mode 3");
    assert_eq!(restart(Executable::DISC, 3, true), "TXT_LE_RESULTS_RESTART", "the disc's has no such test");
}
