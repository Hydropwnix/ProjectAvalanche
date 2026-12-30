use ssx_assets::career::CareerDb;

use super::{DISABLE, DropScreen, ENABLE, QuitBack, back, listens, open, update};
use crate::game::fe::screens::id;
use crate::game::fe::{FeEnv, FrontEnd};
use crate::game::liveevents::cache::EventCache;
use crate::game::loc::{Language, Localization};
use crate::game::ridernet::NoRiderNet;
use crate::game::values::UiValues;

const RIDDEN: u32 = 0xF808_BEF8;
const BACK_SOUND: i32 = 6;

struct Harness {
    fe: FrontEnd,
    values: UiValues,
    loc: Localization,
    cache: EventCache,
    nav: Vec<String>,
}

impl Harness {
    fn new(mode: i64, layer: bool) -> Self {
        let mut fe = FrontEnd::without_data(CareerDb::default());
        fe.screen = id::QUIT_STAGE;
        fe.game_mode = mode;
        fe.current_drop = RIDDEN;
        fe.ava.hub.on = layer;
        let (values, loc) = (UiValues::new(), Localization::empty(Language::English));
        Harness { fe, values, loc, cache: EventCache::default(), nav: Vec::new() }
    }

    fn run<R>(&mut self, f: impl FnOnce(&mut FrontEnd, &mut FeEnv) -> R) -> R {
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

    fn events(&mut self) -> Vec<String> {
        std::mem::take(&mut self.nav)
    }
}

#[test]
fn b_goes_to_the_explore_drop_screen_of_the_ridden_drop() {
    let mut h = Harness::new(0, false);
    open(&mut h.fe, RIDDEN);
    assert_eq!(h.fe.quit_back.open, Some((DropScreen::Explore, RIDDEN)));
    assert!(listens(&h.fe));
    h.run(back);
    assert_eq!(h.events(), ["go_to_exploredrop"]);
    assert_eq!((h.fe.screen, h.fe.menu_selection, h.fe.game_mode), (id::EXPLORE_DROP, 0, 0));
    assert_eq!(h.fe.ui_sounds, [BACK_SOUND]);
    assert_eq!(h.fe.quit_back, QuitBack::default());
    let message = format!("B → message 0x8983A20F {{0xe, {RIDDEN:#010x}}}");
    assert!(h.fe.log.iter().any(|l| l.contains(&message)), "{:?}", h.fe.log);
    h.run(back);
    assert!(h.events().is_empty());
}

#[test]
fn a_global_event_s_ride_goes_back_to_the_global_events_drop_screen() {
    let mut h = Harness::new(3, false);
    open(&mut h.fe, RIDDEN);
    assert_eq!(h.fe.quit_back.open, Some((DropScreen::GlobalEvents, RIDDEN)));
    h.run(back);
    assert_eq!(h.events(), ["go_to_globaldrop"]);
    assert_eq!((h.fe.screen, h.fe.menu_selection, h.fe.game_mode), (id::GLOBAL_DROP, 2, 3));
}

#[test]
fn the_prompt_follows_the_way_out_with_the_port_s_layer() {
    let mut h = Harness::new(0, true);
    h.run(update);
    assert!(h.events().is_empty(), "no prompt before the way out opens");
    open(&mut h.fe, RIDDEN);
    h.run(update);
    assert_eq!(h.events(), [ENABLE]);
    h.run(update);
    assert!(h.events().is_empty(), "once");
    h.fe.popups.stack.push("globalevent_quitstage_disconnect".into());
    h.run(update);
    assert_eq!(h.events(), [DISABLE]);
    h.run(back);
    assert!(h.events().is_empty(), "B under a popup is the popup's");
    assert_eq!(h.fe.screen, id::QUIT_STAGE);
    h.fe.popups.stack.clear();
    h.run(update);
    assert_eq!(h.events(), [ENABLE]);
    h.run(back);
    assert_eq!(h.events(), [DISABLE, "go_to_exploredrop"]);
    h.run(update);
    assert!(h.events().is_empty());
}

#[test]
fn the_classic_front_end_has_the_way_out_without_its_prompt() {
    let mut h = Harness::new(0, false);
    open(&mut h.fe, RIDDEN);
    h.run(update);
    assert!(h.events().is_empty());
    assert!(!h.fe.quit_back.shown);
    h.run(back);
    assert_eq!(h.events(), ["go_to_exploredrop"]);
}

#[test]
fn leaving_the_loading_screen_another_way_closes_the_way_out() {
    let mut h = Harness::new(0, true);
    open(&mut h.fe, RIDDEN);
    h.run(update);
    assert_eq!(h.events(), [ENABLE]);
    h.run(|fe, env| fe.go_to_screen(env, id::MAIN_MENU));
    assert_eq!(h.events(), ["go_to_menu"]);
    assert_eq!(h.fe.quit_back.open, None);
    h.run(update);
    assert_eq!(h.events(), [DISABLE]);
    h.run(back);
    assert!(h.events().is_empty());
    assert_eq!(h.fe.screen, id::MAIN_MENU);
}

#[test]
fn a_quit_that_names_a_screen_has_no_way_out() {
    let mut h = Harness::new(0, true);
    assert!(!listens(&h.fe));
    h.run(update);
    h.run(back);
    assert!(h.events().is_empty());
    assert_eq!((h.fe.screen, h.fe.ui_sounds.len()), (id::QUIT_STAGE, 0));
}
