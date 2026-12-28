use serde::{Deserialize, Serialize};

use crate::association::MemberId;
use crate::chat::{Body, Muted, Reported, Room, check_line, check_muted};
use crate::common::{AccountName, EntityId, Invalid, Reason, Validate, check_all, check_len, check_unique, invalid};
use crate::liveevents::{EventData, EventId};

pub const OPEN_PATH: &str = "/v1/chat/social/open";
pub const SEND_PATH: &str = "/v1/chat/social/send";
pub const CARDS_PATH: &str = "/v1/chat/social/cards";
pub const REPORT_PATH: &str = "/v1/chat/report-line";

// PORT(choice): 20 each, about what the drawer shows at once, as a room's entry (`chat::MAX_RECENT`). The console had
// no text chat.
pub const MAX_RECENT: usize = 20;
// PORT(choice): 8, more cards than the drawer has room for. The console had no text chat.
pub const MAX_CARDS: usize = 8;
pub const MAX_WAIT_MS: u32 = 3_600_000;
// PORT(choice): 10 000 ms, the timeout the game passes with every RiderNet command (0x2710 at its send sites); the
// endpoints are the port's and have no timeout in the game.
const TIMEOUT_MS: u32 = 10_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Whispers {
    Off,
    #[default]
    Friends,
    Everyone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Open;

impl crate::Endpoint for Open {
    const PATH: &'static str = OPEN_PATH;
    const MAX_REQUEST_BYTES: usize = 128;
    const MAX_RESPONSE_BYTES: usize = 98_304;
    const TIMEOUT_MS: u32 = TIMEOUT_MS;
    type Request = OpenRequest;
    type Response = Opened;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenRequest {
    pub global: bool,
    pub friends: bool,
    pub whispers: Whispers,
}

impl Validate for OpenRequest {
    fn validate(&self) -> Result<(), Invalid> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Opened {
    In(Recent),
    Off,
    NoConnection,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recent {
    pub room: GlobalRoom,
    pub global: Vec<SocialLine>,
    pub friends: Vec<SocialLine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GlobalRoom {
    In,
    Out,
    Off,
    Full,
}

impl Validate for Opened {
    fn validate(&self) -> Result<(), Invalid> {
        let Self::In(recent) = self else { return Ok(()) };
        for (what, lines, global) in [("in.global", &recent.global, true), ("in.friends", &recent.friends, false)] {
            check_all(what, lines, MAX_RECENT)?;
            if lines.windows(2).any(|pair| pair[0].line >= pair[1].line) {
                return Err(invalid(what, Reason::Inconsistent("not rising")));
            }
            if lines.iter().any(|l| (l.to == To::Global) != global) {
                return Err(invalid(what, Reason::Inconsistent("a line of another channel")));
            }
        }
        if recent.room != GlobalRoom::In && !recent.global.is_empty() {
            return Err(invalid("in.global", Reason::Inconsistent("lines of a room it is not in")));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Person {
    pub entity: EntityId,
    pub name: AccountName,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum To {
    Global,
    Friends,
    Whisper(Person),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SocialLine {
    pub line: u64,
    pub to: To,
    pub from: Person,
    pub at: i64,
    pub said: Said,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Said {
    Line(Body),
    Card(Box<EventData>),
}

impl Validate for SocialLine {
    fn validate(&self) -> Result<(), Invalid> {
        check_line(self.line)?;
        if self.at <= 0 {
            return Err(invalid("at", Reason::OutOfRange));
        }
        if let To::Whisper(to) = &self.to
            && to.entity == self.from.entity
        {
            return Err(invalid("to", Reason::Inconsistent("a whisper to its writer")));
        }
        match &self.said {
            Said::Line(body) => body.validate(),
            Said::Card(event) => event.validate(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SocialRef {
    pub line: u64,
}

impl Validate for SocialRef {
    fn validate(&self) -> Result<(), Invalid> {
        check_line(self.line)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Send;

impl crate::Endpoint for Send {
    const PATH: &'static str = SEND_PATH;
    const MAX_REQUEST_BYTES: usize = 1024;
    const MAX_RESPONSE_BYTES: usize = 5_120;
    const TIMEOUT_MS: u32 = TIMEOUT_MS;
    type Request = SendRequest;
    type Response = Sent;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Address {
    Global,
    Friends,
    Whisper(MemberId),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Say {
    Line(Body),
    Event(EventId),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SendRequest {
    pub to: Address,
    pub say: Say,
}

impl Validate for SendRequest {
    fn validate(&self) -> Result<(), Invalid> {
        match &self.say {
            Say::Line(body) => body.validate(),
            Say::Event(_) => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Sent {
    Line(SocialLine),
    TooFast(u32),
    RoomBusy(u32),
    Cooldown(u32),
    Muted(Muted),
    Off,
    NotOpen,
    NotReached,
    NoEvent,
}

impl Validate for Sent {
    fn validate(&self) -> Result<(), Invalid> {
        match self {
            Self::Line(line) => line.validate(),
            Self::TooFast(ms) | Self::RoomBusy(ms) | Self::Cooldown(ms) if !(1..=MAX_WAIT_MS).contains(ms) => {
                Err(invalid("wait", Reason::OutOfRange))
            }
            Self::Muted(muted) => check_muted(muted),
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cards;

impl crate::Endpoint for Cards {
    const PATH: &'static str = CARDS_PATH;
    const MAX_REQUEST_BYTES: usize = 192;
    const MAX_RESPONSE_BYTES: usize = 16_384;
    const TIMEOUT_MS: u32 = TIMEOUT_MS;
    type Request = CardsRequest;
    type Response = CardsAnswer;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardsRequest {
    pub events: Vec<EventId>,
}

impl Validate for CardsRequest {
    fn validate(&self) -> Result<(), Invalid> {
        if self.events.is_empty() {
            return Err(invalid("events", Reason::TooFew { min: 1, got: 0 }));
        }
        check_len("events", &self.events, MAX_CARDS)?;
        check_unique("events", &self.events)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardsAnswer {
    pub open: Vec<EventData>,
    pub full: Vec<EventId>,
}

impl Validate for CardsAnswer {
    fn validate(&self) -> Result<(), Invalid> {
        check_all("open", &self.open, MAX_CARDS)?;
        let open: Vec<EventId> = self.open.iter().map(|e| e.event).collect();
        check_unique("open.event", &open)?;
        check_len("full", &self.full, MAX_CARDS)?;
        check_unique("full", &self.full)?;
        if self.full.iter().any(|event| !open.contains(event)) {
            return Err(invalid("full", Reason::Inconsistent("not an open event")));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report;

impl crate::Endpoint for Report {
    const PATH: &'static str = REPORT_PATH;
    const MAX_REQUEST_BYTES: usize = 192;
    const MAX_RESPONSE_BYTES: usize = 64;
    const TIMEOUT_MS: u32 = TIMEOUT_MS;
    type Request = ReportRequest;
    type Response = Reported;
}

// PORT(choice): five reasons, a list a pad goes through quickly. The console had no text chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    Insults,
    Hate,
    Threats,
    Spam,
    Other,
}

impl Why {
    pub const ALL: [Self; 5] = [Self::Insults, Self::Hate, Self::Threats, Self::Spam, Self::Other];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportRequest {
    pub room: Option<Room>,
    pub line: u64,
    pub why: Why,
}

impl Validate for ReportRequest {
    fn validate(&self) -> Result<(), Invalid> {
        if let Some(room) = &self.room {
            room.validate()?;
        }
        check_line(self.line)
    }
}
