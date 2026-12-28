use super::events::worst_event;
use super::samples::{event, event_data};
use super::{fits, reason, round_trip};
use crate::liveevents::{EventData, MAX_QUERY_TRACKS, Network};
use crate::public_events::*;
use crate::{DropKey, Empty, Endpoint, Reason};

fn public(n: u32) -> EventData {
    EventData { network: Network::Public, track: DropKey(7), ..event_data(n) }
}

#[test]
fn the_reads_round_trip() {
    let answer = PublicPageAnswer { events: vec![public(9), public(4)], more: true };
    round_trip::<PublicPage>(&PublicPageRequest { track: DropKey(7), before: None }, &answer);
    let end = PublicPageAnswer { events: Vec::new(), more: false };
    round_trip::<PublicPage>(&PublicPageRequest { track: DropKey(7), before: Some(event(4)) }, &end);
    let totals = DropTotals { track: DropKey(7), events: 2, players: 5, pool: 9_000 };
    round_trip::<PublicTotals>(&Empty {}, &PublicTotalsAnswer { drops: vec![totals] });
}

#[test]
fn a_page_is_public_newest_first_and_of_what_was_asked() {
    let page = |events, more| PublicPageAnswer { events, more };
    let inconsistent = |r: Reason| assert!(matches!(r, Reason::Inconsistent(_)), "{r:?}");
    inconsistent(reason(&page(vec![public(4), public(9)], false)));
    inconsistent(reason(&page(vec![public(4), public(4)], false)));
    inconsistent(reason(&page(vec![event_data(4)], false)));
    inconsistent(reason(&page(Vec::new(), true)));
    let asked = PublicPageRequest { track: DropKey(7), before: Some(event(9)) };
    assert_eq!(page(vec![public(8), public(1)], false).answers(&asked), Ok(()));
    assert!(page(vec![public(9)], false).answers(&asked).is_err());
    assert!(page(vec![EventData { track: DropKey(8), ..public(8) }], false).answers(&asked).is_err());
}

#[test]
fn the_sums_are_one_a_drop_and_of_running_events() {
    let of = |track, events, pool| DropTotals { track: DropKey(track), events, players: 0, pool };
    let sums = |drops| PublicTotalsAnswer { drops };
    assert_eq!(reason(&sums(vec![of(1, 0, 0)])), Reason::OutOfRange);
    assert_eq!(reason(&sums(vec![of(1, 1, -1)])), Reason::OutOfRange);
    assert!(crate::Validate::validate(&sums(vec![of(1, 1, 0), of(1, 1, 0)])).is_err());
}

#[test]
fn the_largest_bodies_fit() {
    let worst = |n: usize| EventData { network: Network::Public, track: DropKey(u32::MAX), ..worst_event(n) };
    fits(
        &PublicPageAnswer { events: (0..PAGE_EVENTS).map(worst).collect(), more: true },
        PublicPage::MAX_RESPONSE_BYTES,
    );
    let before = crate::liveevents::EventId::new(u32::MAX);
    fits(&PublicPageRequest { track: DropKey(u32::MAX), before }, PublicPage::MAX_REQUEST_BYTES);
    let most = |n| DropTotals { track: DropKey(u32::MAX - n), events: u32::MAX, players: u32::MAX, pool: i64::MAX };
    let drops = (0..MAX_QUERY_TRACKS as u32).map(most).collect();
    fits(&PublicTotalsAnswer { drops }, PublicTotals::MAX_RESPONSE_BYTES);
}
