// PORT(choice): the port's spectator. A watcher pays no fee, has no entry in the event, posts no result and is never
// offered to the event's riders (it sends no stream); it is offered every rider of the event and may read the ghosts
// of its three best. The console had no spectator: a player saw other riders only while riding the event itself.

use serde::{Deserialize, Serialize};

use crate::EntityId;
use crate::common::{Empty, Invalid, Reason, Validate, check_len, invalid};
use crate::liveevents::{BracketPlayer, EventId, EventRequest, check_players};

// PORT(choice): 3, the spectator's "top three ghosts". The game holds four ghosts at most (its ghost store), of which a
// watcher keeps one free for the rider it follows.
pub const TOP_RIDERS: usize = 3;
// PORT(choice): 60 s kept, asked every 15 s: a game that crashed or lost its connection stops being a watcher (its chat
// room, its streams) within a minute, and three lost requests in a row do not end a watch that goes on.
pub const KEEP_SECS: u32 = 60;
pub const RENEW_SECS: u32 = 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchEvent;

impl crate::Endpoint for WatchEvent {
    const PATH: &'static str = "/v1/liveevents/watchEvent";
    const MAX_REQUEST_BYTES: usize = 64;
    // (a rider is at most 96 bytes: a 16-byte name, three numbers; the watched one 72)
    const MAX_RESPONSE_BYTES: usize = 1_024;
    // PORT(choice): 10 000 ms, the timeout the game passes with every RiderNet command (0x2710 at its send sites).
    const TIMEOUT_MS: u32 = 10_000;
    type Request = WatchRequest;
    type Response = Watching;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WatchRequest {
    pub event: EventId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rider: Option<EntityId>,
}

impl Validate for WatchRequest {
    fn validate(&self) -> Result<(), Invalid> {
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Watching {
    pub top: Vec<BracketPlayer>,
    pub players: u32,
    pub riding: u32,
    pub ends_at: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rider: Option<RiderPlace>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RiderPlace {
    pub account: EntityId,
    pub place: u32,
    pub score: u32,
}

impl Validate for Watching {
    fn validate(&self) -> Result<(), Invalid> {
        check_len("top", &self.top, TOP_RIDERS)?;
        for rider in &self.top {
            match rider.score {
                None => return Err(invalid("top.score", Reason::Inconsistent("a place without a result"))),
                Some(u32::MAX) => {
                    return Err(invalid("top.score", Reason::Inconsistent("0xFFFFFFFF is the absent value")));
                }
                Some(_) => {}
            }
            if rider.account.is_some() && rider.name.is_none() {
                return Err(invalid("top.account", Reason::Inconsistent("an account without its name")));
            }
        }
        if let Some(r) = &self.rider {
            if r.place == 0 {
                return Err(invalid("rider.place", Reason::Inconsistent("the first place is 1")));
            }
            if r.score == u32::MAX {
                return Err(invalid("rider.score", Reason::Inconsistent("0xFFFFFFFF is the absent value")));
            }
        }
        check_players("players", self.players)?;
        check_players("riding", self.riding)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopWatching;

impl crate::Endpoint for StopWatching {
    const PATH: &'static str = "/v1/liveevents/stopWatching";
    const MAX_REQUEST_BYTES: usize = 64;
    const MAX_RESPONSE_BYTES: usize = 64;
    // PORT(choice): 10 000 ms, the timeout the game passes with every RiderNet command (0x2710 at its send sites).
    const TIMEOUT_MS: u32 = 10_000;
    type Request = EventRequest;
    type Response = Empty;
}
