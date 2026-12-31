use ssx_ridernet_proto::friend_events::{FriendEvent, FriendEvents, Read, Report};
use ssx_ridernet_proto::session::SessionUser;
use ssx_ridernet_proto::testkit::Scripted;
use ssx_ridernet_proto::{AccountName, Empty, EntityId, Online};

use super::*;
use crate::game::fe::ActionParam;
use crate::game::fe::ava::events;
use crate::game::fe::screens::id;
use crate::game::friends::screen::Record;
use crate::game::liveevents::cache::EventCache;
use crate::game::liveevents::drops::{DropHandle, Records};
use crate::game::loc::Language;
use crate::game::notifications::Notifications;
use crate::game::ridernet::{RiderNet, Session as SignedIn, SignInFailure};
use crate::game::values::UiValues;

pub(in super::super) const NOW: u32 = 10_000;
pub(in super::super) const DROP: u32 = 0x00C0_FFEE;
pub(in super::super) const EDDIE: u32 = 0xF77A_C1B0;

pub(in super::super) struct Fake {
    pub(in super::super) net: Scripted,
    pub(in super::super) me: SessionUser,
    pub(in super::super) table: Notifications,
}

impl RiderNet for Fake {
    fn online(&mut self) -> &mut dyn Online {
        &mut self.net
    }
    fn entered(&mut self) -> SignedIn {
        SignedIn::SignedIn { name: "ann".into() }
    }
    fn can_sign_in(&self) -> bool {
        true
    }
    fn begin_sign_in(&mut self) -> Result<(), SignInFailure> {
        Ok(())
    }
    fn poll_sign_in(&mut self) -> Option<Result<SignedIn, SignInFailure>> {
        None
    }
    fn cancel_sign_in(&mut self) {}
    fn link(&self) -> Link {
        Link::Connected
    }
    fn me(&self) -> Option<&SessionUser> {
        Some(&self.me)
    }
    fn connect(&mut self) {}
    fn frame(&mut self) {}
    fn notifications(&self) -> &Notifications {
        &self.table
    }
}

pub(in super::super) struct Game {
    pub(in super::super) fe: FrontEnd,
    pub(in super::super) values: UiValues,
    pub(in super::super) loc: Localization,
    pub(in super::super) nav: Vec<String>,
    pub(in super::super) cache: EventCache,
    pub(in super::super) net: Fake,
}

pub(in super::super) fn event(n: u32) -> EventId {
    EventId::new(n).expect("an id")
}

pub(in super::super) fn entry(n: u32, ends_at: u32) -> Entry {
    Entry {
        ends_at,
        track: ssx_ridernet_proto::DropKey(DROP),
        drop: DropHandle { collection: DROP + n, run_time: true, word: 1 },
        entry_fee: 500,
        players: 4,
        ..Entry::new(event(n))
    }
}

impl Game {
    pub(in super::super) fn new() -> Game {
        let mut e = crate::game::fe::globe::event_record(0, ssx_assets::career::DropType::Explore, 0);
        (e.key, e.name) = (DROP, "exp_alps_x".into());
        let career = ssx_assets::career::CareerDb { events: vec![e], ..Default::default() };
        let mut fe = FrontEnd::without_data(career);
        fe.ava.hub.on = true;
        fe.friend_screen.active = true;
        fe.event_join.page = Page::Friends;
        let friend =
            |id, name: &str| Record { name: name.into(), id, state: STATE_FRIEND, online: true, ..Record::default() };
        fe.friends.records = vec![friend(8, "bob"), friend(9, "cat"), friend(10, "dan")];
        let mut loc = Localization::empty(Language::English);
        for (key, text) in crate::game::port::builtin_strings().expect("the port's strings") {
            loc.add_port_string(&key, &text).expect("a port string");
        }
        let mut values = UiValues::new();
        values.set_bool(FLOW_GLOBAL_EVENTS_MENU_ENABLED, true);
        let me = SessionUser { id: EntityId::new(5).unwrap(), name: AccountName::try_from("ann".to_owned()).unwrap() };
        let net = Fake { net: Scripted::new(), me, table: Notifications::default() };
        let mut g = Game { fe, values, loc, nav: Vec::new(), cache: EventCache::default(), net };
        g.cache.entries.push(entry(7, NOW + 3_600));
        g
    }

    pub(in super::super) fn call<R>(&mut self, f: impl FnOnce(&mut FrontEnd, &mut FeEnv) -> R) -> R {
        f(
            &mut self.fe,
            &mut FeEnv {
                values: &mut self.values,
                loc: &mut self.loc,
                nav_events: &mut self.nav,
                nav_idle: true,
                ridernet: &mut self.net,
                live_events: (&mut self.cache, NOW),
                geocache: &crate::game::geocache::GeoCache::new(0),
            },
        )
    }

    pub(in super::super) fn tick(&mut self, clock_ms: u64, drops: &mut Records) -> bool {
        let mut messages = Vec::new();
        self.cache.tick(&mut crate::game::liveevents::cache::Frame {
            online: &mut self.net.net,
            now: NOW,
            dt: 0.1,
            clock_ms,
            messages: &mut messages,
            notifications: &Notifications::default(),
            drops,
            executable: Default::default(),
        });
        messages.contains(&crate::game::liveevents::Message::DataChanged)
    }

    fn read(&mut self) {
        self.read_on(DROP);
    }

    fn read_on(&mut self, drop: u32) {
        let friends = vec![
            FriendEvent { friend: EntityId::new(8).unwrap(), event: Some(event(7)) },
            FriendEvent { friend: EntityId::new(9).unwrap(), event: None },
        ];
        let record = crate::game::liveevents::tests::event_data(7, drop, NOW + 3_600);
        self.net.net.answer::<Report>(&Empty {}, 0).unwrap();
        self.net.net.answer::<Read>(&FriendEvents { friends, events: vec![record] }, 0).unwrap();
        self.call(|fe, env| frame(fe, env, 0.1));
        self.call(|fe, env| frame(fe, env, 0.1));
    }

    fn highlight(&mut self, row: i32) -> Strip {
        self.fe.friend_screen.selected = row;
        self.call(|fe, env| frame(fe, env, 0.0));
        self.fe.event_join.strip.clone()
    }

    fn save_ended(&mut self) {
        self.call(super::super::friends::save_ended);
    }
}

#[test]
fn the_strip_follows_the_friend_highlighted() {
    let mut g = Game::new();
    g.read();
    let bob = g.highlight(0);
    assert!(bob.shown && bob.join && bob.events, "{bob:?}");
    assert_eq!(bob.title, "In a Global Event");
    assert_eq!((bob.time, bob.fee), (format!("{TIME_LABEL} 01:00:00"), format!("{FEE_LABEL} 500")));
    let cat = g.highlight(1);
    assert!(cat.shown && !cat.join && cat.time.is_empty(), "in an event that is not open to the player: {cat:?}");
    assert_eq!(cat.drop, "This event is not open to you.");
    let dan = g.highlight(2);
    assert!(dan.shown && dan.events && !dan.join && dan.title == "TXT_M_GLOBAL_EVENTS", "in none: {dan:?}");
    assert_eq!(g.nav, [OPEN]);
    g.call(|fe, _| activate(fe));
    g.fe.event_join.page = Page::None;
    g.highlight(0);
    g.highlight(0);
    assert_eq!(g.nav, [OPEN, CLOSE]);
    assert!(g.fe.friend_events.reader.friends.is_empty(), "nothing kept once no page shows it");
}

#[test]
fn a_friend_s_event_on_a_drop_the_game_does_not_have_names_the_package() {
    let mut g = Game::new();
    g.cache.entries.clear();
    g.cache.answered = true;
    g.read_on(EDDIE);
    g.tick(0, &mut Records::explore(1..=3));
    let bob = g.highlight(0);
    assert_eq!((bob.title.as_str(), bob.drop.as_str()), ("In a Global Event", "TXT_NM_RNG_MNT_EDDIE"));
    assert_eq!((bob.time.as_str(), bob.fee.as_str()), ("This event needs the TXT_NM_RNG_MNT_EDDIE DLC.", ""));
    assert!(bob.shown && bob.events && !bob.join);
    g.nav.clear();
    let credits = g.fe.profile.credits();
    g.call(|fe, env| action(fe, env, "A_AvaFeedEventsJoin"));
    assert!(g.fe.event_join.event.is_none() && g.nav.is_empty() && g.fe.profile.credits() == credits);

    let mut g = Game::new();
    g.cache.entries.clear();
    g.cache.answered = true;
    let mut drops = Records::explore([EDDIE]);
    g.fe.career.events.extend(drops.events.iter().cloned());
    g.read_on(EDDIE);
    g.tick(0, &mut drops);
    let bob = g.highlight(0);
    assert!(bob.join && bob.time == format!("{TIME_LABEL} 01:00:00"), "{bob:?}");
}

#[test]
fn a_join_goes_the_consoles_way_to_the_drop_screen() {
    let mut g = Game::new();
    g.read();
    g.nav.clear();
    g.values.set_int(RESERVED_DROP_COST, 300);
    let before = g.fe.profile.credits();
    g.call(|fe, env| action(fe, env, "A_AvaFeedEventsJoin"));
    assert_eq!(g.fe.profile.credits(), before + 300, "the fee of the drop left behind goes back");
    assert_eq!((g.values.int(RESERVED_DROP_COST), g.fe.event_join.event), (0, Some(event(7))));
    assert!(g.nav.is_empty(), "nothing opens before the save ended");
    g.call(|fe, env| action(fe, env, "A_AvaFeedEventsJoin"));
    assert_eq!(g.fe.profile.credits(), before + 300, "pressed again: one join");
    g.save_ended();
    assert_eq!((g.fe.screen, g.fe.game_mode, g.fe.event_join.event), (id::GLOBAL_DROP, 3, None));
    assert_eq!(g.nav.first().map(String::as_str), Some("close_activity_feed"));
    assert_eq!(g.fe.profile.credits(), before + 300, "no fee taken: the drop screen's A takes it");
}

#[test]
fn the_wish_to_watch_an_event_ends_on_the_way_back_from_its_drop_screen() {
    let mut g = Game::new();
    g.read();
    g.call(|fe, env| assert!(watch(fe, env, event(7))));
    g.call(|fe, env| frame(fe, env, 0.1));
    assert_eq!(g.fe.event_join.watch.map(|w| w.0), Some(event(7)), "kept while the save runs");
    g.save_ended();
    g.values.set_int(crate::game::liveevents::ui::DROP_COST, 500);
    g.values.set_int(crate::game::liveevents::ui::REMAINING_TIME_STATE, 1);
    let (credits, drop) = (g.fe.profile.credits(), g.fe.event_join.watch.expect("the wish").1);
    for screen in [id::GLOBAL_DROP, id::EQUIPMENT, id::GLOBAL_DROP] {
        g.fe.screen = screen;
        g.call(|fe, env| frame(fe, env, 0.1));
    }
    assert!(g.call(|fe, env| crate::game::fe::globe::live::select_global_drop(fe, env, drop)));
    assert_eq!((g.fe.profile.credits(), g.values.int(RESERVED_DROP_COST)), (credits, 0));
    g.fe.screen = id::GLOBAL_PEAK;
    g.call(|fe, env| frame(fe, env, 0.1));
    assert_eq!(g.fe.event_join.watch, None);
}

#[test]
fn an_event_that_ended_while_saving_leaves_the_page_up() {
    let mut g = Game::new();
    g.read();
    g.nav.clear();
    g.call(|fe, env| assert!(join(fe, env, event(7))));
    g.cache.entries.clear();
    g.save_ended();
    assert!(g.nav.is_empty() && g.fe.screen != id::GLOBAL_DROP);
    g.cache.entries.push(entry(7, NOW + 3_600));
    g.call(|fe, env| assert!(join(fe, env, event(7))));
    g.fe.friend_screen.save_mode = 2;
    g.save_ended();
    assert_eq!((g.nav.as_slice(), g.fe.event_join.event), (&["go_to_activity_feed_home".to_string()][..], None));
}

#[test]
fn the_checks_are_the_consoles_go_to_events() {
    let e = |left| entry(7, NOW + left);
    assert_eq!(check(true, Some(&e(60)), NOW), Ok(DROP + 7));
    assert_eq!(check(true, Some(&e(59)), NOW), Err(Refusal::Ending));
    assert_eq!(check(true, Some(&e(0)), NOW), Err(Refusal::Gone));
    assert_eq!(check(false, Some(&e(60)), NOW), Err(Refusal::Locked));
    assert_eq!(check(true, None, NOW), Err(Refusal::Gone));
    let no_drop = Entry { drop: DropHandle::default(), ..e(60) };
    assert_eq!(check(true, Some(&no_drop), NOW), Err(Refusal::Gone));
}

#[test]
fn the_events_page_joins_its_highlighted_row() {
    let mut g = Game::new();
    g.cache.entries.push(entry(8, NOW + 30));
    g.fe.event_join.page = Page::Events;
    g.call(events::activate);
    g.read();
    g.nav.clear();
    g.call(|fe, env| events::action(fe, env, "A_AvaEventsJoin", &ActionParam::default()));
    assert_eq!(g.fe.event_join.event, None);
    let down = ActionParam { number: 1.0, ..ActionParam::default() };
    g.call(|fe, env| events::action(fe, env, "A_AvaEventsRequestData", &down));
    g.call(|fe, env| events::action(fe, env, "A_AvaEventsJoin", &ActionParam::default()));
    g.save_ended();
    assert_eq!((g.fe.screen, g.fe.event_join.event), (id::GLOBAL_DROP, None));
}

#[test]
fn the_strip_opens_the_events_page_from_both_pages_and_hides_over_a_friends_challenges() {
    let mut g = Game::new();
    for page in [Page::Home, Page::Friends] {
        g.fe.event_join.page = page;
        let strip = g.highlight(2);
        assert_eq!((strip.shown, strip.home), (true, page == Page::Home), "the home's wider box on the home alone");
        g.nav.clear();
        g.call(|fe, env| action(fe, env, "A_AvaFeedEventsList"));
        assert_eq!(g.nav, [events::OPEN], "{page:?}");
    }
    g.fe.event_join.page = Page::None;
    assert_eq!(g.highlight(2), Strip::default());
    g.nav.clear();
    g.call(|fe, env| action(fe, env, "A_AvaFeedEventsList"));
    assert!(g.nav.is_empty(), "no strip, no way");
}

#[test]
fn the_strip_stands_on_a_layer_of_its_own() {
    let layer = |view: &str| {
        let path = format!("{}/../../assets/fe/views/{view}.json", env!("CARGO_MANIFEST_DIR"));
        let text = std::fs::read_to_string(path).expect("the port's view");
        ssx_content::ui::layout::Layout::parse(view, &text).expect("a layout").layer
    };
    assert_eq!((layer("ava_feedevents"), layer("ava_events")), ("LAYER_DYNAMIC_LEADERBOARD", "LAYER_ACTIVITY_FEED"));
}

#[test]
fn the_events_texts_are_in_every_language() {
    let mine = |k: &str| {
        let own = ["TXT_AVA_EVENTS_", "TXT_AVA_JOIN_", "TXT_AVA_SHARE_"].iter().any(|p| k.starts_with(p));
        let watched = ["WATCH", "TITLE", "GIVE_UP", "FEE", "TOO_POOR", "REFUSED", "NO_ENTRY"];
        (own && k != "TXT_AVA_JOIN_DATA_INCOMPLETE")
            || k == "TXT_AVA_OPT_SHOW_MY_EVENT"
            || k.strip_prefix("TXT_AVA_SPECTATE_").is_some_and(|k| watched.contains(&k))
    };
    let slots = |t: &str| (t.matches("%1s").count(), t.matches("%2s").count());
    let english = crate::game::port::builtin_strings().unwrap();
    for language in Language::ALL.into_iter().filter(|l| *l != Language::English) {
        let path = format!("{}/../../assets/fe/strings/{}.json", env!("CARGO_MANIFEST_DIR"), language.file());
        let own = crate::game::port::parse_strings(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
        let own: std::collections::BTreeMap<_, _> = own.into_iter().collect();
        for (key, text) in english.iter().filter(|(k, _)| mine(k)) {
            let word = own.get(key).unwrap_or_else(|| panic!("{language:?} lacks {key}"));
            assert_eq!(slots(word), slots(text), "{language:?} {key}");
        }
    }
}
