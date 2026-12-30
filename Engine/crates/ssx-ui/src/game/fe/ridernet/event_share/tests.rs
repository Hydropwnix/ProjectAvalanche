use ssx_ridernet_proto::Endpoint;
use ssx_ridernet_proto::event_links::Shared;
use ssx_ridernet_proto::liveevents::Network;

use super::*;
use crate::game::fe::popup::POPUP_BODY;
use crate::game::fe::ridernet::event_entry::{Place, front};
use crate::game::fe::ridernet::event_join::tests::{Game, NOW, event};

fn code(last: char) -> LinkCode {
    LinkCode::read(&format!("0123456789abcde{last}")).expect("a code")
}

fn drop_screen() -> Game {
    let mut g = Game::new();
    g.fe.friend_screen.active = false;
    g.fe.event_join.page = Page::None;
    g.fe.screen = id::GLOBAL_DROP;
    g.fe.friend_events.current = Some(event(7));
    g
}

fn step(g: &mut Game, dt: f32) {
    g.call(|fe, env| frame(fe, env, dt));
}

fn said(g: &mut Game) -> String {
    g.fe.event_entry.place = Some(Ok(Place::Menu));
    g.call(|fe, env| front::frame(fe, env, 0.1));
    assert_eq!(g.nav.pop().as_deref(), Some(front::MESSAGE));
    g.values.str(POPUP_BODY).to_string()
}

#[test]
fn the_link_is_asked_once_copied_and_confirmed() {
    let mut g = drop_screen();
    step(&mut g, 0.1);
    assert_eq!(g.nav, [OPEN]);
    g.fe.event_share.up = true;
    g.nav.clear();
    g.net.net.answer::<Share>(&Shared { code: code('0') }, 0).unwrap();
    assert!(g.net.net.sent().is_empty(), "no code is asked for before the press");
    g.call(|fe, env| action(fe, env, "A_AvaShareEvent"));
    step(&mut g, 0.1);
    step(&mut g, 0.1);
    let link = g.fe.event_share.take_copy().expect("a link");
    assert_eq!(link, "https://projavalanche.com/event/0123456789abcde0");
    g.call(|fe, env| copied(fe, env, &link, true));
    assert_eq!(said(&mut g), format!("Link copied. Paste it wherever you like:\n{link}"));
    g.call(|fe, env| action(fe, env, "A_AvaShareEvent"));
    assert_eq!((g.fe.event_share.take_copy(), g.net.net.sent().len()), (Some(link), 1));
    g.fe.screen = id::EQUIPMENT;
    step(&mut g, 0.1);
    assert_eq!(g.nav, [CLOSE]);
}

#[test]
fn a_share_that_fails_says_so_and_nothing_is_shared_without_an_event() {
    let mut g = drop_screen();
    g.net.net.fail(Share::PATH, online::OnlineError::TimedOut, 0);
    g.call(|fe, env| action(fe, env, "A_AvaShareEvent"));
    step(&mut g, 0.1);
    step(&mut g, 0.1);
    assert_eq!(said(&mut g), "RiderNet gave no link for this event. Try again in a moment.");
    assert_eq!(g.fe.event_share.take_copy(), None);

    let mut g = drop_screen();
    g.fe.friend_events.current = None;
    g.call(|fe, env| action(fe, env, "A_AvaShareEvent"));
    step(&mut g, 0.1);
    assert!(g.nav.is_empty() && g.net.net.sent().is_empty());
}

#[test]
fn the_party_says_whom_the_event_is_for() {
    const SERVICE: (bool, bool) = (true, false);
    const PLAYERS: (bool, bool) = (false, false);
    const OWN: (bool, bool) = (true, true);
    let party = |presence: bool, shown: bool, (public, created): (bool, bool), degs: Network| {
        let mut g = drop_screen();
        g.net.net.answer::<Share>(&Shared { code: code('0') }, 0).unwrap();
        g.fe.event_share.presence = presence;
        g.fe.career.events[0].peak_ref = 0xA71B_BA8F;
        let mut made = crate::game::fe::globe::event_record(6, ssx_assets::career::DropType::Custom, 0);
        made.key = g.cache.entries[0].drop.key();
        g.fe.career.events.push(made);
        g.fe.ava.options.kept.show_my_event = shown;
        (g.cache.entries[0].public, g.cache.entries[0].degs) = (public, degs as u8);
        g.cache.entries[0].created = created;
        for _ in 0..4 {
            step(&mut g, 1.0);
        }
        (g.fe.event_share.party, g.net.net.sent().len())
    };
    let (drop, plate) = (drop_screen().cache.entries[0].track, Some("alaska-denali"));
    let open = Party { event: event(7), code: code('0'), riders: 4, open: true, drop, event_type: 6, plate };
    let open = (Some(open), 1);
    let friends = (open.0.map(|p| Party { open: false, ..p }), 1);
    assert_eq!(party(true, true, SERVICE, Network::Friends), open, "the service's own event");
    assert_eq!(party(true, true, PLAYERS, Network::Public), open);
    assert_eq!(party(true, true, OWN, Network::Public), open);
    for degs in [Network::Friends, Network::FriendsOfFriends, Network::Everyone] {
        assert_eq!(party(true, true, PLAYERS, degs), friends, "a friend's, {degs:?}");
        assert_eq!(party(true, true, OWN, degs), friends, "the player's own, {degs:?}");
    }
    assert_eq!(party(false, true, SERVICE, Network::Public), (None, 0));
    assert_eq!(party(true, false, SERVICE, Network::Public), (None, 0));
    assert_eq!(party(true, false, PLAYERS, Network::Friends), (None, 0));
    assert_eq!(party(false, true, PLAYERS, Network::Friends), (None, 0));
}

#[test]
fn the_party_follows_the_players_event() {
    let mut g = drop_screen();
    g.fe.event_share.presence = true;
    g.cache.entries.push(crate::game::fe::ridernet::event_join::tests::entry(8, NOW + 3_600));
    g.cache.entries.iter_mut().for_each(|e| e.public = true);
    step(&mut g, 1.0);
    g.fe.friend_events.current = Some(event(8));
    g.net.net.answer::<Share>(&Shared { code: code('8') }, 0).unwrap();
    step(&mut g, 1.0);
    step(&mut g, 1.0);
    assert!(g.net.net.sent().is_empty(), "passed over");
    step(&mut g, 1.0);
    step(&mut g, 0.1);
    assert_eq!(g.net.net.sent_request::<Share>(0).unwrap().unwrap().event, event(8));
    assert_eq!(g.fe.event_share.party.map(|p| p.code), Some(code('8')));
    g.fe.friend_events.current = None;
    step(&mut g, 0.1);
    assert_eq!(g.fe.event_share.party, None);
}
