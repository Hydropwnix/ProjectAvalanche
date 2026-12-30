use ssx_ridernet_proto::chat::{Line, LineRef};
use ssx_ridernet_proto::error::ErrorAnswer;
use ssx_ridernet_proto::event_riders::RoomRiders;
use ssx_ridernet_proto::social::Person;
use ssx_ridernet_proto::testkit::Scripted;
use ssx_ridernet_proto::{AccountName, Endpoint, EntityId};

use super::*;

fn event(id: u32) -> EventId {
    EventId::new(id).expect("an id")
}

fn place(id: u32, heat: Option<u32>) -> Option<Place> {
    Some(Place { event: event(id), heat })
}

fn line(number: u64, text: &str) -> Line {
    Line {
        line: number,
        from: EntityId::new(9).expect("an id"),
        name: AccountName::try_from("frosty".to_string()).expect("a name"),
        body: Body::Text(text.into()),
    }
}

fn paths(online: &Scripted) -> Vec<&'static str> {
    online.sent().iter().map(|s| s.path).collect()
}

struct Game {
    chat: RoomChat,
    online: Scripted,
    notifications: Notifications,
}

impl Game {
    fn new() -> Self {
        let game = Game { chat: RoomChat::default(), online: Scripted::new(), notifications: Notifications::default() };
        game.notifications.connected_anew();
        game
    }

    fn frame(&mut self, place: Option<Place>, clock: f64) -> Vec<Heard> {
        self.chat.frame(&mut self.online, &self.notifications, place, clock)
    }

    fn entered(&mut self, place: Option<Place>, lines: Vec<Line>) -> Vec<Heard> {
        self.online.answer::<Enter>(&Entered::In(lines), 0).expect("an answer");
        self.frame(place, 5.0);
        self.frame(place, 5.0)
    }
}

#[test]
fn a_player_out_of_any_event_sends_nothing() {
    let mut g = Game::new();
    for n in 0..200 {
        assert!(g.frame(None, f64::from(n)).is_empty());
    }
    assert!(!g.chat.say(&mut g.online, Body::Quick(1)), "no room");
    assert!(g.online.sent().is_empty());
    g.notifications = Notifications::default();
    g.chat = RoomChat::default();
    g.frame(place(7, None), 0.0);
    assert!(g.online.sent().is_empty());
}

#[test]
fn the_event_s_room_is_entered_written_in_and_left() {
    let mut g = Game::new();
    let here = place(7, None);
    let room = Room { event: event(7), heat: None };
    let heard = g.entered(here, vec![line(3, "hi")]);
    assert_eq!(heard, [Heard::Line(RoomLine { room, line: line(3, "hi") })]);
    assert_eq!((g.chat.open(), paths(&g.online)), (Some(event(7)), vec![Enter::PATH]));
    g.notifications.dispatch(Notification::ChatLine(RoomLine { room, line: line(4, "go") }));
    let other = Room { event: event(8), heat: None };
    g.notifications.dispatch(Notification::ChatLine(RoomLine { room: other, line: line(5, "no") }));
    g.notifications.dispatch(Notification::ChatLineRemoved(LineRef { room, line: 3 }));
    let heard = g.frame(here, 1.0);
    assert_eq!(heard, [Heard::Line(RoomLine { room, line: line(4, "go") }), Heard::Removed(3)]);
    g.online.answer::<Send>(&Sent::Line(line(6, "me")), 0).expect("an answer");
    assert!(g.chat.say(&mut g.online, Body::Text("me".into())));
    assert_eq!(g.frame(here, 1.0), [Heard::Line(RoomLine { room, line: line(6, "me") })]);
    for _ in 0..MAX_UNDER_WAY {
        g.online.answer::<Send>(&Sent::TooFast(1_000), 50).expect("an answer");
        assert!(g.chat.say(&mut g.online, Body::Quick(1)));
    }
    assert!(!g.chat.say(&mut g.online, Body::Quick(1)));
    g.online.answer::<Leave>(&Empty {}, 0).expect("an answer");
    for n in 2..100 {
        g.frame(None, f64::from(n));
    }
    assert_eq!((g.chat.open(), paths(&g.online).iter().filter(|p| **p == Leave::PATH).count()), (None, 1));
    assert_eq!(paths(&g.online).iter().filter(|p| **p == Enter::PATH).count(), 1);
}

#[test]
fn a_heat_s_room_gives_way_to_the_event_s_when_it_ends() {
    let mut g = Game::new();
    let heat = place(7, Some(40));
    assert_eq!(g.entered(heat, Vec::new()), [Heard::Heat]);
    g.online.answer::<Send>(&Sent::NotInRoom, 0).expect("an answer");
    assert!(g.chat.say(&mut g.online, Body::Quick(6)));
    g.online.answer::<Enter>(&Entered::NotInRoom, 0).expect("an answer");
    assert_eq!(g.frame(heat, 1.0), [Heard::NotSent]);
    assert_eq!(g.entered(heat, Vec::new()), [Heard::Event]);
    let rooms: Vec<Room> = (0..g.online.sent().len())
        .filter_map(|k| g.online.sent_request::<Enter>(k).and_then(Result::ok).map(|r| r.room))
        .collect();
    let (h, e) = (Room { event: event(7), heat: Some(40) }, Room { event: event(7), heat: None });
    assert_eq!(rooms, [h, h, e]);
    assert_eq!(g.entered(place(7, Some(41)), Vec::new()), [Heard::Heat]);
}

#[test]
fn a_new_connection_enters_again_and_a_failure_waits() {
    let mut g = Game::new();
    let here = place(7, None);
    g.entered(here, Vec::new());
    g.notifications.connected_anew();
    g.online.fail(Enter::PATH, OnlineError::TimedOut, 0);
    g.frame(here, 10.0);
    g.frame(here, 10.0);
    assert_eq!((g.online.sent().len(), g.chat.open()), (2, Some(event(7))), "the box stays while it is entered again");
    g.frame(here, 14.9);
    assert_eq!(g.online.sent().len(), 2, "not before the wait");
    g.online.answer::<Enter>(&Entered::Off, 0).expect("an answer");
    g.frame(here, 15.0);
    g.frame(here, 15.0);
    assert_eq!((g.online.sent().len(), g.chat.open()), (3, None), "switched off: nothing is shown");
    g.frame(here, 24.9);
    assert_eq!(g.online.sent().len(), 3, "the wait doubles");
}

#[test]
fn a_service_from_before_the_chat_is_asked_once_a_connection() {
    let mut g = Game::new();
    let gone = OnlineError::Refused(ErrorAnswer::new(Refusal::NotFound, "no such path"));
    g.online.fail(Enter::PATH, gone, 0);
    for n in 0..5_000 {
        g.frame(place(7, None), f64::from(n));
    }
    g.frame(None, 5_000.0);
    g.frame(place(8, None), 5_001.0);
    assert_eq!((g.online.sent().len(), g.chat.open()), (1, None));
}

fn riders(names: &[&str]) -> Riders {
    let person = |(k, name): (usize, &&str)| Person {
        entity: EntityId::new(20 + k as u64).expect("an id"),
        name: AccountName::try_from((*name).to_string()).expect("a name"),
    };
    Riders::of(names.iter().enumerate().map(person).collect())
}

fn told(g: &Game, room: Room, news: RiderNews) {
    g.notifications.dispatch(Notification::ChatRiders(Box::new(RoomRiders { room, news })));
}

#[test]
fn who_is_there_is_told_once_a_coming_and_after_the_room_s_lines() {
    let mut g = Game::new();
    let here = place(7, None);
    let (room, other) = (Room { event: event(7), heat: None }, Room { event: event(8), heat: None });
    g.online.answer::<Enter>(&Entered::In(vec![line(3, "hi")]), 0).expect("an answer");
    g.chat.frame(&mut g.online, &g.notifications, here, 1.0);
    told(&g, other, RiderNews::Here(riders(&["zoe"])));
    told(&g, room, RiderNews::Here(riders(&["bob"])));
    let heard = g.frame(here, 1.0);
    assert_eq!(heard, [Heard::Line(RoomLine { room, line: line(3, "hi") }), Heard::Here(room, riders(&["bob"]))]);
    let changed = |j: &[&str], l: &[&str]| RiderNews::Changed { joined: riders(j), left: riders(l) };
    told(&g, room, changed(&["carol"], &[]));
    told(&g, other, changed(&["zoe"], &[]));
    assert_eq!(g.frame(here, 2.0), [Heard::Changed { room, joined: riders(&["carol"]), left: riders(&[]) }]);
    g.notifications.connected_anew();
    assert_eq!(g.entered(here, Vec::new()), []);
    told(&g, room, RiderNews::Here(riders(&["bob", "carol"])));
    assert_eq!(g.frame(here, 6.0), []);
    let heat = Room { event: event(7), heat: Some(40) };
    assert_eq!(g.entered(place(7, Some(40)), Vec::new()), [Heard::Heat]);
    told(&g, heat, RiderNews::Here(Riders::default()));
    assert_eq!(g.frame(place(7, Some(40)), 7.0), [Heard::Here(heat, Riders::default())], "alone in it");
    assert_eq!(g.entered(here, Vec::new()), [Heard::Event]);
    told(&g, room, RiderNews::Here(riders(&["bob"])));
    assert_eq!(g.frame(here, 8.0), []);
    g.online.answer::<Leave>(&Empty {}, 0).expect("an answer");
    g.frame(None, 5.0);
    assert_eq!(g.entered(here, Vec::new()), []);
    told(&g, room, RiderNews::Here(riders(&["bob"])));
    assert_eq!(g.frame(here, 10.0), [Heard::Here(room, riders(&["bob"]))]);
}

#[test]
fn what_came_in_one_answer_is_heard_in_its_order() {
    use super::super::notifications::Poller;
    use ssx_ridernet_proto::notifications::{Poll, PollAnswer, Queued};
    let mut g = Game::new();
    let here = place(7, None);
    let room = Room { event: event(7), heat: None };
    g.entered(here, vec![line(3, "hi")]);
    let said = |number: u64| Notification::ChatLine(RoomLine { room, line: line(number, "go") });
    let came = RiderNews::Changed { joined: riders(&["bob"]), left: Riders::default() };
    let mut pushed = vec![said(4), Notification::ChatRiders(Box::new(RoomRiders { room, news: came }))];
    pushed.extend([said(5), Notification::ChatLineRemoved(LineRef { room, line: 5 })]);
    pushed.extend((6..36).map(said));
    let items = (1..).zip(pushed).map(|(seq, notification)| Queued { seq, notification }).collect();
    let answer = PollAnswer { items, next_poll_ms: 0, connection: 5 };
    g.online.answer::<Poll>(&answer, 0).expect("an answer");
    let (mut poller, now) = (Poller::held(), std::time::Instant::now());
    for _ in 0..2 {
        assert_eq!(poller.update(&mut g.online, true, now, &g.notifications), None);
    }
    g.online.answer::<Enter>(&Entered::In(Vec::new()), 0).expect("an answer");
    let heard: Vec<String> = g
        .frame(here, 6.0)
        .into_iter()
        .map(|h| match h {
            Heard::Line(line) => line.line.line.to_string(),
            Heard::Changed { joined, .. } => format!("+{}", joined.named.len()),
            Heard::Removed(line) => format!("-{line}"),
            other => format!("{other:?}"),
        })
        .collect();
    let mut want = vec!["4".to_string(), "+1".into(), "5".into(), "-5".into()];
    want.extend((6..36).map(|n: u64| n.to_string()));
    assert_eq!(heard, want);
}
