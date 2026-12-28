use ssx_assets::career::profile::DropState;

use super::*;
use crate::game::fe::flow;
use crate::game::fe::screens::id;
use crate::game::loc::Language;
use crate::game::signin::reconnect;
use crate::game::signin::status::{ONLINE_ENABLED, ONLINE_STATUS};

struct Menus {
    fe: FrontEnd,
    values: UiValues,
    loc: Localization,
    nav: Vec<String>,
}

impl Menus {
    fn new(tutorial_done: bool, layer: bool) -> Self {
        let mut fe = FrontEnd::without_data(ssx_assets::career::CareerDb::default());
        fe.ava.hub.on = layer;
        if tutorial_done {
            fe.profile.drop_states.insert(menu::GROUND_TUTORIAL, DropState::Completed);
        }
        let mut loc = Localization::empty(Language::English);
        for (key, text) in crate::game::port::builtin_strings().expect("the port's strings") {
            loc.add_port_string(&key, &text).expect("a port string");
        }
        Menus { fe, values: UiValues::new(), loc, nav: Vec::new() }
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

    fn hub(&mut self) -> Vec<(String, &'static str, bool, bool)> {
        self.call(activate);
        self.fe.ava.hub.items.iter().map(|it| (it.item.clone(), it.advance, it.enabled, it.focusable)).collect()
    }

    fn last_nav(&self) -> Option<&str> {
        self.nav.last().map(String::as_str)
    }
}

#[test]
fn the_menu_lists_eight_items_with_the_main_menus_two_rows() {
    let net = cfg!(feature = "net");
    let expect = |live: bool, lock: bool| -> Vec<(String, &'static str, bool, bool)> {
        let row = |name: &str, action, enabled, focusable| (name.to_string(), action, enabled, focusable);
        vec![
            row("SINGLEPLAYER", "A_AvaSingleplayer", !lock, !lock),
            row("TXT_M_GLOBE_LIVE_EVENTS", GLOBAL_EVENTS, live && !lock, live && !lock),
            row("RIDERNET", RIDER_NET, !lock, true),
            row("SERVER BROWSER", "A_AvaMultiplayer", net, net),
            row("MAPS", "A_AvaMaps", true, true),
            row("OPTIONS", "A_AvaOptions", true, true),
            row("CREDITS", "A_AvaCredits", true, true),
            row("EXIT", "A_AvaExit", true, true),
        ]
    };
    assert_eq!(Menus::new(false, true).hub(), expect(false, false), "before the ground tutorial");
    assert_eq!(Menus::new(true, true).hub(), expect(true, false), "after it");
    let mut m = Menus::new(true, true);
    m.values.set_bool(0x1B4, true);
    assert_eq!(m.hub(), expect(true, true), "NAVIGATE_LockInputForMainMenu set");
    assert!(m.fe.ava.hub.items.iter().all(|it| it.desc.is_empty() && !it.rider_net && it.back.is_empty()));
    assert_eq!(m.loc.text("TXT_AVA_BROWSER_TITLE"), "SERVER BROWSER");
}

#[test]
fn hidden_entries_stay_hidden_and_singleplayer_never_opens_an_empty_menu() {
    let hide = |done: bool, entries: &[&'static str]| {
        let mut m = Menus::new(done, true);
        m.fe.hidden.insert("main", entries.iter().copied().collect());
        m.hub()
    };
    let actions = |items: &[(String, &'static str, bool, bool)]| items.iter().map(|i| i.1).collect::<Vec<_>>();
    let rest = ["A_AvaMultiplayer", "A_AvaMaps", "A_AvaOptions", "A_AvaCredits", "A_AvaExit"];
    let h = hide(true, &["global_events", "ridernet"]);
    assert_eq!(actions(&h), [&["A_AvaSingleplayer"][..], &rest[..]].concat());
    let h = hide(true, &["ridernet"]);
    assert_eq!(actions(&h)[..2], ["A_AvaSingleplayer", GLOBAL_EVENTS]);
    let singleplayer = |done, entries: &[&'static str]| hide(done, entries)[0].2;
    assert!(singleplayer(false, &["explore"]), "World Tour is always open");
    assert!(singleplayer(true, &["world_tour"]), "Explore is open");
    assert!(!singleplayer(false, &["world_tour"]), "Explore locked");
    assert!(!singleplayer(true, &["world_tour", "explore"]), "nothing listed");
}

#[test]
fn the_main_menu_lists_world_tour_and_explore_with_the_layer() {
    let mut m = Menus::new(true, true);
    m.call(menu::activate);
    let rows: Vec<_> = m.fe.menu.items.iter().map(|it| (it.advance, it.enabled, it.back)).collect();
    assert_eq!(rows, [("A_MenuCampaign", true, MAIN_MENU_BACK), ("A_MenuExplore", true, MAIN_MENU_BACK)]);
    assert_eq!(m.fe.menu.index, 0, "the first open mode");
    let mut m = Menus::new(true, false);
    m.call(menu::activate);
    let rows: Vec<_> = m.fe.menu.items.iter().map(|it| it.advance).collect();
    assert_eq!(rows, ["A_MenuCampaign", "A_MenuExplore", "A_MenuLiveEvents", "A_MenuRiderNet"]);
    assert!(m.fe.menu.items[3].rider_net);
}

#[test]
fn the_two_items_run_the_main_menus_actions() {
    let pick = |done: bool, enabled: bool, status: i32, action: &str| {
        let mut m = Menus::new(done, true);
        m.hub();
        m.values.set_bool(ONLINE_ENABLED, enabled);
        m.values.set_int(ONLINE_STATUS, status);
        m.nav.clear();
        m.call(|fe, env| super::action(fe, env, action, 0.0));
        m
    };
    let m = pick(true, true, 2, GLOBAL_EVENTS);
    assert_eq!((m.last_nav(), m.fe.screen, m.fe.game_mode), (Some("go_to_global_wall_menu"), id::GLOBAL_WALL_MENU, 3));
    assert_eq!(m.fe.ava.hub.last, Some(GLOBAL_EVENTS));
    let m = pick(true, true, 1, GLOBAL_EVENTS);
    assert_eq!((m.last_nav(), m.values.int(reconnect::RECONNECTING_MODE)), (Some("go_to_fereconnect"), 3));
    let m = pick(true, false, 0, GLOBAL_EVENTS);
    assert_eq!(m.last_nav(), Some("fe_online_user_required_gate"));
    let m = pick(false, true, 2, GLOBAL_EVENTS);
    assert_eq!((m.last_nav(), m.fe.game_mode), (None, -1), "locked before the ground tutorial");
    let m = pick(false, false, 0, RIDER_NET);
    assert_eq!((m.last_nav(), m.fe.ava.hub.last), (Some("open_activity_feed"), Some(RIDER_NET)));
}

#[test]
fn every_way_back_from_the_global_events_opens_the_menu() {
    let previous = |layer: bool, mode: i64, screen: u32, args: &[&str]| {
        let mut m = Menus::new(true, layer);
        (m.fe.game_mode, m.fe.screen) = (mode, screen);
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        m.call(|fe, env| flow::evaluate_previous(fe, env, &args));
        (m.last_nav().map(str::to_string), m.fe.screen)
    };
    let hub = (Some(OPEN.to_string()), id::MAIN_MENU);
    let menu = (Some("go_to_menu".to_string()), id::MAIN_MENU);
    assert_eq!(previous(true, 3, id::GLOBAL_WALL_MENU, &["go_to_menu"]), hub, "B on the Global Events' wall");
    assert_eq!(previous(true, 0, id::EXPLORE_WALL_MENU, &["go_to_menu"]), menu, "B on Explore's wall");
    assert_eq!(previous(true, 1, id::CAMPAIGN_RANGE, &["go_to_menu"]), menu, "B on the World Tour's range");
    assert_eq!(previous(false, 3, id::GLOBAL_WALL_MENU, &["go_to_menu"]), menu, "without the layer");
    let gameplay = ["go_to_menu", "go_to_equipment", "go_to_exploredrop", "go_to_globaldrop", "go_to_quicktrack"];
    assert_eq!(previous(true, 3, id::LOADING, &gameplay), hub, "Gameplay's previous at index 0");
    let drop = (Some("go_to_globaldrop".to_string()), id::GLOBAL_DROP);
    assert_eq!(previous(true, 3, id::QUIT_STAGE, &gameplay), drop, "a quit returns to the drop screen");
    let bypass = |layer: bool, mode: i64| {
        let mut m = Menus::new(true, layer);
        m.fe.game_mode = mode;
        m.values.set_int(0x232, id::MAIN_MENU as i32);
        m.call(crate::game::fe::wallmenu::activate);
        (m.last_nav().map(str::to_string), m.fe.screen)
    };
    assert_eq!(bypass(true, 3), hub, "the Global Events' range, the wall bypassed");
    assert_eq!(bypass(false, 3), menu, "without the layer");
    assert_eq!(bypass(true, 0), menu, "Explore's range");
    let cancel = |layer: bool, mode: i32| {
        let mut m = Menus::new(true, layer);
        m.values.set_int(reconnect::RECONNECTING_MODE, mode);
        assert!(m.call(|fe, env| reconnect::nav_action(fe, env, reconnect::DO_RECONNECT_CANCEL)));
        (m.last_nav().map(str::to_string), m.fe.screen)
    };
    assert_eq!(cancel(true, 3), hub, "the Global Events' reconnect cancelled");
    assert_eq!(cancel(false, 3), menu, "without the layer");
    assert_eq!(cancel(true, 0), menu, "the main menu's own reconnect (its X)");
    assert_eq!(cancel(true, 2), (Some("go_to_explorerange".to_string()), id::EXPLORE_RANGE), "Explore's");
}

#[test]
fn the_data_definition_declares_every_items_action() {
    let files = crate::game::port::files::PortFiles;
    let path = format!("{}viewmodels/datadefinitions/avahub.dd", crate::game::port::files::ROOT);
    let dd: serde_json::Value = serde_json::from_str(&crate::game::port::read_text(&files, &path).unwrap()).unwrap();
    let declared: Vec<&str> =
        dd["actions"].as_array().unwrap().iter().filter_map(|a| a["actionname"].as_str()).collect();
    let mut m = Menus::new(true, true);
    m.hub();
    for it in &m.fe.ava.hub.items {
        assert!(declared.contains(&it.advance) && declared.contains(&it.highlight), "{}", it.advance);
    }
}

#[test]
fn the_tutorial_stat_comes_on_the_menu_without_singleplayer() {
    let files = crate::game::port::files::PortFiles;
    let path = format!("{}viewmodels/avahub.vm", crate::game::port::files::ROOT);
    let vm: serde_json::Value = serde_json::from_str(&crate::game::port::read_text(&files, &path).unwrap()).unwrap();
    let providers: Vec<&str> = vm["dataproviders"].as_array().unwrap().iter().filter_map(|p| p.as_str()).collect();
    assert!(providers.contains(&"avahub") && providers.contains(&"globe"), "{providers:?}");

    let stat = |m: &Menus| m.fe.profile.persistent_stat("TutorialComplete");
    let tutorial =
        crate::game::liveevents::drops::record(menu::GROUND_TUTORIAL, 9, ssx_assets::career::DropType::Campaign, 3, 0);
    let mut m = Menus::new(true, true);
    m.fe.career = ssx_assets::career::CareerDb { events: vec![tutorial], ..Default::default() };
    m.fe.profile.stats.writeable = true;
    m.hub();
    assert_eq!(stat(&m), 0, "the menu's activation adds nothing");
    for _ in 0..3 {
        m.call(crate::game::fe::globe::provider_update);
    }
    assert_eq!(stat(&m), 1, "the globe provider's update on the menu");
    m.hub();
    m.call(crate::game::fe::globe::provider_update);
    assert_eq!(stat(&m), 1, "back on the menu: nothing more");
    m.call(menu::activate);
    assert_eq!(stat(&m), 2, "the main menu's activation adds 1 at each visit");
}
