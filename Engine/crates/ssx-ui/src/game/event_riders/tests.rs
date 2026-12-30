use ssx_ridernet_proto::error::ErrorAnswer;
use ssx_ridernet_proto::event_riders::READ_PATH;
use ssx_ridernet_proto::liveevents::EventId;
use ssx_ridernet_proto::social::Person;
use ssx_ridernet_proto::testkit::Scripted;
use ssx_ridernet_proto::{AccountName, EntityId};

use super::*;

fn room(event: u32) -> Room {
    Room { event: EventId::new(event).expect("an id"), heat: None }
}

#[cfg(feature = "net")]
pub(crate) fn told(room: Room, count: u32, riders: Vec<Person>) -> Reader {
    Reader { now: Some((room, RidersNow { count, riders: Some(riders) })), ..Reader::default() }
}

fn session(connection: u64) -> Option<Session> {
    Some(Session { me: EntityId::new(5).expect("an id"), connection })
}

fn shows(event: u32, names: bool) -> Option<Wanted> {
    Some(Wanted { room: room(event), names })
}

fn riders(names: &[&str]) -> RidersNow {
    let person = |(k, name): (usize, &&str)| Person {
        entity: EntityId::new(10 + k as u64).expect("an id"),
        name: AccountName::try_from((*name).to_string()).expect("a name"),
    };
    let riders: Vec<Person> = names.iter().enumerate().map(person).collect();
    RidersNow { count: riders.len() as u32, riders: Some(riders) }
}

fn asked(online: &Scripted) -> Vec<(u32, bool)> {
    let one = |k| {
        let r = online.sent_request::<Read>(k).expect("sent").expect("decodes");
        (r.room.event.get(), r.names)
    };
    (0..online.sent().len()).map(one).collect()
}

fn run(r: &mut Reader, online: &mut Scripted, w: Option<Wanted>, answer: &RidersNow, seconds: f32) -> bool {
    let mut changed = false;
    for _ in 0..(seconds * 10.0).round() as usize {
        let before = online.sent().len();
        changed |= r.update(0.1, online, session(1), w).changed;
        if online.sent().len() > before {
            online.answer::<Read>(answer, 0).expect("an answer");
        }
    }
    changed
}

#[test]
fn a_room_is_read_while_it_is_shown() {
    let (mut r, mut online) = (Reader::default(), Scripted::new());
    let two = riders(&["bob", "carol"]);
    online.answer::<Read>(&two, 0).expect("an answer");
    assert!(!run(&mut r, &mut online, None, &two, 30.0) && asked(&online).is_empty(), "nothing shows it");
    for event in [1, 2, 3] {
        run(&mut r, &mut online, shows(event, false), &two, 0.3);
    }
    assert!(run(&mut r, &mut online, shows(4, false), &two, 1.0));
    let first = vec![(1, false), (4, false)];
    assert_eq!((asked(&online), r.of(room(4)), r.of(room(3))), (first, Some(&two), None));
    assert!(!run(&mut r, &mut online, shows(4, false), &two, 2.0 * READ_S));
    assert_eq!(asked(&online).len(), 4);
    run(&mut r, &mut online, shows(4, true), &two, LEAST_S);
    assert_eq!((asked(&online).last(), r.of(room(4))), (Some(&(4, true)), Some(&two)));
    let sent = online.sent().len();
    assert!(run(&mut r, &mut online, None, &two, 60.0));
    assert_eq!((online.sent().len(), r.of(room(4))), (sent, None));
}

#[test]
fn news_of_the_room_reads_it_again_within_the_service_s_rate() {
    let (mut r, mut online) = (Reader::default(), Scripted::new());
    let one = riders(&["bob"]);
    online.answer::<Read>(&one, 0).expect("an answer");
    run(&mut r, &mut online, shows(4, true), &one, 1.0);
    for _ in 0..100 {
        r.stale();
        run(&mut r, &mut online, shows(4, true), &one, 0.1);
    }
    let reads = asked(&online).len();
    assert!((5..=6).contains(&reads), "{reads} in 11 s");
}

#[test]
fn a_failure_leaves_no_old_number_and_an_older_service_is_asked_once() {
    let (mut r, mut online) = (Reader::default(), Scripted::new());
    let one = riders(&["bob"]);
    online.answer::<Read>(&one, 0).expect("an answer");
    run(&mut r, &mut online, shows(4, true), &one, 1.0);
    let mut online = Scripted::new();
    online.fail(READ_PATH, OnlineError::TimedOut, 0);
    let mut failed = false;
    for _ in 0..110 {
        failed |= r.update(0.1, &mut online, session(1), shows(4, true)).failed.is_some();
    }
    assert!(failed && r.of(room(4)).is_none());
    let mut online = Scripted::new();
    let gone = ErrorAnswer::new(Refusal::NotFound, "");
    online.fail(READ_PATH, OnlineError::Refused(gone), 0);
    for _ in 0..1_000 {
        r.update(0.1, &mut online, session(2), shows(4, true));
    }
    assert_eq!(online.sent().len(), 1);
    for _ in 0..10 {
        r.update(0.1, &mut online, session(3), shows(4, true));
    }
    assert_eq!(online.sent().len(), 2, "a new connection asks again");
}
