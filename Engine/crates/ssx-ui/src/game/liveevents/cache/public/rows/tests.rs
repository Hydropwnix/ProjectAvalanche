use ssx_ridernet_proto::liveevents::{EventData, EventId, Network};
use ssx_ridernet_proto::public_events::PublicPageAnswer;

use super::super::tests::data;
use super::{AHEAD, Focus, Rows};

fn id(event: u32) -> EventId {
    EventId::new(event).expect("an id")
}

fn page(events: impl IntoIterator<Item = u32>, more: bool) -> PublicPageAnswer {
    let events: Vec<EventData> = events.into_iter().map(|e| data(e, 0x50, Network::Public)).collect();
    PublicPageAnswer { events, more }
}

fn shown(rows: &Rows) -> Vec<u32> {
    rows.shown().map(|(e, _)| e.get()).collect()
}

fn walked(from: u32, to: u32) -> Vec<u32> {
    (to..=from).rev().collect()
}

#[test]
fn the_next_page_is_due_when_the_highlight_comes_near_the_end() {
    let mut r = Rows::new(0x50, Vec::new());
    assert_eq!(r.wants(), Some(None), "the newest first");
    assert!(r.put(None, &page(walked(100, 69), true)).is_empty());
    assert_eq!(r.wants(), None, "32 rows, the first highlighted");
    r.focus(Focus::Event(id(69 + AHEAD as u32)));
    assert_eq!(r.wants(), None);
    r.focus(Focus::Event(id(68 + AHEAD as u32)));
    assert_eq!(r.wants(), Some(Some(id(69))));
    r.put(Some(id(69)), &page(walked(68, 37), true));
    assert_eq!(shown(&r), walked(100, 37));
    assert_eq!(r.wants(), None);
    r.focus(Focus::Event(id(37)));
    r.put(Some(id(37)), &page(walked(36, 30), false));
    assert_eq!(shown(&r), walked(100, 30));
    r.focus(Focus::Event(id(30)));
    assert_eq!(r.wants(), None, "the end is known");
}

#[test]
fn behind_the_rows_a_page_is_loaded_a_move() {
    let mut r = Rows::new(0x50, Vec::new());
    r.put(None, &page(walked(100, 69), true));
    r.focus(Focus::End);
    assert_eq!(r.wants(), Some(Some(id(69))));
    r.focus(Focus::End);
    r.put(Some(id(69)), &page(walked(68, 37), true));
    assert_eq!(r.wants(), None, "the player did not move");
    r.focus(Focus::Event(id(37)));
    r.focus(Focus::End);
    assert_eq!(r.wants(), Some(Some(id(37))));
}

#[test]
fn the_newest_page_joins_the_rows_or_leaves_a_gap() {
    let mut r = Rows::new(0x50, Vec::new());
    r.put(None, &page(walked(100, 69), true));
    r.focus(Focus::Event(id(80)));
    r.reopen();
    assert_eq!(r.wants(), Some(None));
    let newest: Vec<u32> = walked(102, 70).into_iter().filter(|e| *e != 95).collect();
    assert_eq!(r.put(None, &page(newest, true)), [id(95)], "to be checked");
    let all: Vec<u32> = walked(102, 69).into_iter().filter(|e| *e != 95).collect();
    assert_eq!(shown(&r), all);
    r.focus(Focus::Event(id(88)));
    assert_eq!(r.wants(), None, "no gap where the page met the rows");
    r.reopen();
    r.put(None, &page(walked(200, 169), true));
    r.focus(Focus::Event(id(169)));
    assert_eq!(r.wants(), Some(Some(id(169))), "the gap between the new page and the old rows");
    r.put(Some(id(169)), &page(walked(168, 137), true));
    assert_eq!(shown(&r), [walked(200, 137), all].concat());
}

#[test]
fn a_row_without_its_entry_is_asked_by_its_page() {
    let mut r = Rows::new(0x50, Vec::new());
    r.put(None, &page(walked(100, 69), true));
    r.focus(Focus::Event(id(69)));
    r.put(Some(id(69)), &page(walked(68, 37), true));
    r.miss(id(100));
    r.miss(id(99));
    r.miss(id(42));
    assert_eq!(r.wants(), None, "far from both");
    r.focus(Focus::Event(id(95)));
    assert_eq!(r.wants(), Some(None), "the newest page has both");
    r.put(None, &page(walked(100, 69), true));
    assert_eq!((r.wants(), shown(&r)), (None, walked(100, 37)));
    r.miss(id(90));
    r.focus(Focus::Event(id(88)));
    assert_eq!(r.wants(), Some(Some(id(91))), "the page below the row before it");
    r.put(Some(id(91)), &page(walked(90, 59), true));
    assert_eq!((r.wants(), shown(&r)), (None, walked(100, 37)));
    r.focus(Focus::Event(id(60)));
    assert_eq!(r.wants(), None, "nothing new is due behind the pages");
    r.focus(Focus::Event(id(50)));
    assert_eq!(r.wants(), Some(Some(id(43))));
}

#[test]
fn an_ended_row_leaves_its_gap() {
    let mut r = Rows::new(0x50, Vec::new());
    r.put(None, &page(walked(100, 69), true));
    r.focus(Focus::Event(id(72)));
    assert!(r.remove(id(69)) && !r.remove(id(69)));
    assert_eq!(r.wants(), Some(Some(id(70))));
    r.remove(id(70));
    r.put(Some(id(70)), &page(walked(68, 60), false));
    assert_eq!(shown(&r), [walked(100, 71), walked(68, 60)].concat());
    assert_eq!(r.wants(), None);
    assert!(!r.end(4_999) && r.end(5_000));
    assert!(shown(&r).is_empty());
}

#[test]
fn any_page_leaves_the_rows_in_order() {
    let mut x = 7u32;
    let mut next = |n: u32| {
        x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (x >> 16) % n
    };
    let mut r = Rows::new(0x50, Vec::new());
    for _ in 0..2_000 {
        let before = (next(4) != 0).then(|| 2 + next(300));
        let below = before.unwrap_or(301);
        let events: Vec<u32> = (1..below).rev().filter(|_| next(3) == 0).take(32).collect();
        let more = !events.is_empty() && next(2) == 0;
        r.put(before.map(id), &page(events, more));
        match next(4) {
            0 => r.miss(id(1 + next(300))),
            1 => drop(r.remove(id(1 + next(300)))),
            2 => r.focus(Focus::Event(id(1 + next(300)))),
            _ => r.focus(Focus::End),
        }
        assert!(shown(&r).is_sorted_by(|a, b| a > b));
        r.wants();
    }
}
