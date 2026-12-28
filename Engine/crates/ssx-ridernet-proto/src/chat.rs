use serde::{Deserialize, Serialize};
use ssx_core::chat::QUICK_LINES;

use crate::common::{AccountName, Empty, EntityId, Invalid, Reason, Validate, check_all, check_name, invalid};
use crate::error::MAX_REASON;
use crate::liveevents::EventId;
use crate::notifications::MAX_SEQ;

pub const ENTER_PATH: &str = "/v1/chat/enter";
pub const LEAVE_PATH: &str = "/v1/chat/leave";
pub const SEND_PATH: &str = "/v1/chat/send";
pub const REPORT_PATH: &str = "/v1/chat/report";

// PORT(choice): 200 characters, five lines of the chat's box (Minecraft allows 256); a dedicated server's line keeps its
// 100, which the clients out there check. The console had no text chat.
pub const MAX_LINE_CHARS: usize = 200;

pub fn chat_text(text: &str) -> Result<&str, ssx_core::chat::Refusal> {
    ssx_core::chat::within(text, MAX_LINE_CHARS)
}

// PORT(choice): 20 lines, more than twice the open chat's eight rows: enough to follow what is being said, small enough
// for one answer of 16 KiB. The console had no text chat.
pub const MAX_RECENT: usize = 20;
pub const MAX_WAIT_MS: u32 = 60_000;
// PORT(choice): 10 000 ms, the timeout the game passes with every RiderNet command (0x2710 at its send sites); the
// endpoints are the port's and have no timeout in the game.
const TIMEOUT_MS: u32 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Room {
    pub event: EventId,
    pub heat: Option<u32>,
}

impl Validate for Room {
    fn validate(&self) -> Result<(), Invalid> {
        match self.heat {
            Some(0 | u32::MAX) => Err(invalid("room.heat", Reason::OutOfRange)),
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Body {
    Text(String),
    Quick(u8),
}

impl Validate for Body {
    fn validate(&self) -> Result<(), Invalid> {
        match self {
            Self::Text(text) => chat_text(text)
                .map(|_| ())
                .map_err(|_| invalid("body.text", Reason::Inconsistent("not a line the chat allows"))),
            Self::Quick(index) if *index >= QUICK_LINES => Err(invalid("body.quick", Reason::OutOfRange)),
            Self::Quick(_) => Ok(()),
        }
    }
}

pub(crate) fn check_line(line: u64) -> Result<(), Invalid> {
    if line == 0 || line > MAX_SEQ {
        return Err(invalid("line", Reason::OutOfRange));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub line: u64,
    pub from: EntityId,
    pub name: AccountName,
    pub body: Body,
}

impl Validate for Line {
    fn validate(&self) -> Result<(), Invalid> {
        check_line(self.line)?;
        self.body.validate()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomLine {
    pub room: Room,
    pub line: Line,
}

impl Validate for RoomLine {
    fn validate(&self) -> Result<(), Invalid> {
        self.room.validate()?;
        self.line.validate()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineRef {
    pub room: Room,
    pub line: u64,
}

impl Validate for LineRef {
    fn validate(&self) -> Result<(), Invalid> {
        self.room.validate()?;
        check_line(self.line)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Enter;

impl crate::Endpoint for Enter {
    const PATH: &'static str = ENTER_PATH;
    const MAX_REQUEST_BYTES: usize = 128;
    const MAX_RESPONSE_BYTES: usize = 16_384;
    const TIMEOUT_MS: u32 = TIMEOUT_MS;
    type Request = EnterRequest;
    type Response = Entered;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnterRequest {
    pub room: Room,
}

impl Validate for EnterRequest {
    fn validate(&self) -> Result<(), Invalid> {
        self.room.validate()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Entered {
    In(Vec<Line>),
    Off,
    NotInRoom,
    Full,
    NoConnection,
}

impl Validate for Entered {
    fn validate(&self) -> Result<(), Invalid> {
        let Self::In(lines) = self else { return Ok(()) };
        check_all("in", lines, MAX_RECENT)?;
        if lines.windows(2).any(|pair| pair[0].line >= pair[1].line) {
            return Err(invalid("in.line", Reason::Inconsistent("not rising")));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leave;

impl crate::Endpoint for Leave {
    const PATH: &'static str = LEAVE_PATH;
    const MAX_REQUEST_BYTES: usize = 64;
    const MAX_RESPONSE_BYTES: usize = 64;
    const TIMEOUT_MS: u32 = TIMEOUT_MS;
    type Request = Empty;
    type Response = Empty;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Send;

impl crate::Endpoint for Send {
    const PATH: &'static str = SEND_PATH;
    const MAX_REQUEST_BYTES: usize = 1024;
    const MAX_RESPONSE_BYTES: usize = 1280;
    const TIMEOUT_MS: u32 = TIMEOUT_MS;
    type Request = SendRequest;
    type Response = Sent;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SendRequest {
    pub room: Room,
    pub body: Body,
}

impl Validate for SendRequest {
    fn validate(&self) -> Result<(), Invalid> {
        self.room.validate()?;
        self.body.validate()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Sent {
    Line(Line),
    TooFast(u32),
    RoomBusy(u32),
    Muted(Muted),
    Off,
    NotInRoom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Muted {
    pub reason: String,
    pub until: Option<i64>,
}

pub(crate) fn check_muted(muted: &Muted) -> Result<(), Invalid> {
    check_name("muted.reason", &muted.reason, MAX_REASON)?;
    match muted.until {
        Some(until) if until <= 0 => Err(invalid("muted.until", Reason::OutOfRange)),
        _ => Ok(()),
    }
}

impl Validate for Sent {
    fn validate(&self) -> Result<(), Invalid> {
        match self {
            Self::Line(line) => line.validate(),
            Self::TooFast(ms) | Self::RoomBusy(ms) if !(1..=MAX_WAIT_MS).contains(ms) => {
                Err(invalid("wait", Reason::OutOfRange))
            }
            Self::Muted(muted) => check_muted(muted),
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report;

impl crate::Endpoint for Report {
    const PATH: &'static str = REPORT_PATH;
    const MAX_REQUEST_BYTES: usize = 192;
    const MAX_RESPONSE_BYTES: usize = 64;
    const TIMEOUT_MS: u32 = TIMEOUT_MS;
    type Request = LineRef;
    type Response = Reported;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reported {
    Kept,
    Gone,
    TooMany,
}

impl Validate for Reported {
    fn validate(&self) -> Result<(), Invalid> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use ssx_core::chat::MAX_CHAR_BYTES;

    use super::*;
    use crate::notifications::{MAX_NOTIFICATION_BYTES, Notification};
    use crate::{decode_request, decode_response, encode_request, encode_response};

    fn room(heat: Option<u32>) -> Room {
        Room { event: EventId::new(u32::MAX).expect("an id"), heat }
    }

    fn longest(line: u64) -> Line {
        const { assert!(MAX_CHAR_BYTES > 2) };
        Line {
            line,
            from: EntityId::new(EntityId::MAX).expect("an id"),
            name: AccountName::try_from("\"".repeat(AccountName::MAX_BYTES)).expect("a name"),
            body: Body::Text("\u{221E}".repeat(MAX_LINE_CHARS)),
        }
    }

    #[test]
    fn the_largest_bodies_fit() {
        let lines: Vec<Line> = (0..MAX_RECENT as u64).map(|n| longest(MAX_SEQ - 100 + n)).collect();
        let full = Entered::In(lines);
        let bytes = encode_response::<Enter>(&full).expect("fits");
        assert_eq!(decode_response::<Enter>(&bytes).expect("reads"), full);
        let heat = Some(u32::MAX - 1);
        let request = SendRequest { room: room(heat), body: longest(1).body };
        let bytes = encode_request::<Send>(&request).expect("fits");
        assert_eq!(decode_request::<Send>(&bytes).expect("reads"), request);
        let muted = Sent::Muted(Muted { reason: "\"".repeat(MAX_REASON), until: Some(i64::MAX) });
        for sent in [Sent::Line(longest(MAX_SEQ)), muted, Sent::TooFast(MAX_WAIT_MS), Sent::Off] {
            let bytes = encode_response::<Send>(&sent).expect("fits");
            assert_eq!(decode_response::<Send>(&bytes).expect("reads"), sent);
        }
        encode_request::<Enter>(&EnterRequest { room: room(heat) }).expect("fits");
        encode_request::<Report>(&LineRef { room: room(heat), line: MAX_SEQ }).expect("fits");
        for answer in [Reported::Kept, Reported::Gone, Reported::TooMany] {
            let bytes = encode_response::<Report>(&answer).expect("fits");
            assert_eq!(decode_response::<Report>(&bytes).expect("reads"), answer);
        }
        let pushed = Notification::ChatLine(RoomLine { room: room(heat), line: longest(MAX_SEQ) });
        assert!(pushed.to_json().expect("written").len() <= MAX_NOTIFICATION_BYTES);
    }

    #[test]
    fn hostile_lines_are_refused_in_both_directions() {
        let send = |body: &str| format!(r#"{{"room":{{"event":1,"heat":null}},"body":{body}}}"#);
        assert!(decode_request::<Send>(send(r#"{"text":"hi"}"#).as_bytes()).is_ok());
        assert!(decode_request::<Send>(send(r#"{"quick":7}"#).as_bytes()).is_ok());
        let long = format!(r#"{{"text":"{}"}}"#, "x".repeat(MAX_LINE_CHARS + 1));
        for bad in [
            r#"{"text":""}"#,
            r#"{"text":"  "}"#,
            r#"{"text":"a\nb"}"#,
            r#"{"text":"\u202Eevil"}"#,
            r#"{"text":"\u0000"}"#,
            r#"{"text":"\ud800"}"#,
            r#"{"quick":8}"#,
            r#"{"quick":-1}"#,
            r#"{"text":"a","quick":1}"#,
            r#"{"shout":"a"}"#,
            "null",
            &long,
        ] {
            assert!(decode_request::<Send>(send(bad).as_bytes()).is_err(), "{bad}");
        }
        let mut raw = send(r#"{"text":"hi"}"#).into_bytes();
        let at = raw.windows(2).position(|w| w == b"hi").expect("the text");
        raw[at] = 0xFF;
        assert!(decode_request::<Send>(&raw).is_err(), "not UTF-8");
        for bad in [
            r#"{"room":{"event":0,"heat":null}}"#,
            r#"{"room":{"event":1,"heat":0}}"#,
            r#"{"room":{"event":1,"heat":4294967295}}"#,
            r#"{"room":{"event":1,"heat":2,"more":1}}"#,
            r#"{"room":{"event":1,"heat":-2}}"#,
        ] {
            assert!(decode_request::<Enter>(bad.as_bytes()).is_err(), "{bad}");
        }
        let line = |n: u64| Line { line: n, ..longest(1) };
        assert!(Entered::In(vec![line(2), line(2)]).validate().is_err(), "rising");
        assert!(Entered::In(vec![line(0)]).validate().is_err());
        assert!(Entered::In((1..=MAX_RECENT as u64 + 1).map(line).collect()).validate().is_err());
        assert!(Sent::TooFast(0).validate().is_err());
        assert!(Sent::Muted(Muted { reason: String::new(), until: None }).validate().is_err());
    }
}
