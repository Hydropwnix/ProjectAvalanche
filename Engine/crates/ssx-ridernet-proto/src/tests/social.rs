use super::events::worst_event;
use super::samples::event_data;
use crate::association::MemberId;
use crate::chat::{Body, MAX_LINE_CHARS};
use crate::liveevents::{EventData, EventId, Network};
use crate::notifications::{MAX_NOTIFICATION_BYTES, MAX_SEQ, Notification};
use crate::social::{
    Address, Cards, CardsAnswer, CardsRequest, GlobalRoom, MAX_CARDS, MAX_RECENT, MAX_WAIT_MS, Open, OpenRequest,
    Opened, Person, Recent, Report, ReportRequest, Said, Say, Send, SendRequest, Sent, SocialLine, SocialRef, To,
    Whispers, Why,
};
use crate::{AccountName, EntityId, Validate};
use crate::{decode_request, decode_response, encode_request, encode_response};

fn person(n: u64) -> Person {
    Person {
        entity: EntityId::new(EntityId::MAX - n).expect("an id"),
        name: AccountName::try_from("\"".repeat(AccountName::MAX_BYTES)).expect("a name"),
    }
}

fn text(line: u64, to: To) -> SocialLine {
    let said = Said::Line(Body::Text("\u{221E}".repeat(MAX_LINE_CHARS)));
    SocialLine { line, to, from: person(1), at: i64::MAX, said }
}

fn card(line: u64, to: To) -> SocialLine {
    let event = EventData { network: Network::Public, ..worst_event(1) };
    SocialLine { said: Said::Card(Box::new(event)), ..text(line, to) }
}

#[test]
fn the_largest_bodies_fit() {
    let whisper = To::Whisper(person(2));
    let at = |n: usize| MAX_SEQ - 1_000 + n as u64;
    for line in [card as fn(u64, To) -> SocialLine, text] {
        let global = (0..MAX_RECENT).map(|n| line(at(n), To::Global)).collect();
        let friends = (0..MAX_RECENT).map(|n| line(at(n), whisper.clone())).collect();
        let full = Opened::In(Recent { room: GlobalRoom::In, global, friends });
        let bytes = encode_response::<Open>(&full).expect("fits");
        assert_eq!(decode_response::<Open>(&bytes).expect("reads"), full);
        let one = line(MAX_SEQ, whisper.clone());
        let sent = Sent::Line(one.clone());
        let bytes = encode_response::<Send>(&sent).expect("fits");
        assert_eq!(decode_response::<Send>(&bytes).expect("reads"), sent);
        let pushed = Notification::SocialLine(Box::new(one));
        let json = pushed.to_json().expect("written");
        assert!(json.len() <= MAX_NOTIFICATION_BYTES, "{}", json.len());
        assert_eq!(Notification::from_json(json.as_ref()).expect("reads"), pushed);
    }
    let events: Vec<EventId> = (0..MAX_CARDS as u32).map(|n| EventId::new(u32::MAX - n).expect("an id")).collect();
    encode_request::<Cards>(&CardsRequest { events: events.clone() }).expect("fits");
    let open = events.iter().map(|&event| EventData { event, ..worst_event(1) }).collect();
    encode_response::<Cards>(&CardsAnswer { open, full: events }).expect("fits");
    let to = Address::Whisper(MemberId::Name(person(1).name));
    let said = Body::Text("\u{221E}".repeat(MAX_LINE_CHARS));
    encode_request::<Send>(&SendRequest { to, say: Say::Line(said) }).expect("fits");
    encode_request::<Open>(&OpenRequest { global: true, friends: true, whispers: Whispers::Everyone }).expect("fits");
    let room = crate::chat::Room { event: EventId::new(u32::MAX).expect("an id"), heat: Some(u32::MAX - 1) };
    encode_request::<Report>(&ReportRequest { room: Some(room), line: MAX_SEQ, why: Why::Insults }).expect("fits");
    let gone = Notification::SocialLineRemoved(SocialRef { line: 7 });
    assert_eq!(Notification::from_json(gone.to_json().expect("written").as_ref()).expect("reads"), gone);
}

#[test]
fn hostile_bodies_are_refused() {
    let line = |n: u64| text(n, To::Global);
    let recent = |global, friends, room| Opened::In(Recent { room, global, friends }).validate();
    assert!(recent(vec![line(1), line(2)], Vec::new(), GlobalRoom::In).is_ok());
    assert!(recent(vec![line(2), line(2)], Vec::new(), GlobalRoom::In).is_err(), "rising");
    assert!(recent(vec![line(1)], Vec::new(), GlobalRoom::Off).is_err(), "lines of a room that is off");
    assert!(recent(Vec::new(), vec![line(1)], GlobalRoom::In).is_err(), "a Global line among the friends'");
    assert!(recent((1..=MAX_RECENT as u64 + 1).map(line).collect(), Vec::new(), GlobalRoom::In).is_err());
    assert!(text(1, To::Whisper(person(1))).validate().is_err(), "a whisper to its writer");
    assert!(SocialLine { at: 0, ..line(1) }.validate().is_err());
    assert!(Sent::Cooldown(0).validate().is_err() && Sent::TooFast(MAX_WAIT_MS + 1).validate().is_err());
    let event = event_data(1);
    let twice = CardsAnswer { open: vec![event.clone(), event.clone()], full: Vec::new() };
    assert!(twice.validate().is_err());
    let other = EventId::new(event.event.get() + 1).expect("an id");
    assert!(CardsAnswer { open: vec![event], full: vec![other] }.validate().is_err());
    for bad in [
        r#"{"to":"global","say":{"line":{"text":""}}}"#,
        r#"{"to":"global","say":{"line":{"text":"a\u202Eb"}}}"#,
        r#"{"to":"global","say":{"line":{"quick":8}}}"#,
        r#"{"to":"everyone","say":{"line":{"text":"a"}}}"#,
        r#"{"to":{"whisper":{"entity":0}},"say":{"line":{"text":"a"}}}"#,
        r#"{"to":{"whisper":{"name":""}},"say":{"line":{"text":"a"}}}"#,
        r#"{"to":{"whisper":{"entity":1},"friends":null},"say":{"line":{"text":"a"}}}"#,
        r#"{"to":"global","say":{"event":0}}"#,
        r#"{"to":"global","say":{"event":1},"more":1}"#,
        r#"{"to":"global","say":{"card":{}}}"#,
    ] {
        assert!(decode_request::<Send>(bad.as_bytes()).is_err(), "{bad}");
    }
    assert!(decode_request::<Send>(br#"{"to":{"whisper":{"name":"Elise"}},"say":{"event":4}}"#).is_ok());
    for bad in [r#"{"events":[]}"#, r#"{"events":[1,1]}"#, r#"{"events":[1,2,3,4,5,6,7,8,9]}"#, r#"{"events":[0]}"#] {
        assert!(decode_request::<Cards>(bad.as_bytes()).is_err(), "{bad}");
    }
    for bad in [r#"{"room":null,"line":0,"why":"spam"}"#, r#"{"room":null,"line":1,"why":"dull"}"#] {
        assert!(decode_request::<Report>(bad.as_bytes()).is_err(), "{bad}");
    }
}
