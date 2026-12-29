use super::{fits, round_trip};
use crate::chat::Room;
use crate::event_riders::{
    EventRiding, MAX_LISTED, MAX_NAMED, Read, RiderNews, Riders, RidersNow, RidersRequest, Riding, RidingNow,
    RidingRequest, RoomRiders,
};
use crate::extensions::Extension;
use crate::liveevents::{EventId, MAX_EVENTS};
use crate::notifications::{CHAT_RIDERS, MAX_NOTIFICATION_BYTES, Notification};
use crate::social::Person;
use crate::{AccountName, Component, Endpoint, EntityId, Validate, decode_request, decode_response};

fn person(n: usize) -> Person {
    Person {
        entity: EntityId::new(EntityId::MAX - n as u64).expect("an id"),
        name: AccountName::try_from("\"".repeat(AccountName::MAX_BYTES)).expect("a name"),
    }
}

fn people(n: usize) -> Vec<Person> {
    (0..n).map(person).collect()
}

fn room(heat: Option<u32>) -> Room {
    Room { event: EventId::new(u32::MAX).expect("an id"), heat }
}

fn news(joined: Riders, left: Riders) -> RoomRiders {
    RoomRiders { room: room(None), news: RiderNews::Changed { joined, left } }
}

#[test]
fn the_largest_bodies_fit() {
    let request = RidersRequest { room: room(Some(u32::MAX - 1)), names: false };
    fits(&request, Read::MAX_REQUEST_BYTES);
    let full = RidersNow { count: u32::MAX, riders: Some(people(MAX_LISTED)) };
    let size = fits(&full, Read::MAX_RESPONSE_BYTES);
    assert!(size > Read::MAX_RESPONSE_BYTES / 2, "the limit stays close to the largest body: {size}");
    round_trip::<Read>(&request, &full);
    round_trip::<Read>(&request, &RidersNow { count: 4, riders: None });
    round_trip::<Read>(&request, &RidersNow { count: 0, riders: Some(Vec::new()) });
}

#[test]
fn the_largest_notice_fits_and_names_its_extension() {
    let full = |from: usize| Riders { named: (from..from + MAX_NAMED).map(person).collect(), more: u32::MAX };
    for news in [RiderNews::Here(full(0)), RiderNews::Changed { joined: full(0), left: full(MAX_NAMED) }] {
        let told = Notification::ChatRiders(Box::new(RoomRiders { room: room(Some(u32::MAX - 1)), news }));
        let json = told.to_json().expect("written");
        assert!(json.len() <= MAX_NOTIFICATION_BYTES, "{}", json.len());
        assert_eq!(Notification::from_json(json.as_ref()).expect("reads"), told);
        assert_eq!((told.component(), told.id()), (Component::LiveEvents, CHAT_RIDERS));
        assert_eq!(told.extension(), Some(Extension::ChatRiders));
    }
    let nobody = RoomRiders { room: room(None), news: RiderNews::Here(Riders::default()) };
    assert!(nobody.validate().is_ok(), "nobody there is told too");
}

#[test]
fn a_list_names_the_first_and_counts_the_others() {
    assert_eq!(Riders::of(people(2)), Riders { named: people(2), more: 0 });
    assert_eq!(Riders::of(people(MAX_NAMED)), Riders { named: people(MAX_NAMED), more: 0 });
    assert_eq!(Riders::of(people(MAX_NAMED + 7)), Riders { named: people(MAX_NAMED), more: 7 });
}

#[test]
fn a_notice_that_contradicts_itself_is_refused() {
    let one = || Riders::of(people(1));
    assert!(news(one(), Riders::default()).validate().is_ok());
    assert!(news(Riders::default(), Riders::default()).validate().is_err(), "no news");
    assert!(news(one(), one()).validate().is_err(), "came and went");
    assert!(news(Riders { named: people(1), more: 3 }, Riders::default()).validate().is_err(), "names left out");
    assert!(news(Riders { named: vec![person(1), person(1)], more: 0 }, Riders::default()).validate().is_err());
    assert!(news(Riders { named: people(MAX_NAMED + 1), more: 0 }, Riders::default()).validate().is_err());
    let answer = |count, riders| RidersNow { count, riders: Some(riders) }.validate();
    assert!(answer(1, people(1)).is_ok() && answer(150, people(MAX_LISTED)).is_ok());
    assert!(answer(2, people(1)).is_err(), "a name kept back");
    assert!(answer(0, people(1)).is_err(), "fewer than the names");
    assert!(answer(2, vec![person(1), person(1)]).is_err(), "one twice");
    assert!(answer(101, people(MAX_LISTED + 1)).is_err());
}

#[test]
fn hostile_bodies_are_refused() {
    let ok = br#"{"room":{"event":7,"heat":null},"names":true}"#;
    assert!(decode_request::<Read>(ok).is_ok());
    for body in [
        &br#"{"room":{"event":0,"heat":null},"names":true}"#[..],
        br#"{"room":{"event":7,"heat":0},"names":true}"#,
        br#"{"room":{"event":7,"heat":4294967295},"names":true}"#,
        br#"{"room":{"event":7,"heat":null},"names":1}"#,
        br#"{"room":{"event":7,"heat":null}}"#,
        br#"{"room":{"event":7,"heat":null},"names":true,"hidden":true}"#,
        br#"{"room":7,"names":true}"#,
        br#"[]"#,
    ] {
        assert!(decode_request::<Read>(body).is_err(), "{}", String::from_utf8_lossy(body));
    }
    for body in [
        &br#"{"count":-1,"riders":null}"#[..],
        br#"{"riders":null}"#,
        br#"{"count":1,"riders":[{"entity":0,"name":"a"}]}"#,
        br#"{"count":1,"riders":[{"entity":2,"name":"a","at":1}]}"#,
        br#"{"count":1,"riders":null,"of":3}"#,
    ] {
        assert!(decode_response::<Read>(body).is_err(), "{}", String::from_utf8_lossy(body));
    }
    let told = |news: &str| format!(r#"{{"chat_riders":{{"room":{{"event":7,"heat":null}},"news":{news}}}}}"#);
    let read = |news: &str| Notification::from_json(told(news).as_bytes());
    assert!(read(r#"{"here":{"named":[],"more":0}}"#).is_ok());
    for bad in [
        r#"{"here":{"named":[],"more":1}}"#,
        r#"{"here":{"named":[],"more":0,"alone":true}}"#,
        r#"{"changed":{"joined":{"named":[],"more":0}}}"#,
        r#"{"changed":{"joined":{"named":[],"more":0},"left":{"named":[],"more":0}}}"#,
        r#"{"gone":{"named":[],"more":0}}"#,
        "null",
    ] {
        assert!(read(bad).is_err(), "{bad}");
    }
}

fn events(n: usize) -> Vec<EventId> {
    (0..n as u32).map(|n| EventId::new(u32::MAX - n).expect("an id")).collect()
}

#[test]
fn a_whole_list_s_counts_fit_in_one_question() {
    let request = RidingRequest { events: events(MAX_EVENTS) };
    let count = |event| EventRiding { event, count: u32::MAX };
    let full = RidingNow { events: events(MAX_EVENTS).into_iter().map(count).collect() };
    let sizes = [fits(&request, Riding::MAX_REQUEST_BYTES), fits(&full, Riding::MAX_RESPONSE_BYTES)];
    assert!(sizes[0] > Riding::MAX_REQUEST_BYTES / 2 && sizes[1] > Riding::MAX_RESPONSE_BYTES / 2, "{sizes:?}");
    round_trip::<Riding>(&request, &full);
    round_trip::<Riding>(&request, &RidingNow::default());
}

#[test]
fn a_list_s_hostile_bodies_are_refused() {
    let request = |events| RidingRequest { events }.validate();
    assert!(request(events(1)).is_ok());
    assert!(request(Vec::new()).is_err() && request(events(MAX_EVENTS + 1)).is_err());
    assert!(request([events(1), events(1)].concat()).is_err(), "one twice");
    let ok = br#"{"events":[7,8]}"#;
    assert!(decode_request::<Riding>(ok).is_ok());
    for body in [
        &br#"{}"#[..],
        br#"{"events":[]}"#,
        br#"{"events":[0]}"#,
        br#"{"events":[-1]}"#,
        br#"{"events":[4294967296]}"#,
        br#"{"events":["7"]}"#,
        br#"{"events":7}"#,
        br#"{"events":[7],"names":true}"#,
    ] {
        assert!(decode_request::<Riding>(body).is_err(), "{}", String::from_utf8_lossy(body));
    }
    let one = |event: u32, count| EventRiding { event: EventId::new(event).expect("an id"), count };
    for (answer, taken) in [
        (vec![one(7, 1), one(8, 3)], true),
        (vec![one(7, 0)], false),
        (vec![one(7, 1), one(7, 2)], false),
        (events(MAX_EVENTS + 1).into_iter().map(|e| one(e.get(), 1)).collect(), false),
    ] {
        assert_eq!(RidingNow { events: answer.clone() }.validate().is_ok(), taken, "{} events", answer.len());
    }
}
