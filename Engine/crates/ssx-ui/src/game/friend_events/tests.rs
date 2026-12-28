use ssx_ridernet_proto::friend_events::{FriendEvent, REPORT_PATH};
use ssx_ridernet_proto::testkit::Scripted;
use ssx_ridernet_proto::{Empty, OnlineError};

use super::*;

fn id(n: u64) -> EntityId {
    EntityId::new(n).expect("an id")
}

fn event(n: u32) -> Option<EventId> {
    EventId::new(n)
}

fn session(connection: u64) -> Option<Session> {
    Some(Session { me: id(5), connection })
}

fn sent(online: &Scripted) -> Vec<(Option<u32>, bool)> {
    let one = |k| {
        let r = online.sent_request::<Report>(k).expect("sent").expect("decodes");
        (r.event.map(EventId::get), r.shown)
    };
    (0..online.sent().len()).map(one).collect()
}

fn run(r: &mut Reporter, online: &mut Scripted, s: Option<Session>, shown: bool, e: Option<EventId>, seconds: f32) {
    for _ in 0..(seconds * 10.0).round() as usize {
        let before = online.sent().len();
        r.update(0.1, online, s, shown, e);
        if online.sent().len() > before {
            online.answer::<Report>(&Empty {}, 0).unwrap();
        }
    }
}

#[test]
fn the_event_is_told_once_it_settled_and_again_every_minute() {
    let (mut r, mut online) = (Reporter::default(), Scripted::new());
    online.answer::<Report>(&Empty {}, 0).unwrap();
    run(&mut r, &mut online, None, true, event(7), 5.0);
    assert!(sent(&online).is_empty(), "no session");
    run(&mut r, &mut online, session(1), true, None, 5.0);
    assert_eq!(sent(&online), [(None, true)]);
    for e in [7, 8] {
        run(&mut r, &mut online, session(1), true, event(e), 1.0);
    }
    run(&mut r, &mut online, session(1), true, event(9), 5.0);
    assert_eq!(sent(&online)[1..], [(Some(9), true)]);
    run(&mut r, &mut online, session(1), true, event(9), 60.0);
    assert_eq!(sent(&online)[2..], [(Some(9), true)], "again after a minute");
    run(&mut r, &mut online, session(1), true, None, 90.0);
    assert_eq!(sent(&online)[3..], [(None, true)], "left; outside an event nothing repeats");
    run(&mut r, &mut online, session(2), true, None, 5.0);
    assert_eq!(sent(&online)[4..], [(None, true)], "a new connection");
}

#[test]
fn the_option_off_takes_the_event_back_at_once() {
    let (mut r, mut online) = (Reporter::default(), Scripted::new());
    online.answer::<Report>(&Empty {}, 0).unwrap();
    run(&mut r, &mut online, session(1), true, event(7), 4.0);
    run(&mut r, &mut online, session(1), false, event(7), 0.5);
    assert_eq!(sent(&online).last(), Some(&(None, false)));
    let before = online.sent().len();
    run(&mut r, &mut online, session(1), false, event(8), 120.0);
    assert_eq!(online.sent().len(), before, "a hidden player's events are not told");
}

#[test]
fn a_failed_report_is_sent_again_after_its_wait() {
    let (mut r, mut online) = (Reporter::default(), Scripted::new());
    online.fail(REPORT_PATH, OnlineError::TimedOut, 0);
    r.update(0.1, &mut online, session(1), true, None);
    assert!(r.update(0.1, &mut online, session(1), true, None).is_some(), "the failure is told");
    r.update(RETRY_S - 1.0, &mut online, session(1), true, None);
    assert_eq!(online.sent().len(), 1);
    r.update(1.0, &mut online, session(1), true, None);
    assert_eq!(online.sent().len(), 2);
}

#[test]
fn the_friends_events_are_read_while_wanted_and_dropped_after() {
    let (mut r, mut online) = (Reader::default(), Scripted::new());
    assert!(!r.update(1.0, &mut online, Some(id(5)), false).changed && online.sent().is_empty(), "not wanted");
    let answer = |friends: &[u64]| FriendEvents {
        friends: friends.iter().map(|&f| FriendEvent { friend: id(f), event: None }).collect(),
        events: Vec::new(),
    };
    online.answer::<Read>(&answer(&[8, 9]), 0).unwrap();
    r.update(0.1, &mut online, Some(id(5)), true);
    assert!(r.update(0.1, &mut online, Some(id(5)), true).changed);
    assert_eq!(r.friends.keys().map(|e| e.get()).collect::<Vec<_>>(), [8, 9]);
    online.answer::<Read>(&answer(&[8, 9]), 0).unwrap();
    assert!(!r.update(READ_S, &mut online, Some(id(5)), true).changed);
    assert!(!r.update(0.1, &mut online, Some(id(5)), true).changed);
    assert_eq!(online.sent().len(), 2);
    online.answer::<Read>(&answer(&[8]), 0).unwrap();
    r.update(READ_S, &mut online, Some(id(5)), true);
    assert!(r.update(0.1, &mut online, Some(id(5)), false).changed && r.friends.is_empty());
    assert!(r.friends.is_empty());
}
