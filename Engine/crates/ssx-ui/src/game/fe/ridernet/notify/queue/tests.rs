use std::collections::BTreeSet;

use ssx_ridernet_proto::DropKey;
use ssx_ridernet_proto::liveevents::{EventId, ScoreId};
use ssx_ridernet_proto::wall::LiveEventFinished;

use super::super::{Data, KIND_BADGE, KIND_PORT, Notification, Notifications, QUEUE_KEPT, Record, word_is};
use super::{Walked, asked};

fn rec(kind: u32, key: u32) -> Record {
    Record::keyed(Notification { kind, ..Notification::default() }, key)
}

fn ids(q: &Notifications) -> Vec<i32> {
    q.queued().iter().map(|r| r.head.id).collect()
}

fn keys(q: &Notifications) -> Vec<u32> {
    q.queued().iter().map(|r| r.time).collect()
}

fn none() -> BTreeSet<u64> {
    BTreeSet::new()
}

#[test]
fn the_add_sorts_unsigned_and_stable() {
    let mut q = Notifications::default();
    for key in [u32::MAX, 0, 5, u32::MAX, 0, 0x8000_0000] {
        assert!(q.add(rec(1, key), &none()));
    }
    assert_eq!(keys(&q), [0, 0, 5, 0x8000_0000, u32::MAX, u32::MAX]);
    assert_eq!(ids(&q), [1, 4, 2, 5, 0, 3], "equal keys in arrival order");
}

#[test]
fn holding_25_the_add_unlinks_the_tail() {
    let mut q = Notifications::default();
    for _ in 0..QUEUE_KEPT {
        q.add(rec(1, 7), &none());
    }
    assert_eq!(q.queued().len(), 24);
    assert!(q.add(rec(1, 100), &none()), "queued, then unlinked as the tail");
    assert_eq!((q.queued().len(), ids(&q).contains(&24)), (24, false), "the largest key goes");
    q.add(rec(1, 3), &none());
    assert_eq!(q.queued().len(), 24);
    assert_eq!(ids(&q).first(), Some(&25), "the smaller key at the head");
    assert!(!ids(&q).contains(&23), "the newest of the equal largest keys goes");
    assert_eq!(ids(&q)[1..], (0..23).collect::<Vec<_>>()[..]);
    q.add(rec(1, 7), &none());
    assert!(!ids(&q).contains(&26), "a new record with the largest key is its own tail");
    for key in [u32::MAX, 0, u32::MAX] {
        q.add(rec(KIND_BADGE, key), &none());
        assert_eq!(q.queued().len(), 24);
    }
    assert_eq!(keys(&q).first(), Some(&0));
}

#[test]
fn a_bracket_record_replaces_its_events_bracket_records() {
    let mut q = Notifications::default();
    let live = |kind, event| Record { data: Data::LiveEvent { event }, ..rec(kind, u32::MAX) };
    q.add(live(0xA, 7), &none());
    q.add(live(0xA, 8), &none());
    q.add(live(9, 7), &none());
    q.add(live(0xA, 7), &none());
    assert_eq!(ids(&q), [1, 2, 3]);
    q.add(live(9, 8), &none());
    assert_eq!(ids(&q), [1, 2, 3, 4], "type 9 removes nothing");
}

#[test]
fn a_hidden_senders_record_is_not_queued() {
    let mut q = Notifications::default();
    let hidden = BTreeSet::from([42u64]);
    let from = |sender, kind| Record { sender, data: Data::LiveEvent { event: 7 }, ..rec(kind, u32::MAX) };
    assert!(q.add(from(0, 0xA), &hidden));
    assert!(!q.add(from(42, 0xA), &hidden));
    assert!(!q.add(from(42, 2), &hidden));
    assert!(q.add(from(43, 2), &hidden));
    assert_eq!(ids(&q), [0, 3], "the hidden one's 0xA removed nothing");
    assert!(!q.add(rec(KIND_BADGE, u32::MAX), &BTreeSet::from([0u64])), "a set holding 0 holds the local ones");
}

fn walk(n: usize, refused: &[i32], times: usize) -> (Vec<i32>, Vec<i32>) {
    let mut q = Notifications::default();
    for key in 0..n {
        q.add(rec(1, key as u32), &none());
    }
    let mut tested = Vec::new();
    let mut notes = Vec::new();
    for _ in 0..times {
        q.cleanup(
            &mut |r| {
                tested.push(r.head.id);
                Ok(!refused.contains(&r.head.id))
            },
            &mut notes,
        );
    }
    (tested, ids(&q))
}

#[test]
fn the_cleanup_walks_from_the_tail_and_skips_after_a_refusal() {
    assert_eq!(walk(5, &[], 1), (vec![4, 3, 2, 1, 0], vec![0, 1, 2, 3, 4]), "all pass: each tested once");
    assert_eq!(walk(5, &[3], 1), (vec![4, 3, 1, 0], vec![0, 1, 2, 4]), "2, before the refused 3, is skipped");
    assert_eq!(walk(5, &[1, 0], 1), (vec![4, 3, 2, 1], vec![0, 2, 3, 4]), "after 1 the walk stands on the head");
    assert_eq!(walk(5, &[0], 1), (vec![4, 3, 2, 1, 0, 4, 3, 2, 1], vec![1, 2, 3, 4]), "the head: again from the tail");
    assert_eq!(walk(5, &[0, 1, 2, 3, 4], 1), (vec![4, 2, 0, 3], vec![1]), "all refused: 1 is never tested");
    assert_eq!(walk(5, &[0, 1, 2, 3, 4], 2).1, Vec::<i32>::new(), "the count's and the publish's cleanups");
    assert_eq!(walk(1, &[0], 1), (vec![0], vec![]), "the only record");
    assert_eq!(walk(0, &[], 1), (vec![], vec![]));
}

#[test]
fn an_untested_record_is_kept() {
    let mut q = Notifications::default();
    for key in 0..3 {
        q.add(rec(1, key), &none());
    }
    let mut notes = Vec::new();
    q.cleanup(&mut |r| if r.head.id == 1 { Err("no input") } else { Ok(r.head.id != 0) }, &mut notes);
    assert_eq!(ids(&q), [1, 2]);
    assert!(notes.iter().any(|n| n.contains("kept untested: no input")), "{notes:?}");
}

#[test]
fn the_type_filter_per_request() {
    let one: Vec<u32> = (0..=0x18).filter(|&k| asked(k, false)).collect();
    assert_eq!(one, [7, 0xE, 0x10, 0x14, 0x17]);
    assert!(asked(KIND_PORT, false));
    assert!((0..=0x18).chain([KIND_PORT]).all(|k| asked(k, true)));
}

#[test]
fn the_publish_shows_the_first_asked_and_unlinks_the_head() {
    let mut q = Notifications::default();
    q.add(rec(1, 0), &none());
    q.add(rec(KIND_BADGE, u32::MAX), &none());
    q.add(rec(1, 5), &none());
    let mut notes = Vec::new();
    let mut publish = |q: &mut Notifications, all| {
        q.publish(all, &mut |_| Ok(true), &mut |r| Ok(r.head.kind != 2), &mut notes).map(|r| r.head.id)
    };
    assert_eq!(publish(&mut q, false), Some(1), "the badge");
    assert_eq!(ids(&q), [2, 1], "the type-1 head unlinked unseen, the badge still queued");
    assert_eq!(publish(&mut q, false), Some(1), "the badge again");
    assert_eq!(ids(&q), [1]);
    assert_eq!(publish(&mut q, false), Some(1));
    assert_eq!(ids(&q), Vec::<i32>::new());
    q.add(rec(1, 0), &none());
    q.add(rec(2, 1), &none());
    assert_eq!(publish(&mut q, false), None, "no asked type: nothing unlinked");
    assert_eq!(ids(&q), [3, 4]);
    assert_eq!(publish(&mut q, true), Some(3), "request 2");
    assert_eq!(publish(&mut q, true), None, "type 2 not selected: the queue as it was");
    assert_eq!(ids(&q), [4]);
}

#[test]
fn the_publish_cleans_up_first() {
    let mut q = Notifications::default();
    q.add(rec(0xE, 0), &none());
    q.add(rec(KIND_BADGE, u32::MAX), &none());
    let mut notes = Vec::new();
    let shown = q.publish(false, &mut |r| Ok(r.head.kind != 0xE), &mut |_| Ok(true), &mut notes);
    assert_eq!(shown.map(|r| r.head.kind), Some(KIND_BADGE));
    assert_eq!(ids(&q), Vec::<i32>::new(), "the pickup refused, the badge the head");
    assert!(notes.iter().any(|n| n.contains("unlinked by 0x82459E20")), "{notes:?}");
}

#[test]
fn the_mark_sets_the_queued_placed_geotags_only() {
    let placed = |drop, key| Record { data: Data::GeotagPlaced { drop, marked: false }, ..rec(0xF, key) };
    let marks = |q: &Notifications| {
        q.queued().iter().map(|r| matches!(r.data, Data::GeotagPlaced { marked: true, .. })).collect::<Vec<_>>()
    };
    let mut q = Notifications::default();
    assert_eq!(q.mark_placed(), 0, "an empty queue");
    q.add(placed(0x51, 1), &none());
    q.add(Record { data: Data::Drop { drop: 0x51, mode: 0 }, ..rec(3, 2) }, &none());
    q.add(placed(0x52, 3), &none());
    q.add(placed(0x53, 4), &none());
    q.current = Some(placed(0x54, 0));
    let mut notes = Vec::new();
    q.cleanup(&mut |r| Ok(!matches!(r.data, Data::GeotagPlaced { drop: 0x53, .. })), &mut notes);
    let shown = q.publish(true, &mut |_| Ok(true), &mut |r| Ok(r.head.kind == 3), &mut notes).expect("shown");
    assert_eq!((shown.head.kind, ids(&q)), (3, vec![1, 2]), "{notes:?}");
    assert_eq!(q.mark_placed(), 1);
    assert_eq!(marks(&q), [false, true]);
    assert_eq!(q.queued()[0].data, Data::Drop { drop: 0x51, mode: 0 }, "type 3 untouched");
    assert_eq!(q.current.as_ref().map(|r| r.data.clone()), Some(Data::GeotagPlaced { drop: 0x54, marked: false }));
    q.add(placed(0x55, 5), &none());
    assert_eq!(q.mark_placed(), 2, "set before or not");
    assert_eq!(marks(&q), [false, true, true]);
}

fn event(id: u32) -> EventId {
    EventId::new(id).expect("an event id")
}

fn joined(id: u32, post: u32, key: u32) -> Record {
    Record { post, data: Data::Joined { event: event(id), unk_sprt: 0 }, ..rec(9, key) }
}

fn finished(id: u32, post: u32, key: u32) -> Record {
    let f = LiveEventFinished { drop: DropKey(0x51), event: event(id), score: ScoreId::Time, earned: 100, bracket: 2 };
    Record { post, data: Data::Finished(f), ..rec(0xB, key) }
}

fn gone(q: &mut Notifications, id: u32, deletes: bool) -> (Vec<String>, usize) {
    let mut steps = Vec::new();
    let unlinked = q.event_gone(event(id), deletes, &mut |s| {
        steps.push(match s {
            Walked::Kept(r) => format!("k{}", r.head.id),
            Walked::Delete(p) => format!("d{}", p.get()),
            Walked::Undeleted(r) => format!("n{}", r.head.id),
            Walked::Unlinked(r) => format!("u{}", r.head.id),
        })
    });
    (steps, unlinked)
}

#[test]
fn the_gone_event_s_walk_deletes_then_unlinks_each_match_in_queue_order() {
    let mut q = Notifications::default();
    q.add(joined(7, 0x70, 1), &none());
    q.add(joined(8, 0x80, 2), &none());
    q.add(finished(7, 0x71, 3), &none());
    q.add(Record { post: 0x72, data: Data::Drop { drop: 7, mode: 1 }, ..rec(3, 4) }, &none());
    q.add(Record { data: Data::LiveEvent { event: 9 }, ..rec(0xA, 5) }, &none());
    q.add(Record { post: 0x73, data: Data::ExploreRecord { drop: 7, board_value: 1, value: 2 }, ..rec(8, 6) }, &none());
    q.add(Record { data: Data::Hint { flag: 8 }, ..rec(0x18, 7) }, &none());
    q.current = Some(joined(7, 0x74, 0));
    let (steps, unlinked) = gone(&mut q, 7, true);
    assert_eq!(steps, ["d112", "u0", "d113", "u2", "d114", "u3", "d115", "u5"]);
    assert_eq!((unlinked, ids(&q)), (4, vec![1, 4, 6]), "the others in their order");
    assert_eq!(q.current.as_ref().map(|r| r.post), Some(0x74), "the shown list +0x7B18 is not walked");
    assert_eq!(gone(&mut q, 0x51, true), (Vec::<String>::new(), 0));
    assert_eq!(ids(&q), [1, 4, 6]);
}

#[test]
fn the_3_02_walk_unlinks_without_deletes() {
    let mut q = Notifications::default();
    q.add(joined(7, 0x70, 1), &none());
    q.add(joined(8, 0x80, 2), &none());
    q.add(finished(7, 0x71, 3), &none());
    assert_eq!(gone(&mut q, 7, false), (vec!["u0".to_string(), "u2".to_string()], 2));
    assert_eq!(ids(&q), [1]);
}

#[test]
fn a_match_without_a_written_post_is_unlinked_without_a_delete() {
    let mut q = Notifications::default();
    q.add(Record { post: 0x70, data: Data::LiveEvent { event: 7 }, ..rec(0xA, 1) }, &none());
    q.add(Record { post: 0x71, data: Data::Hint { flag: 7 }, ..rec(0x18, 2) }, &none());
    q.add(joined(7, u32::MAX, 3), &none());
    q.add(joined(7, 0, 4), &none());
    let (steps, unlinked) = gone(&mut q, 7, true);
    assert_eq!(steps, ["n0", "u0", "n1", "u1", "n2", "u2", "d0", "u3"]);
    assert_eq!((unlinked, ids(&q)), (4, vec![]));
}

#[test]
fn a_record_with_an_unwritten_word_is_kept() {
    let text = |body: &str, key| Record { post: 0x60 + key, data: Data::Text { body: body.into() }, ..rec(1, key) };
    let mut q = Notifications::default();
    q.add(rec(0xE, 1), &none());
    q.add(Record { data: Data::GeotagPlaced { drop: 7, marked: true }, ..rec(0xF, 2) }, &none());
    q.add(Record { data: Data::GeotagPlaced { drop: 7, marked: false }, ..rec(0xF, 3) }, &none());
    q.add(text("\u{1}", 4), &none());
    q.add(text("\u{0}\u{0}\u{1}", 5), &none());
    q.add(text("\u{0}\u{0}\u{0}\u{1}", 6), &none());
    q.add(text("ab", 7), &none());
    q.add(Record { data: Data::None, ..rec(KIND_PORT, 8) }, &none());
    let id = 0x0100_0000;
    let (steps, unlinked) = gone(&mut q, id, true);
    assert_eq!(steps, ["k0", "k1", "k3", "k7"], "type 0xF 0 and the bodies 00…, \"ab\" differ");
    assert_eq!((unlinked, ids(&q).len()), (0, 8));
    let whole = text("\u{0}\u{0}\u{7}", 9);
    assert_eq!(whole.word(), [Some(0), None, None, None], "the copy stops at the first NUL");
    let abc = text("\u{1}\u{2}\u{3}", 9);
    assert_eq!(abc.word(), [Some(1), Some(2), Some(3), Some(0)]);
    q.add(abc, &none());
    let (steps, unlinked) = gone(&mut q, 0x0102_0300, true);
    assert_eq!((steps, unlinked), (vec!["k0".to_string(), "k1".into(), "k7".into(), "d105".into(), "u8".into()], 1));
}

#[test]
fn a_word_is_an_id_only_when_all_its_bytes_are_written() {
    assert_eq!(word_is([Some(0), Some(0), Some(0), Some(7)], 7), Some(true));
    assert_eq!(word_is([Some(0), Some(0), Some(1), Some(7)], 7), Some(false));
    assert_eq!(word_is([Some(0), None, None, None], 7), None);
    assert_eq!(word_is([Some(1), None, None, None], 7), Some(false));
    assert_eq!(word_is([None; 4], 7), None);
}

#[test]
fn a_removed_event_takes_its_running_event_records_out() {
    let mut q = Notifications::default();
    q.add(joined(7, 0x70, 1), &none());
    q.add(finished(7, 0x71, 2), &none());
    q.add(Record { data: Data::LiveEvent { event: 7 }, ..rec(0xA, 3) }, &none());
    q.add(Record { post: 0x72, data: Data::Drop { drop: 7, mode: 0 }, ..rec(2, 4) }, &none());
    q.add(joined(8, 0x80, 5), &none());
    q.current = Some(joined(7, 0x74, 0));
    let removed: Vec<i32> = q.event_removed(event(7)).iter().map(|r| r.head.id).collect();
    assert_eq!((removed, ids(&q)), (vec![0, 2], vec![1, 3, 4]));
    assert!(q.current.is_some());
    assert!(q.event_removed(event(9)).is_empty());
}
