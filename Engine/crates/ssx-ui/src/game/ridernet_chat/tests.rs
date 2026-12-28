use ssx_ridernet_proto::chat::{Line, LineRef};
use ssx_ridernet_proto::error::ErrorAnswer;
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
