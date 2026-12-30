use serde::{Deserialize, Serialize};

use crate::chat::Room;
use crate::common::{Invalid, Reason, Validate, check_len, check_unique, invalid};
use crate::liveevents::{EventId, MAX_EVENTS};
use crate::social::Person;

pub const READ_PATH: &str = "/v1/events/riders";
// PORT(choice): 100, the connections one chat room takes and the most friends a list holds: more than a player reads
// through, small enough for one answer of 8 KiB. The console showed no such list.
pub const MAX_LISTED: usize = 100;
// PORT(choice): 5 names: the game's line shows three and leaves out the players muted on it, so two are spare. The
// console had no text chat.
pub const MAX_NAMED: usize = 5;

// PORT(choice): a path of its own that only a game that shows it asks, so no answer an older build reads changes; asked
// while a screen shows it, as the friends' events are. The console had nothing of the kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Read;

impl crate::Endpoint for Read {
    const PATH: &'static str = READ_PATH;
    const MAX_REQUEST_BYTES: usize = 96;
    const MAX_RESPONSE_BYTES: usize = 8_192;
    // PORT(choice): 10 000 ms, the timeout the game passes with every RiderNet command (0x2710 at its send sites); the
    // endpoint is the port's and has no timeout in the game.
    const TIMEOUT_MS: u32 = 10_000;
    type Request = RidersRequest;
    type Response = RidersNow;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RidersRequest {
    pub room: Room,
    pub names: bool,
}

impl Validate for RidersRequest {
    fn validate(&self) -> Result<(), Invalid> {
        self.room.validate()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RidersNow {
    pub count: u32,
    pub riders: Option<Vec<Person>>,
}

impl Validate for RidersNow {
    fn validate(&self) -> Result<(), Invalid> {
        let Some(riders) = &self.riders else { return Ok(()) };
        check_len("riders", riders, MAX_LISTED)?;
        check_people("riders.entity", riders)?;
        let named = u32::try_from(riders.len()).unwrap_or(u32::MAX);
        let short = riders.len() < MAX_LISTED;
        if self.count < named || (short && self.count != named) {
            return Err(invalid("count", Reason::Inconsistent("not as many as the names")));
        }
        Ok(())
    }
}

// PORT(choice): one question for a whole list of events, asked while the list is on the screen and no more often than
// the game reads its events anew (`queryPublicEvents`, every 30 s): a number beside each event costs no question of
// its own. A path of its own that only a game that shows the numbers asks, so no answer an older build reads changes.
// The console's screens showed how many had entered an event, never how many are there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Riding;

impl crate::Endpoint for Riding {
    const PATH: &'static str = "/v1/events/riding";
    const MAX_REQUEST_BYTES: usize = 3_072;
    const MAX_RESPONSE_BYTES: usize = 12_288;
    // PORT(choice): 10 000 ms as the read's of one event.
    const TIMEOUT_MS: u32 = 10_000;
    type Request = RidingRequest;
    type Response = RidingNow;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RidingRequest {
    pub events: Vec<EventId>,
}

impl Validate for RidingRequest {
    fn validate(&self) -> Result<(), Invalid> {
        check_len("events", &self.events, MAX_EVENTS)?;
        check_unique("events", &self.events)?;
        if self.events.is_empty() {
            return Err(invalid("events", Reason::Inconsistent("no event asked for")));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventRiding {
    pub event: EventId,
    pub count: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RidingNow {
    pub events: Vec<EventRiding>,
}

impl Validate for RidingNow {
    fn validate(&self) -> Result<(), Invalid> {
        check_len("events", &self.events, MAX_EVENTS)?;
        let ids: Vec<EventId> = self.events.iter().map(|e| e.event).collect();
        check_unique("events.event", &ids)?;
        if self.events.iter().any(|e| e.count == 0) {
            return Err(invalid("events.count", Reason::Inconsistent("an event with nobody there")));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Riders {
    pub named: Vec<Person>,
    pub more: u32,
}

impl Riders {
    pub fn of(mut all: Vec<Person>) -> Self {
        let more = u32::try_from(all.len().saturating_sub(MAX_NAMED)).unwrap_or(u32::MAX);
        all.truncate(MAX_NAMED);
        Self { named: all, more }
    }

    pub fn is_empty(&self) -> bool {
        self.named.is_empty()
    }
}

impl Validate for Riders {
    fn validate(&self) -> Result<(), Invalid> {
        check_len("riders.named", &self.named, MAX_NAMED)?;
        check_people("riders.named", &self.named)?;
        if self.more > 0 && self.named.len() < MAX_NAMED {
            return Err(invalid("riders.more", Reason::Inconsistent("more than are named before the names are full")));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RiderNews {
    Here(Riders),
    Changed { joined: Riders, left: Riders },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomRiders {
    pub room: Room,
    pub news: RiderNews,
}

impl Validate for RoomRiders {
    fn validate(&self) -> Result<(), Invalid> {
        self.room.validate()?;
        match &self.news {
            RiderNews::Here(riders) => riders.validate(),
            RiderNews::Changed { joined, left } => {
                joined.validate()?;
                left.validate()?;
                if joined.is_empty() && left.is_empty() {
                    return Err(invalid("news.changed", Reason::Inconsistent("nobody came and nobody went")));
                }
                if joined.named.iter().any(|j| left.named.iter().any(|l| l.entity == j.entity)) {
                    return Err(invalid("news.changed", Reason::Inconsistent("one player came and went")));
                }
                Ok(())
            }
        }
    }
}

fn check_people(field: &'static str, people: &[Person]) -> Result<(), Invalid> {
    let ids: Vec<_> = people.iter().map(|p| p.entity).collect();
    check_unique(field, &ids)
}
