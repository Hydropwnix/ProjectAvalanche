use ssx_ridernet_proto::Endpoint;
use ssx_ridernet_proto::error::ErrorAnswer;
use ssx_ridernet_proto::event_links::FriendsOf;
use ssx_ridernet_proto::liveevents::Network;

use super::*;
use crate::game::fe::globe::live::RESERVED_DROP_COST;
use crate::game::fe::ridernet::event_join::tests::{DROP, EDDIE, Game, NOW, entry, event};
use crate::game::fe::savemgr;
use crate::game::liveevents::drops::Records;
use crate::game::liveevents::tests::event_data;

fn code() -> LinkCode {
    LinkCode::read("0123456789abcdef").expect("a code")
}

fn menus() -> Game {
    let mut g = Game::new();
    g.fe.friend_screen.active = false;
    g.fe.event_join.page = Page::None;
    g.fe.event_entry.place = Some(Ok(Place::Menu));
    g
}

fn step(g: &mut Game) {
    g.call(|fe, env| frame(fe, env, 0.1));
}

fn answers(g: &mut Game, ends_at: u32) {
    answers_on(g, DROP, ends_at);
}

fn answers_on(g: &mut Game, drop: u32, ends_at: u32) {
    g.net.net.answer::<Open>(&Opened::Event(event_data(7, drop, ends_at)), 0).expect("an answer");
}

fn raised(g: &mut Game) -> Option<(String, String)> {
    let popup = g.nav.pop()?;
    g.fe.popups.stack = vec![popup.clone()];
    g.fe.event_entry.place = Some(Err("a view loads"));
    step(g);
    Some((popup, g.values.str(POPUP_BODY).to_string()))
}

fn press(g: &mut Game, action: &str) {
    g.fe.popups.stack.clear();
    let place = g.fe.event_entry.place.replace(Err("a change of screens"));
    step(g);
    g.fe.event_entry.place = place;
    g.call(|fe, env| nav_action(fe, env, action));
}

#[test]
fn a_link_opens_the_events_drop_screen() {
    let mut g = menus();
    g.cache.entries.clear();
    g.values.set_int(RESERVED_DROP_COST, 300);
    let before = g.fe.profile.credits();
    answers(&mut g, NOW + 3_600);
    assert!(want(&mut g.fe, Wanted::Link(code())));
    step(&mut g);
    assert_eq!(g.net.net.sent_request::<Open>(0).unwrap().unwrap().code, code());
    step(&mut g);
    assert!(g.cache.opening(), "the list takes it with its next tick");
    step(&mut g);
    assert!(g.fe.event_join.event.is_none() && !want(&mut g.fe, Wanted::Event(event(8))), "one at a time");
    g.cache.open(None);
    g.cache.entries.push(entry(7, NOW + 3_600));
    step(&mut g);
    assert_eq!((g.fe.event_join.event, g.fe.input_lock), (Some(event(7)), 1));
    assert_eq!(g.fe.profile.credits(), before + 300);
    assert!(g.fe.savemgr.listening(savemgr::Listener::EventEntry) && g.nav.is_empty());
    g.call(event_join::entry_saved);
    assert_eq!((g.fe.screen, g.fe.game_mode), (id::GLOBAL_DROP, 3));
    assert!(!g.nav.iter().any(|e| e == "close_activity_feed"), "{:?}", g.nav);
    assert!(!g.fe.savemgr.listening(savemgr::Listener::EventEntry));
    step(&mut g);
    assert!(g.fe.event_entry.idle());
}

fn tick(g: &mut Game, clock_ms: u64) -> bool {
    g.tick(clock_ms, &mut Records::explore(1..=3))
}

#[test]
fn after_a_level_the_way_waits_for_the_globes_nodes() {
    let mut g = menus();
    g.cache.entries.push(entry(8, NOW));
    g.cache.renew_after_level();
    assert!(want(&mut g.fe, Wanted::Event(event(7))));
    for clock_ms in [0, 500, 1_000] {
        assert!(!tick(&mut g, clock_ms));
        step(&mut g);
        assert!(g.cache.unposted() && g.fe.event_join.event.is_none() && g.fe.input_lock == 0, "{clock_ms} ms");
    }
    assert!(tick(&mut g, 1_001), "the change posted");
    step(&mut g);
    assert_eq!(g.fe.event_join.event, Some(event(7)));
}

#[test]
fn from_a_ridernet_page_it_is_the_pages_own_join() {
    let mut g = menus();
    (g.fe.friend_screen.active, g.fe.event_join.page) = (true, Page::Home);
    assert!(want(&mut g.fe, Wanted::Event(event(7))));
    step(&mut g);
    step(&mut g);
    assert!(g.fe.savemgr.listening(savemgr::Listener::Friends));
    g.call(crate::game::fe::ridernet::friends::save_ended);
    assert_eq!(g.nav.first().map(String::as_str), Some("close_activity_feed"));
    assert_eq!(g.fe.screen, id::GLOBAL_DROP);
}

#[test]
fn every_refusal_is_said_plainly() {
    use LiveEventsError::{InvalidEventId, Unknown};
    let refusal = |e: LiveEventsError| OnlineError::Refused(ErrorAnswer::new(e, "no"));
    for (error, text) in [
        (refusal(InvalidEventId), "The link's event is over."),
        (refusal(Unknown), "RiderNet did not answer. Try again in a moment."),
        (OnlineError::TimedOut, "RiderNet did not answer. Try again in a moment."),
        (OnlineError::Offline, "You are not connected to RiderNet. Sign in, then open the link again."),
    ] {
        let mut g = menus();
        g.net.net.fail(Open::PATH, error, 0);
        want(&mut g.fe, Wanted::Link(code()));
        step(&mut g);
        step(&mut g);
        assert_eq!(raised(&mut g), Some((MESSAGE.into(), text.into())));
        press(&mut g, "do_ava_join_ok");
        assert!(g.fe.event_entry.idle() && !g.values.bool(POPUP_IS_ACTIVE));
    }
    for (menu, ends, n, text) in [
        (false, 3_600, 7, "Global Events are still locked."),
        (true, 30, 7, "Less than a minute left."),
        (true, 3_600, 8, "TXT_LIVEEVENT_EVENT_OVER"),
    ] {
        let mut g = menus();
        g.cache.entries = vec![entry(7, NOW + ends)];
        g.values.set_bool(event_join::FLOW_GLOBAL_EVENTS_MENU_ENABLED, menu);
        want(&mut g.fe, Wanted::Event(event(n)));
        step(&mut g);
        step(&mut g);
        step(&mut g);
        assert_eq!(raised(&mut g), Some((MESSAGE.into(), text.into())));
        assert_eq!(g.fe.event_join.event, None);
    }
}

#[test]
fn an_event_on_a_drop_the_game_does_not_have_names_the_package_and_costs_nothing() {
    for (drop, text) in [
        (EDDIE, "This event needs the TXT_NM_RNG_MNT_EDDIE DLC."),
        (0x465C_9451, "This event needs the TXT_NM_RNG_JAPAN DLC."),
        (0x0BAD_D409, "Your game does not have this mountain."),
    ] {
        for card in [false, true] {
            let mut g = menus();
            g.cache.entries.clear();
            g.cache.answered = true;
            g.values.set_int(RESERVED_DROP_COST, 300);
            let (credits, screen) = (g.fe.profile.credits(), g.fe.screen);
            if card {
                assert!(want_record(&mut g.fe, event_data(7, drop, NOW + 3_600)));
            } else {
                answers_on(&mut g, drop, NOW + 3_600);
                assert!(want(&mut g.fe, Wanted::Link(code())));
                step(&mut g);
            }
            step(&mut g);
            assert!(g.cache.opening(), "the list is given the record");
            tick(&mut g, 0);
            assert!(
                !g.cache.opening() && g.cache.get(event(7)).is_none(),
                "and takes none for a drop that is not there"
            );
            step(&mut g);
            step(&mut g);
            assert_eq!(raised(&mut g), Some((MESSAGE.into(), text.into())), "{drop:#x}, card {card}");
            press(&mut g, "do_ava_join_ok");
            assert!(g.fe.event_entry.idle() && g.fe.event_join.event.is_none() && !g.fe.savemgr.busy());
            assert_eq!((g.fe.profile.credits(), g.values.int(RESERVED_DROP_COST)), (credits, 300));
            assert_eq!((g.fe.screen, g.fe.input_lock), (screen, 0));
        }
    }
}

#[test]
fn a_run_is_not_left_for_a_drop_the_game_does_not_have() {
    let mut g = menus();
    g.fe.screen = id::PAUSE;
    g.fe.event_entry.place = Some(Ok(Place::Run));
    assert!(want_record(&mut g.fe, event_data(7, EDDIE, NOW + 3_600)));
    step(&mut g);
    step(&mut g);
    let text = "This event needs the TXT_NM_RNG_MNT_EDDIE DLC.";
    assert_eq!(raised(&mut g), Some((MESSAGE.into(), text.into())));
    press(&mut g, "do_ava_join_ok");
    assert!(g.fe.event_entry.idle() && !g.fe.savemgr.busy() && g.fe.screen == id::PAUSE);
}

#[test]
fn with_the_package_the_event_s_drop_screen_opens() {
    for card in [false, true] {
        let mut g = menus();
        g.cache.entries.clear();
        g.cache.answered = true;
        let mut drops = Records::explore([EDDIE]);
        g.fe.career.events.extend(drops.events.iter().cloned());
        if card {
            assert!(want_record(&mut g.fe, event_data(7, EDDIE, NOW + 3_600)));
        } else {
            answers_on(&mut g, EDDIE, NOW + 3_600);
            assert!(want(&mut g.fe, Wanted::Link(code())));
            step(&mut g);
        }
        step(&mut g);
        assert!(g.tick(0, &mut drops), "the event's drop gets its node");
        assert!(g.cache.get(event(7)).is_some_and(|e| e.drop.valid()) && g.cache.without_drop(event(7)).is_none());
        step(&mut g);
        assert_eq!(g.fe.event_join.event, Some(event(7)), "card {card}");
        g.call(event_join::entry_saved);
        assert_eq!((g.fe.screen, g.fe.game_mode), (id::GLOBAL_DROP, 3));
    }
}

#[test]
fn a_friends_event_names_its_creator_to_who_may_not_enter() {
    for (network, text) in [
        (Network::Friends, "This event is only for Riley's RiderNet friends."),
        (Network::FriendsOfFriends, "This event is only for Riley's RiderNet friends and their friends."),
        (Network::Everyone, "This event is only for players connected to Riley through RiderNet friends."),
    ] {
        let mut g = menus();
        let creator = AccountName::try_from("Riley".to_owned()).expect("a name");
        g.net.net.answer::<Open>(&Opened::FriendsOf(FriendsOf { creator, network }), 0).expect("an answer");
        want(&mut g.fe, Wanted::Link(code()));
        step(&mut g);
        step(&mut g);
        let text = text.replace("Riley", &crate::text::isolate::wrap("Riley"));
        assert_eq!(raised(&mut g), Some((MESSAGE.into(), text)));
        press(&mut g, "do_ava_join_ok");
        assert!(g.fe.event_entry.idle() && g.fe.event_join.event.is_none());
    }
}

#[test]
fn a_run_is_left_through_its_own_quit() {
    let mut g = menus();
    let title = |g: &mut Game| g.call(|fe, env| event_join::title_of(fe, env.loc, ssx_ridernet_proto::DropKey(DROP)));
    if title(&mut g).is_empty() {
        g.fe.career.events[0].name = "exp_alps_x".into();
    }
    g.fe.screen = id::HUD;
    g.fe.event_entry.place = Some(Ok(Place::Run));
    want(&mut g.fe, Wanted::Event(event(7)));
    step(&mut g);
    step(&mut g);
    assert!(g.fe.game_pause.asked(pause::reason::START) && g.nav.is_empty(), "START's pause");
    g.fe.screen = id::PAUSE;
    step(&mut g);
    let (popup, body) = raised(&mut g).expect("the question");
    assert_eq!(popup, CONFIRM);
    assert!(body.starts_with("Leave this run and go to the Global Event on "), "{body}");
    press(&mut g, "do_ava_join_no");
    assert!(g.fe.event_entry.idle() && !g.fe.savemgr.busy(), "nothing was left");

    g.fe.event_entry.place = Some(Ok(Place::Run));
    want(&mut g.fe, Wanted::Event(event(7)));
    step(&mut g);
    step(&mut g);
    raised(&mut g).expect("the question");
    press(&mut g, "do_ava_join_yes");
    assert!(g.fe.savemgr.listening(savemgr::Listener::Pause) && !g.fe.pause.restart, "the menu's Quit");
    g.fe.event_entry.place = Some(Err("a view loads"));
    step(&mut g);
    g.fe.event_entry.place = Some(Ok(Place::Menu));
    step(&mut g);
    step(&mut g);
    assert_eq!(g.fe.event_join.event, Some(event(7)), "on from the menu");
}

#[test]
fn a_question_whose_run_ended_is_dropped() {
    let mut g = menus();
    g.fe.screen = id::HUD;
    g.fe.event_entry.place = Some(Ok(Place::Run));
    want(&mut g.fe, Wanted::Event(event(7)));
    step(&mut g);
    g.fe.event_entry.place = Some(Ok(Place::Menu));
    for _ in 0..3 {
        step(&mut g);
    }
    assert_eq!(g.fe.event_join.event, Some(event(7)), "nothing to leave: on to the event");

    let mut g = menus();
    g.fe.screen = id::PAUSE;
    g.fe.event_entry.place = Some(Ok(Place::Run));
    want(&mut g.fe, Wanted::Event(event(7)));
    step(&mut g);
    step(&mut g);
    raised(&mut g).expect("the question");
    g.fe.popups.stack = vec!["ava_event_removed".into()];
    step(&mut g);
    assert!(!g.fe.event_entry.idle(), "a popup is up");
    g.fe.popups.stack.clear();
    g.fe.event_entry.place = Some(Ok(Place::Menu));
    step(&mut g);
    assert!(g.fe.event_entry.idle() && !g.fe.savemgr.busy(), "taken off by another popup: a No");
}
