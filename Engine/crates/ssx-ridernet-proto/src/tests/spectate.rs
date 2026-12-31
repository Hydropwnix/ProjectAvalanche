//! Watching a live event (`spectate`).

use super::samples::{content, event};
use super::{fits, id, name, reason, refuses_unknown_field, round_trip, worst_name};
use crate::liveevents::{BracketPlayer, EventRequest, MAX_PLAYERS};
use crate::spectate::*;
use crate::{Empty, Endpoint, Reason, Validate};

fn rider(n: u32) -> BracketPlayer {
    BracketPlayer {
        name: Some(name(&format!("rider{n}"))),
        ghost: Some(content(n as i32)),
        score: Some(1_000 * n),
        account: Some(id(u64::from(n))),
    }
}

fn watching(top: Vec<BracketPlayer>) -> Watching {
    Watching { top, players: 9, riding: 4, ends_at: 1_700_000_000, rider: None }
}

#[test]
fn the_commands_round_trip() {
    let request = WatchRequest { event: event(7), rider: None };
    round_trip::<WatchEvent>(&request, &watching(vec![rider(1), rider(2), rider(3)]));
    round_trip::<WatchEvent>(&request, &Watching::default());
    // a hidden board's rider: its result alone
    let hidden = BracketPlayer { name: None, ghost: None, score: Some(5), account: None };
    round_trip::<WatchEvent>(&request, &watching(vec![hidden]));
    let place = RiderPlace { account: id(9), place: 12, score: 61_000 };
    let asked = WatchRequest { event: event(7), rider: Some(id(9)) };
    round_trip::<WatchEvent>(&asked, &Watching { rider: Some(place), ..watching(vec![rider(1)]) });
    round_trip::<StopWatching>(&EventRequest { event: event(7) }, &Empty {});
    refuses_unknown_field(&watching(vec![rider(1)]), &[]);
    refuses_unknown_field(&watching(vec![rider(1)]), &["top", "0"]);
}

#[test]
fn the_top_is_three_placed_riders_at_most() {
    let four = watching((1..=4).map(rider).collect());
    assert_eq!(reason(&four), Reason::TooMany { max: TOP_RIDERS, got: 4 });
    let inconsistent = |r: Reason| assert!(matches!(r, Reason::Inconsistent(_)), "{r:?}");
    inconsistent(reason(&watching(vec![BracketPlayer { score: None, ..rider(1) }])));
    inconsistent(reason(&watching(vec![BracketPlayer { score: Some(u32::MAX), ..rider(1) }])));
    inconsistent(reason(&watching(vec![BracketPlayer { name: None, ..rider(1) }])));
    let placed =
        |place, score| Watching { rider: Some(RiderPlace { account: id(9), place, score }), ..watching(Vec::new()) };
    inconsistent(reason(&placed(0, 5)));
    inconsistent(reason(&placed(1, u32::MAX)));
    assert!(Watching { players: MAX_PLAYERS + 1, ..watching(Vec::new()) }.validate().is_err());
    assert!(Watching { riding: MAX_PLAYERS + 1, ..watching(Vec::new()) }.validate().is_err());
}

#[test]
fn the_largest_bodies_fit() {
    let worst = |n: usize| BracketPlayer {
        name: Some(worst_name(n)),
        ghost: Some(content(i32::MAX)),
        score: Some(u32::MAX - 1),
        account: Some(id(u64::MAX >> 1)),
    };
    let most = Watching {
        top: (0..TOP_RIDERS).map(worst).collect(),
        players: MAX_PLAYERS,
        riding: MAX_PLAYERS,
        ends_at: u32::MAX,
        rider: Some(RiderPlace { account: id(u64::MAX >> 1), place: MAX_PLAYERS, score: u32::MAX - 1 }),
    };
    fits(&most, WatchEvent::MAX_RESPONSE_BYTES);
    let event = crate::liveevents::EventId::new(u32::MAX).expect("an event id");
    fits(&WatchRequest { event, rider: Some(id(u64::MAX >> 1)) }, WatchEvent::MAX_REQUEST_BYTES);
    let request = EventRequest { event };
    fits(&request, StopWatching::MAX_REQUEST_BYTES);
}
