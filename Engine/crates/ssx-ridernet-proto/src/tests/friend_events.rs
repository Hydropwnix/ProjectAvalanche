use super::events::worst_event;
use super::samples::{event, event_data};
use super::{fits, id, round_trip};
use crate::association::MAX_FRIENDS;
use crate::friend_events::{EventReport, FriendEvent, FriendEvents, Read, Report};
use crate::{Empty, Endpoint, Validate, decode_request, decode_response};

fn friend(n: u64, event_id: Option<u32>) -> FriendEvent {
    FriendEvent { friend: id(n), event: event_id.map(event) }
}

#[test]
fn the_bodies_round_trip() {
    for report in [
        EventReport { event: Some(event(7)), shown: true },
        EventReport { event: None, shown: true },
        EventReport { event: None, shown: false },
    ] {
        round_trip::<Report>(&report, &Empty {});
    }
    let answer = FriendEvents {
        friends: vec![friend(2, Some(7)), friend(3, None), friend(4, Some(7)), friend(5, Some(8))],
        events: vec![event_data(7), event_data(8)],
    };
    round_trip::<Read>(&Empty {}, &answer);
    round_trip::<Read>(&Empty {}, &FriendEvents::default());
}

#[test]
fn an_answer_names_each_friend_and_event_once_and_no_event_without_its_record() {
    let ok = |friends: Vec<FriendEvent>, events: &[u32]| {
        FriendEvents { friends, events: events.iter().map(|&n| event_data(n)).collect() }.validate().is_ok()
    };
    assert!(ok(vec![friend(2, Some(7))], &[7]));
    assert!(!ok(vec![friend(2, Some(7))], &[]), "no record");
    assert!(!ok(vec![friend(2, None)], &[7]), "an event no friend is in");
    assert!(!ok(vec![friend(2, Some(7)), friend(2, None)], &[7]), "a friend twice");
    assert!(!ok(vec![friend(2, Some(7))], &[7, 7]), "a record twice");
    let many = |n: u64| (1..=n).map(|n| friend(n, None)).collect::<Vec<_>>();
    assert!(ok(many(MAX_FRIENDS as u64), &[]));
    assert!(!ok(many(MAX_FRIENDS as u64 + 1), &[]));
}

#[test]
fn the_largest_bodies_fit() {
    fits(&EventReport { event: Some(event(u32::MAX)), shown: true }, Report::MAX_REQUEST_BYTES);
    fits(&EventReport { event: None, shown: false }, Report::MAX_REQUEST_BYTES);
    fits(&Empty {}, Report::MAX_RESPONSE_BYTES);
    fits(&Empty {}, Read::MAX_REQUEST_BYTES);
    let events: Vec<_> = (0..MAX_FRIENDS).map(worst_event).collect();
    let friends = events
        .iter()
        .zip(0u64..)
        .map(|(e, n)| FriendEvent { friend: id(i64::MAX as u64 - n), event: Some(e.event) })
        .collect();
    let size = fits(&FriendEvents { friends, events }, Read::MAX_RESPONSE_BYTES);
    assert!(size > Read::MAX_RESPONSE_BYTES / 4, "the limit stays close to the largest body: {size}");
}

#[test]
fn hostile_bodies_are_refused() {
    for body in [
        &br#"{"event":7,"shown":false}"#[..],
        br#"{"event":0,"shown":true}"#,
        br#"{"event":-1,"shown":true}"#,
        br#"{"event":4294967296,"shown":true}"#,
        br#"{"event":7}"#,
        br#"{"event":7,"shown":1}"#,
        br#"{"event":7,"shown":true,"friend":2}"#,
        br#"{"event":7,"event":8,"shown":true}"#,
        br#"[7,true"#,
    ] {
        assert!(decode_request::<Report>(body).is_err(), "{}", String::from_utf8_lossy(body));
    }
    for body in [
        &br#"{"friends":[{"friend":0,"event":null}],"events":[]}"#[..],
        br#"{"friends":[{"friend":2,"event":7}],"events":[]}"#,
        br#"{"friends":[{"friend":2,"event":null,"track":1}],"events":[]}"#,
        br#"{"friends":[],"events":[],"more":1}"#,
        br#"{"friends":[]}"#,
    ] {
        assert!(decode_response::<Read>(body).is_err(), "{}", String::from_utf8_lossy(body));
    }
}
