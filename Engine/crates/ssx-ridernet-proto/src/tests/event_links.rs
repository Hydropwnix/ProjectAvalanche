use super::events::worst_event;
use super::samples::{event, event_data};
use super::{fits, round_trip};
use crate::common::AccountName;
use crate::event_links::{FriendsOf, LinkCode, Open, OpenRequest, Opened, Share, ShareRequest, Shared};
use crate::liveevents::Network;
use crate::{Endpoint, decode_request, decode_response};

fn code(text: &str) -> LinkCode {
    LinkCode::read(text).expect("a code")
}

#[test]
fn a_code_is_80_bits_in_one_spelling() {
    assert_eq!(LinkCode::of([0; 10]).as_str(), "0000000000000000");
    assert_eq!(LinkCode::of([0xFF; 10]).as_str(), "zzzzzzzzzzzzzzzz");
    let mut seen = std::collections::BTreeSet::new();
    for bit in 0..80 {
        let mut random = [0u8; 10];
        random[bit / 8] = 0x80 >> (bit % 8);
        let made = LinkCode::of(random);
        assert_ne!(made.as_str().as_bytes()[bit / 5], b'0', "bit {bit}: {made}");
        assert_eq!(LinkCode::read(made.as_str()), Some(made));
        assert!(seen.insert(made.to_string()));
    }
    assert_eq!(code("0123456789abcdef").page(), "https://projavalanche.com/event/0123456789abcdef");
}

#[test]
fn nothing_but_a_code_reads_as_one() {
    for text in [
        "",
        "0123456789abcde",
        "0123456789abcdefg",
        "0123456789ABCDEF",
        "0123456789abcdei",
        "0123456789abcdel",
        "0123456789abcdeo",
        "0123456789abcdeu",
        "0123456789abcde/",
        "0123456789abcde\"",
        "0123456789abcde%",
        " 123456789abcdef",
        "0123456789abcde\0",
        "0123456789abcdé",
        "../../../../../..",
    ] {
        assert_eq!(LinkCode::read(text), None, "{text:?}");
    }
}

#[test]
fn the_bodies_round_trip_and_fit() {
    let shared = Shared { code: code("zyxwvtsrqpnmkjhg") };
    round_trip::<Share>(&ShareRequest { event: event(7) }, &shared);
    round_trip::<Open>(&OpenRequest { code: shared.code }, &Opened::Event(event_data(7)));
    let creator = AccountName::try_from("\u{e9}".repeat(8)).expect("a name");
    let friends = Opened::FriendsOf(FriendsOf { creator, network: Network::FriendsOfFriends });
    round_trip::<Open>(&OpenRequest { code: shared.code }, &friends);
    let nameless = r#"{"friends_of":{"creator":"","network":"friends"}}"#;
    assert!(serde_json::from_str::<Opened>(nameless).is_err());
    fits(&ShareRequest { event: event(u32::MAX) }, Share::MAX_REQUEST_BYTES);
    fits(&shared, Share::MAX_RESPONSE_BYTES);
    fits(&OpenRequest { code: shared.code }, Open::MAX_REQUEST_BYTES);
    fits(&Opened::Event(worst_event(1)), Open::MAX_RESPONSE_BYTES);
}

#[test]
fn hostile_bodies_are_refused() {
    for body in [
        &br#"{"code":"0123456789ABCDEF"}"#[..],
        br#"{"code":"0123456789abcdef","event":7}"#,
        br#"{"code":"0123456789abcdef","code":"0123456789abcdef"}"#,
        br#"{"code":null}"#,
        br#"{"code":1234567890123456}"#,
        br#"{"code":["0123456789abcdef"]}"#,
        br#"{}"#,
    ] {
        assert!(decode_request::<Open>(body).is_err(), "{}", String::from_utf8_lossy(body));
    }
    for body in [&br#"{"event":0}"#[..], br#"{"event":"7"}"#, br#"{"event":7,"code":""}"#, br#"{}"#] {
        assert!(decode_request::<Share>(body).is_err(), "{}", String::from_utf8_lossy(body));
    }
    assert!(decode_response::<Share>(br#"{"code":"../../etc/passwd"}"#).is_err());
    assert!(decode_response::<Open>(br#"{"event":null}"#).is_err());
}
