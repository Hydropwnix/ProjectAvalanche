use serde::{Deserialize, Serialize};

use crate::association::MAX_FRIENDS;
use crate::common::{Empty, EntityId, Invalid, Reason, Validate, check_all, check_len, check_unique, invalid};
use crate::liveevents::{EventData, EventId};

pub const REPORT_PATH: &str = "/v1/friends/event";
pub const READ_PATH: &str = "/v1/friends/events";

// PORT(choice): the game reports the live event it is in when that changes, once per connection and again every minute
// while it is in one; the service cannot tell it otherwise (it sees a ride's start and end, never the event's
// screens). The console's friends saw an Xbox Live status text, which carried no event to join.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report;

impl crate::Endpoint for Report {
    const PATH: &'static str = REPORT_PATH;
    const MAX_REQUEST_BYTES: usize = 64;
    const MAX_RESPONSE_BYTES: usize = 64;
    // PORT(choice): 10 000 ms, the timeout the game passes with every RiderNet command (0x2710 at its send sites); the
    // endpoint is the port's and has no timeout in the game.
    const TIMEOUT_MS: u32 = 10_000;
    type Request = EventReport;
    type Response = Empty;
}

// PORT(choice): read by the game while a screen shows it (the friends screen, the RiderNet menu's events), so each
// answer holds what the asker may see at that moment; the console had nothing of the kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Read;

impl crate::Endpoint for Read {
    const PATH: &'static str = READ_PATH;
    const MAX_REQUEST_BYTES: usize = 64;
    const MAX_RESPONSE_BYTES: usize = 131_072;
    // PORT(choice): 10 000 ms as the report's.
    const TIMEOUT_MS: u32 = 10_000;
    type Request = Empty;
    type Response = FriendEvents;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventReport {
    pub event: Option<EventId>,
    pub shown: bool,
}

impl Validate for EventReport {
    fn validate(&self) -> Result<(), Invalid> {
        if !self.shown && self.event.is_some() {
            return Err(invalid("event", Reason::Inconsistent("an event the player does not show")));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FriendEvent {
    pub friend: EntityId,
    pub event: Option<EventId>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FriendEvents {
    pub friends: Vec<FriendEvent>,
    pub events: Vec<EventData>,
}

impl Validate for FriendEvents {
    fn validate(&self) -> Result<(), Invalid> {
        check_len("friends", &self.friends, MAX_FRIENDS)?;
        let friends: Vec<EntityId> = self.friends.iter().map(|f| f.friend).collect();
        check_unique("friends.friend", &friends)?;
        check_all("events", &self.events, MAX_FRIENDS)?;
        let events: Vec<EventId> = self.events.iter().map(|e| e.event).collect();
        check_unique("events.event", &events)?;
        if self.friends.iter().filter_map(|f| f.event).any(|id| !events.contains(&id)) {
            return Err(invalid("friends.event", Reason::Inconsistent("an event without its record")));
        }
        if events.iter().any(|&id| !self.friends.iter().any(|f| f.event == Some(id))) {
            return Err(invalid("events.event", Reason::Inconsistent("an event no friend is in")));
        }
        Ok(())
    }
}
