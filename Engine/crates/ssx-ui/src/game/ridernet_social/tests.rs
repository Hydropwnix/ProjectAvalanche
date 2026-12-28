use ssx_ridernet_proto::chat::{Body, Room};
use ssx_ridernet_proto::error::ErrorAnswer;
use ssx_ridernet_proto::social::{Address, Recent, Said, Say, To, Why};
use ssx_ridernet_proto::testkit::Scripted;
use ssx_ridernet_proto::{AccountName, Endpoint};

use super::*;

const WANTED: OpenRequest = OpenRequest { global: true, friends: true, whispers: Whispers::Friends };

fn person(id: u64) -> Person {
    Person { entity: EntityId::new(id).expect("an id"), name: AccountName::try_from(format!("P{id}")).expect("a name") }
}

fn line(number: u64) -> SocialLine {
    SocialLine { line: number, to: To::Global, from: person(9), at: 1, said: Said::Line(Body::Quick(1)) }
}

struct Game {
    chat: SocialChat,
    online: Scripted,
    notifications: Notifications,
}

impl Game {
    fn new() -> Self {
        let game =
            Game { chat: SocialChat::default(), online: Scripted::new(), notifications: Notifications::default() };
        game.notifications.connected_anew();
        game
    }

    fn frame(&mut self, wanted: Option<OpenRequest>, clock: f64) -> Vec<Told> {
        self.chat.frame(&mut self.online, &self.notifications, true, wanted, clock)
    }

    fn sent(&self, path: &str) -> usize {
        self.online.sent().iter().filter(|s| s.path == path).count()
    }

    fn opened(&mut self, room: GlobalRoom, global: Vec<SocialLine>, clock: f64) -> Vec<Told> {
        self.online.answer::<blocks::Read>(&Blocks::default(), 0).expect("an answer");
        self.online.answer::<Open>(&Opened::In(Recent { room, global, friends: Vec::new() }), 0).expect("an answer");
        self.frame(Some(WANTED), clock);
        self.frame(Some(WANTED), clock)
    }
}

#[test]
fn nothing_is_asked_signed_out_or_without_a_connection() {
    let mut g = Game::new();
    let (chat, online) = (&mut g.chat, &mut g.online);
    for n in 0..100 {
        assert!(chat.frame(online, &g.notifications, false, None, f64::from(n)).is_empty());
    }
    let none = Notifications::default();
    let mut chat = SocialChat::default();
    chat.frame(online, &none, true, Some(WANTED), 0.0);
    assert!(online.sent().is_empty());
}

#[test]
fn the_option_off_still_reads_whom_the_account_blocked() {
    let mut g = Game::new();
    let blocked = Blocks {
        blocked: vec![ssx_ridernet_proto::association::ListMember { entity: person(3).entity, name: person(3).name }],
        full: false,
    };
    g.online.answer::<blocks::Read>(&blocked, 0).expect("an answer");
    g.frame(None, 0.0);
    assert_eq!(g.frame(None, 0.0), [Told::Blocks(blocked)]);
    for n in 1..100 {
        g.frame(None, f64::from(n));
    }
    assert_eq!((g.online.sent().len(), g.sent(blocks::Read::PATH)), (1, 1), "once a connection, and nothing else");
}

#[test]
fn the_chat_is_opened_once_told_again_when_it_changes_and_closed() {
    let mut g = Game::new();
    let told = g.opened(GlobalRoom::In, vec![line(1), line(2)], 0.0);
    assert_eq!(
        told,
        [Told::Room(GlobalRoom::In), Told::Recent(line(1)), Told::Recent(line(2)), Told::Blocks(Blocks::default())]
    );
    for n in 0..500 {
        g.frame(Some(WANTED), f64::from(n));
    }
    assert_eq!((g.chat.open(), g.sent(Open::PATH)), (true, 1));
    g.notifications.dispatch(Notification::SocialLine(Box::new(line(3))));
    g.notifications.dispatch(Notification::SocialLineRemoved(ssx_ridernet_proto::social::SocialRef { line: 1 }));
    assert_eq!(g.frame(Some(WANTED), 501.0), [Told::Line(line(3)), Told::Removed(1)]);
    let quiet = OpenRequest { global: false, ..WANTED };
    let answer = Opened::In(Recent { room: GlobalRoom::Out, global: Vec::new(), friends: Vec::new() });
    g.online.answer::<Open>(&answer, 0).expect("an answer");
    g.frame(Some(quiet), 502.0);
    assert_eq!(g.frame(Some(quiet), 502.0), [Told::Room(GlobalRoom::Out)]);
    g.online.answer::<Open>(&answer, 0).expect("an answer");
    assert_eq!(g.frame(None, 503.0), [Told::Closed]);
    g.notifications.dispatch(Notification::SocialLine(Box::new(line(4))));
    assert!(g.frame(None, 504.0).is_empty());
    let last = g.online.sent().len() - 1;
    let nothing = OpenRequest { global: false, friends: false, whispers: Whispers::Off };
    assert_eq!(g.online.sent_request::<Open>(last).and_then(Result::ok), Some(nothing));
    assert!(!g.chat.say(&mut g.online, &SendRequest { to: Address::Global, say: Say::Line(Body::Quick(1)) }));
}

#[test]
fn a_new_connection_opens_again_and_a_full_room_is_asked_again_a_minute_later() {
    let mut g = Game::new();
    g.opened(GlobalRoom::Full, Vec::new(), 0.0);
    g.frame(Some(WANTED), 59.0);
    assert_eq!(g.sent(Open::PATH), 1);
    g.opened(GlobalRoom::In, Vec::new(), 60.0);
    assert_eq!(g.sent(Open::PATH), 2);
    g.notifications.connected_anew();
    g.online.fail(Open::PATH, OnlineError::TimedOut, 0);
    g.frame(Some(WANTED), 100.0);
    g.frame(Some(WANTED), 100.0);
    g.frame(Some(WANTED), 104.9);
    assert_eq!((g.sent(Open::PATH), g.sent(blocks::Read::PATH)), (3, 2), "not before the wait");
    assert_eq!(g.opened(GlobalRoom::In, Vec::new(), 105.0).first(), Some(&Told::Room(GlobalRoom::In)));
}

#[test]
fn a_service_from_before_the_chat_is_asked_once_a_connection() {
    let mut g = Game::new();
    let not_found = || {
        OnlineError::Refused(ErrorAnswer {
            code: ErrorCode::Refused(Refusal::NotFound),
            message: String::new(),
            suspension: None,
        })
    };
    g.online.fail(Open::PATH, not_found(), 0);
    g.online.fail(blocks::Read::PATH, not_found(), 0);
    g.frame(Some(WANTED), 0.0);
    assert_eq!(g.frame(Some(WANTED), 0.0), [Told::Closed]);
    for n in 1..1_000 {
        g.frame(Some(WANTED), f64::from(n));
    }
    assert_eq!(g.sent(Open::PATH), 1);
}

#[test]
fn every_end_of_a_line_a_report_and_a_block_is_told() {
    let mut g = Game::new();
    g.opened(GlobalRoom::In, Vec::new(), 0.0);
    let say = SendRequest { to: Address::Global, say: Say::Line(Body::Text("hi".into())) };
    let ends = [
        (Sent::Line(line(5)), Told::Line(line(5))),
        (Sent::TooFast(9), Told::TooFast(9)),
        (Sent::RoomBusy(8), Told::Busy(8)),
        (Sent::Cooldown(7), Told::Cooldown(7)),
        (Sent::NotReached, Told::NotReached),
        (Sent::NoEvent, Told::NoEvent),
    ];
    for (sent, told) in ends {
        g.online.answer::<Send>(&sent, 0).expect("an answer");
        assert!(g.chat.say(&mut g.online, &say));
        assert_eq!(g.frame(Some(WANTED), 1.0), [told]);
    }
    for _ in 0..MAX_UNDER_WAY {
        g.online.answer::<Send>(&Sent::NoEvent, 50).expect("an answer");
        assert!(g.chat.say(&mut g.online, &say));
    }
    assert!(!g.chat.say(&mut g.online, &say), "too many under way");
    let room = Some(Room { event: EventId::new(7).expect("an id"), heat: None });
    for (answer, told) in [
        (Reported::Kept, Told::Reported(person(9))),
        (Reported::Gone, Told::ReportGone),
        (Reported::TooMany, Told::ReportLimit),
    ] {
        g.online.answer::<Report>(&answer, 0).expect("an answer");
        assert!(g.chat.report(&mut g.online, &ReportRequest { room, line: 5, why: Why::Hate }, person(9)));
        assert_eq!(g.frame(Some(WANTED), 1.0), [told]);
    }
    g.online.fail(Report::PATH, OnlineError::TimedOut, 0);
    assert!(g.chat.report(&mut g.online, &ReportRequest { room: None, line: 5, why: Why::Spam }, person(9)));
    assert_eq!(g.frame(Some(WANTED), 1.0), [Told::ReportFailed], "the list that waits for it is told");
    let list = |full| {
        let member =
            |id| ssx_ridernet_proto::association::ListMember { entity: person(id).entity, name: person(id).name };
        let held = if full { blocks::MAX_BLOCKED as u64 } else { 1 };
        Blocks { blocked: (1..=held).map(member).collect(), full }
    };
    g.online.answer::<blocks::Add>(&list(false), 1).expect("an answer");
    assert!(g.chat.block(&mut g.online, person(9), true) && !g.chat.block(&mut g.online, person(9), false));
    g.frame(Some(WANTED), 1.0);
    assert_eq!(g.frame(Some(WANTED), 1.0), [Told::Blocked(person(9)), Told::Blocks(list(false))]);
    g.online.answer::<blocks::Add>(&list(true), 0).expect("an answer");
    assert!(g.chat.block(&mut g.online, person(9), true));
    assert_eq!(g.frame(Some(WANTED), 1.0), [Told::BlockFull, Told::Blocks(list(true))]);
    g.online.fail(blocks::Remove::PATH, OnlineError::TimedOut, 0);
    assert!(g.chat.block(&mut g.online, person(9), false));
    assert_eq!(g.frame(Some(WANTED), 1.0), [Told::BlockFailed]);
}
