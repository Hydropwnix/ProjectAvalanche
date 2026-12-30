use super::*;
use crate::game::event_riders::said::{Said, What};

fn news(what: What, names: &[u8]) -> Said {
    Said::new(what, names.iter().map(|&n| (format!("P{n}"), [n; 8])).collect(), 0)
}

fn front_end() -> FrontEnd {
    let mut fe = FrontEnd::without_data(ssx_assets::career::CareerDb::default());
    fe.ava.session.begin("loopback", Some(4));
    fe
}

fn rows_of(fe: &FrontEnd, view: View, count: usize) -> Vec<String> {
    let how = rows::How { times: false, filter: true };
    let shown = rows::visible(&rows::of_view(rows::read(fe), view), view, (count, 100.0), 0, 10.0, how);
    let text = |r: Row| r.riders.map_or(r.text, |s| format!("{:?} {}", s.what, s.named.len()));
    shown.into_iter().map(text).collect()
}

#[test]
fn over_a_ride_they_take_two_of_the_four_rows() {
    let mut fe = front_end();
    let chat = &mut fe.ava.session.chat;
    chat.keep(line("P1", "one", Some(1), 0.0));
    chat.keep(line("P2", "two", Some(2), 0.5));
    chat.riders(Channel::Server, news(What::Alone, &[]), 1.0);
    chat.riders(Channel::Server, news(What::Joined, &[1]), 2.0);
    chat.riders(Channel::Server, news(What::Joined, &[2, 3]), 3.0);
    chat.riders(Channel::Server, news(What::Left, &[2]), 4.0);
    let ride = View::Ride(RideLines::Off);
    assert_eq!(rows_of(&fe, ride, IDLE_ROWS), ["one", "two", "Joined 2", "Left 1"]);
    let open = View::Open(Some(Channel::Server));
    assert_eq!(rows_of(&fe, open, ROWS), ["one", "two", "Alone 0", "Joined 1", "Joined 2", "Left 1"]);
    assert!(rows_of(&fe, View::Open(Some(Channel::Global)), ROWS).is_empty());
    assert!(rows::read(&fe).iter().filter(|(l, _)| l.riders.is_some()).all(|(l, i)| rows::id(l, *i).is_none()));
    fe.ava.session.toggle_mute([2; 8]);
    assert_eq!(rows_of(&fe, open, ROWS), ["one", "Alone 0", "Joined 1", "Joined 2"]);
    fe.ava.options.kept.chat.joins = false;
    assert_eq!(rows_of(&fe, open, ROWS), ["one"]);
    fe.ava.options.kept.chat.joins = true;
    assert_eq!(rows_of(&fe, open, ROWS).len(), 4);
}

#[test]
fn they_never_push_out_what_the_players_wrote() {
    let mut fe = front_end();
    let chat = &mut fe.ava.session.chat;
    for n in 0..60 {
        chat.keep(line("P1", &format!("line {n}"), Some(1), f64::from(n)));
    }
    chat.riders(Channel::Server, news(What::Here, &[1]), 60.0);
    for n in 0..500_u16 {
        chat.riders(Channel::Server, news(What::Joined, &[(n % 200) as u8]), 61.0);
    }
    let riders = chat.lines.iter().filter(|l| l.riders.is_some()).count();
    assert_eq!((riders, chat.lines.len()), (RIDERS_KEPT, 60 + RIDERS_KEPT));
    chat.riders(Channel::Server, news(What::Here, &[1]), 70.0);
    chat.riders(Channel::Server, news(What::Alone, &[]), 80.0);
    let there = |l: &&Line| l.riders.as_ref().is_some_and(|s| matches!(s.what, What::Here | What::Alone));
    assert_eq!(chat.lines.iter().filter(there).count(), 1);
}

#[test]
fn the_row_s_text_is_made_as_it_is_shown() {
    let mut loc = Localization::empty(crate::game::loc::Language::English);
    for (key, text) in crate::game::port::builtin_strings().expect("the port's strings") {
        loc.add_port_string(&key, &text).expect("a port string");
    }
    let row = Row { riders: Some(news(What::Joined, &[1, 2, 3, 4, 5])), ..row(By::Notice, "") };
    let shown = Shown { rows: vec![row], ..Shown::default() };
    let items = items(&mut loc, &shown);
    let plain = crate::text::isolate::strip(&items[0].body);
    assert_eq!((&*plain, items[0].bar), ("P1, P2, P3 and 2 more joined", "mcNotice"));
    assert!(!items[0].top);
}

#[test]
fn the_panel_is_under_the_count_with_no_line() {
    let mut loc = Localization::empty(crate::game::loc::Language::English);
    let mut panel = |shown: Shown| {
        let items = items(&mut loc, &shown);
        has_panel(&shown, &items)
    };
    let beside = || Shown { open: true, beside: true, ..Shown::default() };
    assert!(!panel(beside()), "nothing to show, no panel");
    assert!(panel(Shown { here: Some(12), ..beside() }));
    assert!(panel(Shown { tabs: vec![(Channel::Event, true, 0), (Channel::Global, false, 2)], ..beside() }));
    assert!(panel(Shown { rows: vec![row(By::Notice, "")], ..beside() }));
    assert!(panel(Shown { menu: true, ..beside() }), "the menus' drawer stands empty too");
    assert!(!panel(Shown { rows: vec![row(By::Notice, "")], ..Shown::default() }), "a ride's lines have their strips");
}

#[test]
fn lines_of_one_answer_are_read_by_their_numbers() {
    use crate::game::fe::ava::social::tests::kept;
    use ssx_ridernet_proto::{chat::Room, liveevents::EventId};
    let mut fe = front_end();
    let room = Room { event: EventId::new(7).expect("an id"), heat: None };
    let of = |number: u64, at: f64| Line {
        channel: Some(Channel::Event),
        room: Some((LineRef { room, line: number }, true)),
        ..line("P", &format!("line {number}"), Some(1), at)
    };
    let chat = &mut fe.ava.session.chat;
    chat.keep_room(of(3, 1.0));
    chat.keep_room(of(5, 2.0));
    chat.riders(Channel::Event, news(What::Joined, &[1]), 2.0);
    chat.keep_room(of(8, 2.0));
    chat.keep_room(of(12, 3.0));
    for (number, channel, at) in
        [(2, Channel::Friends, 1.0), (4, Channel::Global, 2.0), (6, Channel::Friends, 2.0), (9, Channel::Whisper, 2.0)]
    {
        assert!(fe.ava.social.keep(kept(number, channel, 2, at, None)));
    }
    let texts: Vec<String> = rows::read(&fe)
        .into_iter()
        .map(|(l, _)| l.riders.as_ref().map_or_else(|| l.text.clone(), |s| format!("{:?}", s.what)))
        .collect();
    let want = ["line 2", "line 3", "line 4", "line 5", "Joined", "line 6", "line 8", "line 9", "line 12"];
    assert_eq!(texts, want);
}
