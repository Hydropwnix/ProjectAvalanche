use ssx_ridernet_proto::AccountName;

use super::*;

fn who(id: u64) -> EntityId {
    EntityId::new(id).expect("an id")
}

fn person(id: u64) -> Person {
    Person { entity: who(id), name: AccountName::try_from(format!("P{id}")).expect("a name") }
}

pub(crate) fn kept(number: u64, channel: Channel, from: u64, at: f64, card: Option<u32>) -> Kept {
    Kept {
        line: Line {
            channel: Some(channel),
            name: format!("P{from}"),
            text: format!("line {number}"),
            from: Some(from.to_be_bytes()),
            who: Some(person(from)),
            own: false,
            at,
            room: None,
            masked: None,
            riders: None,
        },
        info: Info { number, partner: None, card: card.and_then(EventId::new) },
    }
}

fn numbers(s: &Social) -> Vec<u64> {
    s.lines.iter().map(|k| k.info.number).collect()
}

#[test]
fn lines_are_kept_once_in_their_order_each_channel_by_itself() {
    let mut s = Social::default();
    for number in [5, 3, 5, 9] {
        s.keep(kept(number, Channel::Global, 1, number as f64, None));
    }
    assert!(!s.keep(kept(9, Channel::Global, 1, 99.0, None)), "an answer repeats what was pushed");
    assert_eq!(numbers(&s), [3, 5, 9]);
    s.keep(kept(4, Channel::Global, 1, 50.0, None));
    assert_eq!((numbers(&s), s.lines[1].line.at), (vec![3, 4, 5, 9], 5.0));
    s.keep(kept(6, Channel::Whisper, 2, 6.0, None));
    for number in 100..300 {
        s.keep(kept(number, Channel::Global, 1, 100.0, None));
    }
    assert_eq!(s.lines.len(), KEPT + 1, "a busy room pushes no whisper out");
    assert!(numbers(&s).contains(&6));
    s.remove(299);
    assert!(!numbers(&s).contains(&299));
    s.global = true;
    s.leave_global();
    assert_eq!((numbers(&s), s.global), (vec![6], false));
}

#[test]
fn a_line_of_every_channel_is_kept_with_what_the_filter_shows() {
    let mut s = Social::default();
    for (number, channel) in [(1, Channel::Global), (2, Channel::Friends), (3, Channel::Whisper)] {
        let mut said = kept(number, channel, 1, 0.0, None);
        said.line.text = "fuck, nice line".into();
        s.keep(said);
    }
    assert_eq!(s.lines.len(), 3);
    for k in &s.lines {
        assert_eq!((k.line.shown(true), k.line.shown(false)), ("****, nice line", "fuck, nice line"));
        assert_eq!(k.line.text, "fuck, nice line");
    }
}

#[test]
fn unread_lines_are_counted_until_their_channel_is_read() {
    let mut s = Social::default();
    for channel in [Channel::Global, Channel::Global, Channel::Friends, Channel::Whisper, Channel::Event] {
        s.count_unread(channel, false);
    }
    assert_eq!((s.unread.total(), s.unread.count(Channel::Global), s.unread.count(Channel::Event)), (4, 2, 0));
    assert!(s.read(Some(Channel::Event)), "a whisper is read in every channel");
    assert_eq!((s.unread.count(Channel::Whisper), s.unread.total()), (0, 3));
    assert!(s.read(Some(Channel::Global)) && !s.read(Some(Channel::Global)));
    assert_eq!(s.unread.total(), 1);
}

#[test]
fn a_blocked_and_a_muted_player_are_hidden_and_outlast_the_option() {
    let mut s = Social { on: true, ..Social::default() };
    let key = |id: u64| id.to_be_bytes();
    s.blocked.push(ListMember { entity: who(2), name: person(2).name });
    assert!(s.toggle_mute(key(3)));
    assert_eq!([1, 2, 3].map(|id| s.hides(&key(id))), [false, true, true]);
    assert!(s.blocks(who(2)) && !s.blocks(who(3)));
    s.keep(kept(1, Channel::Global, 1, 0.0, None));
    s.close();
    assert_eq!((s.on, s.lines.len(), s.hides(&key(2)), s.hides(&key(3))), (false, 0, true, true));
    assert!(!s.toggle_mute(key(3)) && !s.hides(&key(3)));
    s.clear();
    assert!(!s.hides(&key(2)), "another account");
    assert!(account([0; 8]).is_none(), "no account has the id 0");
}

#[test]
fn a_whispers_channel_comes_with_a_partner() {
    let mut s = Social { on: true, global: true, friends: true, whispers: true, ..Social::default() };
    assert_eq!(s.channels(), [Channel::Global, Channel::Friends]);
    s.partner = Some(Partner { member: MemberId::Entity(who(2)), name: "P2".into() });
    assert_eq!(s.channels(), [Channel::Global, Channel::Friends, Channel::Whisper]);
    (s.whispers, s.global) = (false, false);
    assert_eq!(s.channels(), [Channel::Friends]);
}

#[test]
fn cards_are_read_again_while_their_lines_are_kept() {
    let mut s = Social::default();
    let id = |n| EventId::new(n).expect("an id");
    let data = |n| crate::game::liveevents::tests::event_data(n, 1, 9_999);
    for n in 1..=12u32 {
        s.keep(kept(u64::from(n), Channel::Global, 1, 0.0, Some(n)));
        s.card(data(n));
    }
    let due = s.cards_due(20.0);
    assert_eq!((due.len(), due.first()), (MAX_CARDS, Some(&id(12))), "the newest, the request's most");
    assert!(s.cards_due(34.9).is_empty() && !s.cards_due(35.0).is_empty(), "every 15 s");
    s.cards_answered(&[id(12), id(11)], CardsAnswer { open: vec![data(12), data(77)], full: vec![id(12)] });
    let state = |s: &Social, n| s.cards.get(&id(n)).map(|c| (c.open, c.full));
    assert_eq!((state(&s, 12), state(&s, 11), state(&s, 77)), (Some((true, true)), Some((false, false)), None));
    assert!(!s.cards_due(60.0).contains(&id(11)), "an event that is over is not asked for again");
    s.remove(12);
    assert_eq!(state(&s, 12), None, "its line is gone");
}

#[test]
fn only_an_own_running_public_event_is_shared() {
    use crate::game::liveevents::cache::Entry;
    let new = Entry::new(EventId::new(1).expect("an id"));
    let mine = Entry { name: "ann".into(), degs: 3, ends_at: 100, created: true, ..new };
    assert!(mine.public, "as the create leaves it");
    for public in [true, false] {
        assert!(shareable(&Entry { public, ..mine.clone() }, "ann", 99));
    }
    assert!(!shareable(&mine, "ann", 100), "over");
    assert!(!shareable(&mine, "bob", 99), "another's");
    for degs in 0..3 {
        assert!(!shareable(&Entry { degs, ..mine.clone() }, "ann", 99), "not open to everyone");
    }
}

#[test]
fn the_unread_cards_of_the_global_room_are_counted_apart() {
    let mut s = Social::default();
    for channel in [Channel::Global, Channel::Friends, Channel::Whisper] {
        s.count_unread(channel, true);
    }
    s.count_unread(Channel::Global, false);
    let (shown, hidden) = (s.unread.seen(true), s.unread.seen(false));
    assert_eq!((shown.count(Channel::Global), shown.total()), (2, 4));
    assert_eq!((hidden.count(Channel::Global), hidden.count(Channel::Friends), hidden.total()), (1, 1, 3));
    assert!(s.read(Some(Channel::Global)));
    assert_eq!((s.unread.seen(true).count(Channel::Global), s.unread.cards), (0, 0));
}
