use super::*;
use crate::game::event_riders::said::{Said, What};
use crate::game::fe::ava::session::SessionPlayer;

fn at_the_event(names: &[u64], count: u32) -> Game {
    let mut g = Game::new();
    let room = Room { event: event(7), heat: None };
    let s = &mut g.fe.ava.session;
    (s.ridernet, s.chat.active) = (true, true);
    chat::offer(&mut g.fe);
    g.fe.ava.session.chat.channels.first();
    g.fe.event_riders.room = Some(room);
    let riders = names.iter().map(|&n| person(n)).collect();
    g.fe.event_riders.reader = crate::game::event_riders::tests::told(room, count, riders);
    g
}

fn typed(g: &mut Game, number: u64, who: u64, text: &str) {
    let room = Room { event: event(7), heat: None };
    let line = Line {
        channel: Some(Channel::Event),
        name: format!("P{who}"),
        text: text.into(),
        masked: None,
        from: Some(chat::account_key(person(who).entity)),
        who: Some(person(who)),
        own: false,
        at: 5.0,
        room: Some((LineRef { room, line: number }, true)),
        riders: None,
    };
    g.fe.ava.session.chat.lines.push_back(line);
}

fn open(g: &mut Game) -> Vec<String> {
    g.call(|fe, env| open_lines(fe, env, false));
    chat::quick_activate(&mut g.fe);
    g.rows().2.into_iter().map(|(text, _)| crate::text::isolate::strip(&text).to_string()).collect()
}

fn about(g: &mut Game) -> String {
    crate::text::isolate::strip(&g.rows().0).to_string()
}

#[test]
fn the_riders_come_first_and_each_has_the_popup() {
    let mut g = at_the_event(&[21, 22], 2);
    typed(&mut g, 77, 22, "hi");
    assert_eq!(open(&mut g), ["P21 (here)", "P22 (here)", "P22: hi"]);
    assert_eq!(g.rows().0, "PICK A MESSAGE OR A RIDER");
    g.pick(0);
    let all = [Choice::Profile, Choice::Befriend, Choice::Whisper, Choice::Mute, Choice::Block];
    assert_eq!((about(&mut g).as_str(), g.choices()), ("P21", all.to_vec()));
    g.choose(Choice::Befriend);
    assert_eq!(g.out(), [Out::Befriend(person(21))]);
    open(&mut g);
    g.pick(1);
    assert_eq!((g.rows().1.as_str(), g.choices().last()), ("hi", Some(&Choice::Report)));
    g.choose(Choice::Report);
    g.pick(0);
    assert!(matches!(&g.out()[..], [Out::Report(r, who)] if r.line == 77 && *who == person(22)));
    let mut g = at_the_event(&[21, 22], 2);
    typed(&mut g, 78, 23, "hello");
    open(&mut g);
    g.pick(2);
    assert_eq!(g.rows().0, "P23");
}

#[test]
fn many_riders_have_a_list_of_their_own() {
    let mut g = at_the_event(&(21..=60).collect::<Vec<u64>>(), 134);
    for n in 0..10 {
        typed(&mut g, 100 + n, 70 + n, "hi");
    }
    let rows = open(&mut g);
    assert_eq!((rows.len(), rows[4].as_str()), (PICKED, "All riders here (134)\u{2026}"));
    assert_eq!(rows[5], "P79: hi", "the newest line");
    g.pick(4);
    let (title, note, rows) = g.rows();
    assert_eq!((title.as_str(), note.as_str(), rows.len()), ("RIDERS HERE: 134", "", 41));
    assert_eq!(rows[40], ("The first 40 are listed.".to_string(), false));
    g.pick(40);
    assert_eq!(g.rows().2.len(), 41, "no row to pick");
    g.pick(39);
    assert_eq!(about(&mut g), "P60");
    let mut g = at_the_event(&[21], 1);
    typed(&mut g, 77, 22, "hi");
    g.call(|fe, env| open_lines(fe, env, true));
    assert_eq!(g.rows().2.len(), 1);
    let mut g = at_the_event(&[21], 1);
    g.fe.ava.session.chat.channels.select(Channel::Global);
    assert!(open(&mut g).iter().all(|r| !r.contains("here")));
}

#[test]
fn the_ride_s_tab_says_how_many_are_there() {
    let shown = |g: &mut Game| {
        g.call(chat::update);
        let rows = chat::tests::said(&g.fe, &mut g.loc);
        rows.into_iter().filter(|t| t.contains("Other Riders")).collect::<Vec<_>>()
    };
    let mut g = at_the_event(&[21, 22, 23], 3);
    assert!(shown(&mut g).is_empty(), "the chat is closed");
    g.fe.ava.session.quick.active = true;
    assert_eq!(shown(&mut g), ["Other Riders Here: 3"]);
    g.fe.ava.session.chat.channels.select(Channel::Global);
    assert!(shown(&mut g).is_empty());
    let mut g = Game::new();
    g.fe.ava.session.begin("loopback", Some(4));
    chat::offer(&mut g.fe);
    g.fe.ava.session.chat.channels.first();
    g.fe.ava.session.set_players(vec![player(1, "ann", true), player(2, "Rival", false)]);
    (g.fe.ava.session.chat.active, g.fe.ava.session.quick.active) = (true, true);
    assert_eq!(shown(&mut g), ["Other Riders Here: 1"]);
    assert_eq!(open(&mut g).len(), 1);
    g.pick(0);
    assert_eq!((about(&mut g).as_str(), g.choices()), ("Rival", vec![Choice::Mute]));
}

fn player(rider: u16, name: &str, own: bool) -> SessionPlayer {
    let key_id = [rider as u8; 8];
    let (character, status, ping_ms, place, standing) = (None, None, None, None, None);
    SessionPlayer { rider, name: name.into(), key_id, character, status, ping_ms, own, place, standing }
}

#[test]
fn a_server_s_roster_is_told_from_the_level_on() {
    let mut g = Game::new();
    g.fe.ava.session.begin("loopback", Some(4));
    let s = &mut g.fe.ava.session;
    let mut tell = |now: f64, up: bool, names: &[&str]| {
        s.chat.up = up;
        let others = names.iter().enumerate().map(|(k, n)| player(2 + k as u16, n, false));
        s.set_players(std::iter::once(player(1, "ann", true)).chain(others).collect());
        let before = s.chat.lines.len();
        s.tell_riders(now, str::to_string);
        s.chat.lines.iter().skip(before).filter_map(|l| l.riders.clone()).collect::<Vec<Said>>()
    };
    assert!(tell(1.0, false, &["Rival"]).is_empty(), "the level loads");
    let named = |what, name: &str| [Said::new(what, vec![(name.into(), [2; 8])], 0)];
    assert_eq!(tell(9.0, true, &["Rival"]), named(What::Here, "Rival"));
    assert!(tell(10.0, true, &["Rival"]).is_empty());
    assert!(tell(80.0, true, &[]).is_empty(), "gone for a moment");
    assert_eq!(tell(95.0, true, &[]), named(What::Left, "Rival"));
}

#[test]
fn a_heat_s_news_name_the_heat() {
    use crate::game::event_riders::glue;
    use ssx_ridernet_proto::event_riders::Riders;
    let mut g = at_the_event(&[], 0);
    let mut loc = Localization::empty(crate::game::loc::Language::English);
    for (key, text) in crate::game::port::builtin_strings().expect("the port's strings") {
        loc.add_port_string(&key, &text).expect("a port string");
    }
    let (at_event, in_heat) = (Room { event: event(7), heat: None }, Room { event: event(7), heat: Some(3) });
    let buddy = || Riders { named: vec![person(21)], more: 0 };
    for (room, what, riders) in [
        (at_event, What::Joined, buddy()),
        (in_heat, What::Here, Riders::default()),
        (in_heat, What::Joined, buddy()),
        (in_heat, What::Left, buddy()),
        (at_event, What::Left, buddy()),
    ] {
        glue::told(&mut g.fe, room, what, &riders);
    }
    let lines = g.fe.ava.session.chat.lines.iter().filter_map(|l| {
        let text = l.riders.as_ref()?.text(&mut loc)?;
        Some((l.channel?, crate::text::isolate::strip(&text).to_string()))
    });
    let told = [
        (Channel::Event, "P21 joined"),
        (Channel::Heat, "No other riders are in your heat right now"),
        (Channel::Heat, "P21 joined your heat"),
        (Channel::Heat, "P21 left your heat"),
        (Channel::Event, "P21 left"),
    ];
    assert_eq!(lines.collect::<Vec<_>>(), told.map(|(channel, text)| (channel, text.to_string())));
}

#[test]
fn the_ride_begins_with_who_is_there() {
    use crate::game::event_riders::glue::{chat_shows, greet, greeting};
    let told = |g: &Game| -> Vec<(f64, Said)> {
        g.fe.ava.session.chat.lines.iter().filter_map(|l| Some((l.at, l.riders.clone()?))).collect()
    };
    let mut g = at_the_event(&[21, 22, 23, 24, 25, 26, 27], 12);
    let read = std::mem::take(&mut g.fe.event_riders.reader);
    let nobody = Said::new(What::Here, Vec::new(), 0);
    g.fe.ava.session.chat.riders(Channel::Event, nobody.clone(), 1.0);
    g.fe.time = 90.0;
    assert!(!chat_shows(&g.fe));
    greet(&mut g.fe);
    greeting(&mut g.fe);
    assert_eq!((told(&g), chat_shows(&g.fe)), (vec![(1.0, nobody.clone())], true));
    (g.fe.event_riders.reader, g.fe.time) = (read, 90.5);
    for _ in 0..3 {
        greeting(&mut g.fe);
        g.fe.time += 1.0;
    }
    let lines = told(&g);
    let [(90.5, said)] = lines.as_slice() else { panic!("{lines:?}") };
    assert_eq!((said.what, said.named.len(), said.more), (What::Here, 5, 7));
    assert!(!chat_shows(&g.fe));
    let read = std::mem::take(&mut g.fe.event_riders.reader);
    greet(&mut g.fe);
    g.fe.time += 11.0;
    greeting(&mut g.fe);
    g.fe.event_riders.reader = read;
    greeting(&mut g.fe);
    assert_eq!((told(&g).len(), chat_shows(&g.fe)), (1, false));
    greet(&mut g.fe);
    g.fe.event_riders.room = None;
    greeting(&mut g.fe);
    assert_eq!((told(&g), chat_shows(&g.fe)), (lines, false));
}
