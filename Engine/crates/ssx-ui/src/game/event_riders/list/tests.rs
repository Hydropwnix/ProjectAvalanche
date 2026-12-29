use ssx_ridernet_proto::error::ErrorAnswer;
use ssx_ridernet_proto::event_riders::EventRiding;
use ssx_ridernet_proto::testkit::Scripted;
use ssx_ridernet_proto::{Endpoint, EntityId};

use super::*;

fn id(event: u32) -> EventId {
    EventId::new(event).expect("an id")
}

fn ids(events: std::ops::RangeInclusive<u32>) -> Vec<EventId> {
    events.map(id).collect()
}

fn session(connection: u64) -> Option<Session> {
    Some(Session { me: EntityId::new(5).expect("an id"), connection })
}

fn riding(counts: &[(u32, u32)]) -> RidingNow {
    RidingNow { events: counts.iter().map(|&(event, count)| EventRiding { event: id(event), count }).collect() }
}

fn asked(online: &Scripted) -> Vec<usize> {
    let one = |k| online.sent_request::<Riding>(k).expect("sent").expect("decodes").events.len();
    (0..online.sent().len()).map(one).collect()
}

fn run(r: &mut ListReader, online: &mut Scripted, list: &[EventId], counts: &[(u32, u32)], seconds: f32) -> usize {
    let mut changed = 0;
    for _ in 0..(seconds * 10.0).round() as usize {
        let before = online.sent().len();
        changed += usize::from(r.update(0.1, online, session(1), list.to_vec()).changed);
        if online.sent().len() > before {
            online.answer::<Riding>(&riding(counts), 0).expect("an answer");
        }
    }
    changed
}

pub(crate) fn read(counts: &[(u32, u32)]) -> ListReader {
    let (mut r, mut online) = (ListReader::default(), Scripted::new());
    online.answer::<Riding>(&riding(counts), 0).expect("an answer");
    let list: Vec<EventId> = counts.iter().map(|&(event, _)| id(event)).collect();
    run(&mut r, &mut online, &list, counts, 2.0);
    r
}

#[test]
fn a_list_is_read_as_it_opens_as_events_come_and_every_half_minute() {
    let (mut r, mut online) = (ListReader::default(), Scripted::new());
    online.answer::<Riding>(&riding(&[(2, 3)]), 0).expect("an answer");
    assert_eq!(run(&mut r, &mut online, &[], &[], 60.0), 0);
    assert!(online.sent().is_empty(), "no list, no question");
    for last in [64, 128, 192] {
        run(&mut r, &mut online, &ids(1..=last), &[(2, 3)], 0.3);
    }
    assert_eq!(run(&mut r, &mut online, &ids(1..=256), &[(2, 3)], 2.0), 1);
    assert_eq!((asked(&online), r.of(id(2)), r.of(id(1))), (vec![256], Some(3), None));
    assert_eq!(run(&mut r, &mut online, &ids(2..=256), &[(2, 3)], 60.0), 0);
    assert_eq!(asked(&online), [256, 255, 255]);
    let mut online = Scripted::new();
    online.answer::<Riding>(&riding(&[(2, 3), (257, 1)]), 0).expect("an answer");
    assert_eq!(run(&mut r, &mut online, &ids(2..=257), &[(2, 3)], 1.0), 1);
    assert_eq!((asked(&online), r.of(id(257))), (vec![256], Some(1)));
    run(&mut r, &mut online, &[], &[], 5.0);
    assert_eq!(r.of(id(2)), Some(3));
    run(&mut r, &mut online, &ids(2..=257), &[], 1.0);
    assert_eq!(asked(&online).len(), 1);
    assert_eq!(run(&mut r, &mut online, &[], &[], 40.0), 1);
    assert_eq!((asked(&online).len(), r.of(id(2))), (1, None));
}

#[test]
fn lists_opened_one_after_another_stay_within_the_service_s_rate() {
    let (mut r, mut online) = (ListReader::default(), Scripted::new());
    online.answer::<Riding>(&riding(&[]), 0).expect("an answer");
    for n in 0..100 {
        run(&mut r, &mut online, &ids(n * 10 + 1..=n * 10 + 5), &[], 1.0);
    }
    let reads = asked(&online).len();
    assert!((12..=14).contains(&reads), "{reads} in 100 s: 4 at once, then one in 10 s");
    let mut r = ListReader::default();
    let mut online = Scripted::new();
    online.answer::<Riding>(&riding(&[(300, 9)]), 0).expect("an answer");
    run(&mut r, &mut online, &ids(1..=300), &[], 1.0);
    assert_eq!((asked(&online), r.of(id(300))), (vec![256], None), "an event not asked for has no number");
}

#[test]
fn a_failure_leaves_no_old_number_and_an_older_service_is_asked_once() {
    let mut r = read(&[(2, 3)]);
    assert_eq!(r.of(id(2)), Some(3));
    let mut online = Scripted::new();
    online.fail(Riding::PATH, OnlineError::TimedOut, 0);
    let (mut failed, mut changed) = (0, 0);
    for _ in 0..350 {
        let told = r.update(0.1, &mut online, session(1), ids(2..=2));
        failed += usize::from(told.failed.is_some());
        changed += usize::from(told.changed);
    }
    assert_eq!((failed, changed, r.of(id(2))), (1, 1, None));
    let mut online = Scripted::new();
    online.fail(Riding::PATH, OnlineError::Refused(ErrorAnswer::new(Refusal::NotFound, "")), 0);
    for k in 0..1_000 {
        r.update(0.1, &mut online, session(2), ids(2..=2 + k / 100));
    }
    assert_eq!(online.sent().len(), 1);
    for _ in 0..10 {
        r.update(0.1, &mut online, session(3), ids(2..=2));
    }
    assert_eq!(online.sent().len(), 2, "a new connection asks again");
    let mut r = read(&[(2, 3)]);
    let mut online = Scripted::new();
    assert!(r.update(0.1, &mut online, None, ids(2..=2)).changed && r.of(id(2)).is_none());
    for _ in 0..1_000 {
        r.update(0.1, &mut online, None, ids(2..=2));
    }
    assert!(online.sent().is_empty());
}
