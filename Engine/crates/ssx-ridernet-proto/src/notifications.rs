use serde::{Deserialize, Serialize};

use crate::activityfeed::WallPost;
use crate::association::ListUpdate;
use crate::command::{Component, DecodeError, EncodeError, decode, encode};
use crate::common::{Invalid, Reason, Validate, check_all, check_max, invalid};
use crate::gamereporting::ResultNotification;
use crate::liveevents::{BracketInfo, EventId, MAX_BRACKETS};
use crate::useridentification::{UserAdded, UserExtendedData, UserRemoved, UserStatus};

pub const PATH: &str = "/v1/notifications";
// PORT(choice): at most 64 per answer: the game handles each notification as it arrives (the receive handler
// 0x82AEE680); 64 bounds one answer, and the rest come with the next poll. Blaze pushed them one by one.
pub const MAX_ITEMS: usize = 64;
// PORT(choice): 1 s to 5 min between polls, in milliseconds: a live event's last call (202) must arrive while the event
// still runs, and a poll costs one request per account. Blaze pushed notifications on its open connection, with no
// polling.
pub const MIN_NEXT_POLL_MS: u32 = 1_000;
/// The longest delay the service may ask for; the PORT(choice) above.
pub const MAX_NEXT_POLL_MS: u32 = 300_000;
// PORT(choice): 20 000 ms: under the idle limits of the common proxies (Heroku's router 30 s, nginx's and AWS ALB's
// 60 s, Cloudflare's 100 s), and under the time an honest service gives a connection (its own limit, which it keeps
// above this one). The console's Blaze hub received each notification on its one open connection at once; the port
// holds a poll open on a lane of its own instead.
pub const MAX_WAIT_MS: u32 = 20_000;
// PORT(choice): 5000 bytes: the largest notification the types allow (`NotifyEventOver` with 16 brackets of two players
// whose 16-byte names are all escaped quotes and whose account ids are the largest, 4 176 bytes) fits, and 64 of them
// with their sequence numbers fit the poll's answer of 320 KiB, so a full queue is always answered. Blaze's
// notifications were TDF on its connection with EA's bounds.
pub const MAX_NOTIFICATION_BYTES: usize = 5000;
// PORT(choice): sequence numbers 1 to 2^63-1 (a signed 64-bit number above 0), rising per account but not contiguous;
// 0 is "none taken". Connections are numbered the same way, 0 being "a new one". Blaze's notifications carried no
// number, and its connection was the console's open socket.
pub const MAX_SEQ: u64 = i64::MAX as u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Poll;

impl crate::Endpoint for Poll {
    const PATH: &'static str = PATH;
    const MAX_REQUEST_BYTES: usize = 128;
    const MAX_RESPONSE_BYTES: usize = 327_680;
    // PORT(choice): 30 000 ms, the longest hold (MAX_WAIT_MS, 20 000) and the 10 000 ms the game passes with every
    // RiderNet command (0x2710 at its send sites); the poll is the port's and has no timeout in the game.
    const TIMEOUT_MS: u32 = MAX_WAIT_MS + 10_000;
    type Request = PollRequest;
    type Response = PollAnswer;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PollRequest {
    pub ack: u64,
    pub connection: u64,
    pub wait_ms: u32,
}

impl Validate for PollRequest {
    fn validate(&self) -> Result<(), Invalid> {
        check_max("ack", self.ack, MAX_SEQ)?;
        check_max("connection", self.connection, MAX_SEQ)?;
        check_max("wait_ms", u64::from(self.wait_ms), u64::from(MAX_WAIT_MS))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PollAnswer {
    pub items: Vec<Queued>,
    pub next_poll_ms: u32,
    pub connection: u64,
}

impl Validate for PollAnswer {
    fn validate(&self) -> Result<(), Invalid> {
        check_all("items", &self.items, MAX_ITEMS)?;
        if self.items.windows(2).any(|pair| pair[0].seq >= pair[1].seq) {
            return Err(invalid("items.seq", Reason::Inconsistent("not rising")));
        }
        if self.next_poll_ms != 0 && !(MIN_NEXT_POLL_MS..=MAX_NEXT_POLL_MS).contains(&self.next_poll_ms) {
            return Err(invalid("next_poll_ms", Reason::OutOfRange));
        }
        if self.connection == 0 || self.connection > MAX_SEQ {
            return Err(invalid("connection", Reason::OutOfRange));
        }
        Ok(())
    }
}

impl PollAnswer {
    pub fn answers(&self, request: &PollRequest) -> Result<(), Invalid> {
        match self.items.first() {
            Some(first) if first.seq <= request.ack => {
                Err(invalid("items.seq", Reason::Inconsistent("not after the request's ack")))
            }
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Queued {
    pub seq: u64,
    pub notification: Notification,
}

impl Validate for Queued {
    fn validate(&self) -> Result<(), Invalid> {
        if self.seq == 0 || self.seq > MAX_SEQ {
            return Err(invalid("items.seq", Reason::OutOfRange));
        }
        self.notification.validate()
    }
}

pub const FRAME_HEADER: &str = "ridernet-frame";
pub const PUSHED_HEADER: &str = "ridernet-pushed";
// PORT(choice): 332, at least as many as an honest service keeps queued for one connection at once (the service holds
// its own queue limits within this bound), so one answer carries everything queued before it and the order holds
// whatever the queue's length; 64 (the poll's MAX_ITEMS) would leave the rest of a long queue for later answers. The
// console had one connection, which delivered every push before any later answer.
pub const MAX_PUSHED_ITEMS: usize = 332;
// PORT(choice): MAX_PUSHED_ITEMS notifications of MAX_NOTIFICATION_BYTES each with their sequence numbers fit
// (1 674 619 bytes), so a full queue always goes with one answer. The console's pushes were TDF on its one connection,
// each within EA's bounds.
pub const MAX_PUSHED_BYTES: usize = 1_689_600;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Frame {
    pub connection: u64,
    pub ack: u64,
}

impl Frame {
    pub fn header(&self) -> Option<String> {
        let named = (1..=MAX_SEQ).contains(&self.connection) && self.ack <= MAX_SEQ;
        named.then(|| format!("{} {}", self.connection, self.ack))
    }

    pub fn parse(value: &[u8]) -> Result<Self, Invalid> {
        let mut parts = value.split(|b| *b == b' ');
        let (Some(connection), Some(ack), None) = (parts.next(), parts.next(), parts.next()) else {
            return Err(invalid("frame", Reason::Inconsistent("not <connection> <ack>")));
        };
        let connection = decimal(connection).ok_or_else(|| invalid("frame.connection", Reason::OutOfRange))?;
        let ack = decimal(ack).ok_or_else(|| invalid("frame.ack", Reason::OutOfRange))?;
        if connection == 0 {
            return Err(invalid("frame.connection", Reason::OutOfRange));
        }
        Ok(Self { connection, ack })
    }
}

fn decimal(digits: &[u8]) -> Option<u64> {
    if digits.is_empty() || digits.len() > 19 || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let value = digits.iter().try_fold(0u64, |n, d| n.checked_mul(10)?.checked_add(u64::from(d - b'0')))?;
    (value <= MAX_SEQ).then_some(value)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pushed {
    pub items: Vec<Queued>,
}

impl Validate for Pushed {
    fn validate(&self) -> Result<(), Invalid> {
        check_all("items", &self.items, MAX_PUSHED_ITEMS)?;
        if self.items.windows(2).any(|pair| pair[0].seq >= pair[1].seq) {
            return Err(invalid("items.seq", Reason::Inconsistent("not rising")));
        }
        Ok(())
    }
}

impl Pushed {
    pub fn to_json(&self) -> Result<Vec<u8>, EncodeError> {
        encode(self, MAX_PUSHED_BYTES)
    }

    pub fn from_json(bytes: &[u8]) -> Result<Self, DecodeError> {
        decode(bytes, MAX_PUSHED_BYTES)
    }

    pub fn length(value: &[u8]) -> Option<usize> {
        let short = !value.is_empty() && value.len() <= 7 && value.iter().all(u8::is_ascii_digit);
        let n = decimal(value).filter(|_| short)?;
        usize::try_from(n).ok().filter(|n| (1..=MAX_PUSHED_BYTES).contains(n))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Notification {
    BracketInfoUpdated(EventBrackets),
    EventInfoUpdated(EventInfo),
    EventLastCall(EventRef),
    EventOver(EventBrackets),
    HeatServerUpdate(crate::heat::HeatUpdate),
    InterestingPlayers(crate::bigworld::InterestingPlayers),
    ListMembersUpdated(ListUpdate),
    ServerActivity(WallPost),
    ReportResult(ResultNotification),
    UserAdded(UserAdded),
    UserRemoved(UserRemoved),
    UserUpdated(UserStatus),
    UserExtendedDataUpdated(UserExtendedData),
    // PORT(choice): a notification of the port's own, the event's id alone, pushed to every open connection whose
    // client advertised it the moment the withdrawal commits (the user, 2026-12-27: the port's own best-practice
    // way); its id 0xF000 lies outside every console component's ids (LiveEvents' 200…204). The console had no
    // withdrawal: its LiveEvents switch 0x82AEE680 has the cases 200…203 (3.02's TU2 0x82ABF7D0 adds 204), and no
    // notification removes a cache entry.
    LiveEventRemoved(EventRef),
    // PORT(choice): the rooms' lines go over the poll the game holds anyway, each queued for the connections in the
    // room when it is written; the ids 0xF001 and 0xF002 follow the port's 0xF000, outside every console component's.
    // The console had no text chat.
    ChatLine(crate::chat::RoomLine),
    ChatLineRemoved(crate::chat::LineRef),
    // PORT(choice): over the poll the game holds anyway, as the rooms' lines ([`Self::ChatLine`]), under the next two
    // ids of the port's own, 0xF003 and 0xF004. The console had no text chat.
    SocialLine(Box<crate::social::SocialLine>),
    SocialLineRemoved(crate::social::SocialRef),
    // PORT(choice): over the poll the game holds anyway, as the rooms' lines ([`Self::ChatLine`]), under the port's next
    // id, 0xF005, and an extension of its own: a game that reads the lines alone (builds 14 and 15 of the port) reads
    // its notifications strictly and would refuse this one. The console had no text chat.
    ChatRiders(Box<crate::event_riders::RoomRiders>),
}

pub const LIVE_EVENT_REMOVED: u16 = 0xF000;
pub const CHAT_LINE: u16 = 0xF001;
pub const CHAT_LINE_REMOVED: u16 = 0xF002;
pub const SOCIAL_LINE: u16 = 0xF003;
pub const SOCIAL_LINE_REMOVED: u16 = 0xF004;
pub const CHAT_RIDERS: u16 = 0xF005;

impl Notification {
    pub const fn id(&self) -> u16 {
        match self {
            Self::BracketInfoUpdated(_) => 200,
            Self::EventInfoUpdated(_) => 201,
            Self::EventLastCall(_) => 202,
            Self::EventOver(_) => 203,
            Self::HeatServerUpdate(_) => 204,
            Self::InterestingPlayers(_) => 0x65,
            Self::ListMembersUpdated(_) | Self::ServerActivity(_) => 1,
            Self::ReportResult(_) => 114,
            Self::UserAdded(_) => 2,
            Self::UserRemoved(_) => 3,
            Self::UserUpdated(_) => 5,
            Self::UserExtendedDataUpdated(_) => 1,
            Self::LiveEventRemoved(_) => LIVE_EVENT_REMOVED,
            Self::ChatLine(_) => CHAT_LINE,
            Self::ChatLineRemoved(_) => CHAT_LINE_REMOVED,
            Self::SocialLine(_) => SOCIAL_LINE,
            Self::SocialLineRemoved(_) => SOCIAL_LINE_REMOVED,
            Self::ChatRiders(_) => CHAT_RIDERS,
        }
    }

    pub const fn component(&self) -> Component {
        match self {
            Self::BracketInfoUpdated(_)
            | Self::EventInfoUpdated(_)
            | Self::EventLastCall(_)
            | Self::EventOver(_)
            | Self::HeatServerUpdate(_)
            | Self::LiveEventRemoved(_)
            | Self::ChatLine(_)
            | Self::ChatLineRemoved(_)
            | Self::SocialLine(_)
            | Self::SocialLineRemoved(_)
            | Self::ChatRiders(_) => Component::LiveEvents,
            Self::InterestingPlayers(_) => Component::BigWorld,
            Self::ListMembersUpdated(_) => Component::AssociationLists,
            Self::ServerActivity(_) => Component::ActivityFeed,
            Self::ReportResult(_) => Component::GameReporting,
            Self::UserAdded(_) | Self::UserRemoved(_) | Self::UserUpdated(_) | Self::UserExtendedDataUpdated(_) => {
                Component::UserSessions
            }
        }
    }

    pub const fn kind(&self) -> &'static str {
        match self {
            Self::BracketInfoUpdated(_) => "bracket_info_updated",
            Self::EventInfoUpdated(_) => "event_info_updated",
            Self::EventLastCall(_) => "event_last_call",
            Self::EventOver(_) => "event_over",
            Self::HeatServerUpdate(_) => "heat_server_update",
            Self::InterestingPlayers(_) => "interesting_players",
            Self::ListMembersUpdated(_) => "list_members_updated",
            Self::ServerActivity(_) => "server_activity",
            Self::ReportResult(_) => "report_result",
            Self::UserAdded(_) => "user_added",
            Self::UserRemoved(_) => "user_removed",
            Self::UserUpdated(_) => "user_updated",
            Self::UserExtendedDataUpdated(_) => "user_extended_data_updated",
            Self::LiveEventRemoved(_) => "live_event_removed",
            Self::ChatLine(_) => "chat_line",
            Self::ChatLineRemoved(_) => "chat_line_removed",
            Self::SocialLine(_) => "social_line",
            Self::SocialLineRemoved(_) => "social_line_removed",
            Self::ChatRiders(_) => "chat_riders",
        }
    }

    pub const fn extension(&self) -> Option<crate::extensions::Extension> {
        match self {
            Self::LiveEventRemoved(_) => Some(crate::extensions::Extension::LiveEventRemoved),
            Self::ChatLine(_) | Self::ChatLineRemoved(_) => Some(crate::extensions::Extension::EventChat),
            Self::SocialLine(_) | Self::SocialLineRemoved(_) => Some(crate::extensions::Extension::GlobalChat),
            Self::ChatRiders(_) => Some(crate::extensions::Extension::ChatRiders),
            _ => None,
        }
    }

    pub fn in_build(self, build: crate::build::ClientBuild) -> Self {
        match self {
            Self::EventInfoUpdated(info) if !build.has_head_to_head() => {
                Self::EventInfoUpdated(EventInfo { h2h_members: None, ..info })
            }
            other => other,
        }
    }

    pub fn to_json(&self) -> Result<Vec<u8>, EncodeError> {
        encode(self, MAX_NOTIFICATION_BYTES)
    }

    pub fn from_json(bytes: &[u8]) -> Result<Self, DecodeError> {
        decode(bytes, MAX_NOTIFICATION_BYTES)
    }
}

impl Validate for Notification {
    fn validate(&self) -> Result<(), Invalid> {
        match self {
            Self::BracketInfoUpdated(brackets) | Self::EventOver(brackets) => brackets.validate(),
            Self::EventInfoUpdated(info) => info.validate(),
            Self::HeatServerUpdate(update) => update.validate(),
            Self::InterestingPlayers(players) => players.validate(),
            Self::EventLastCall(_) | Self::ReportResult(_) | Self::LiveEventRemoved(_) => Ok(()),
            Self::ChatLine(line) => line.validate(),
            Self::ChatLineRemoved(line) => line.validate(),
            Self::SocialLine(line) => line.validate(),
            Self::SocialLineRemoved(line) => line.validate(),
            Self::ChatRiders(riders) => riders.validate(),
            Self::ListMembersUpdated(update) => update.validate(),
            Self::ServerActivity(post) => post.validate(),
            Self::UserAdded(added) => added.validate(),
            Self::UserRemoved(removed) => removed.validate(),
            Self::UserUpdated(status) => status.validate(),
            Self::UserExtendedDataUpdated(update) => update.validate(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventBrackets {
    pub event: EventId,
    pub brackets: Vec<BracketInfo>,
}

impl Validate for EventBrackets {
    fn validate(&self) -> Result<(), Invalid> {
        check_all("brackets", &self.brackets, MAX_BRACKETS)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventInfo {
    pub event: EventId,
    pub pool: i64,
    pub players: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h2h_members: Option<u32>,
}

impl Validate for EventInfo {
    fn validate(&self) -> Result<(), Invalid> {
        crate::liveevents::check_pool("pool", self.pool)?;
        crate::liveevents::check_players("players", self.players)?;
        self.h2h_members.map_or(Ok(()), |n| crate::liveevents::check_players("h2h_members", n))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventRef {
    pub event: EventId,
}
