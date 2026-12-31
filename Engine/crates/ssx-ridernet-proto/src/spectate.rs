//! Watching a live event without riding in it (the port's own): [`WatchEvent`] makes the account a watcher of the
//! event and answers its best riders with their ghosts, [`StopWatching`] ends it. A watcher's BigWorld `join` is taken
//! as a competing rider's is, and the event's chat room is open to it.
// PORT(choice): the port's spectator. A watcher pays no fee, has no entry in the event, posts no result and is never
// offered to the event's riders (it sends no stream); it is offered every rider of the event and may read the ghosts
// of its three best. The console had no spectator: a player saw other riders only while riding the event itself.

use serde::{Deserialize, Serialize};

use crate::EntityId;
use crate::common::{Empty, Invalid, Reason, Validate, check_len, invalid};
use crate::liveevents::{BracketPlayer, EventId, EventRequest, check_players};

/// The riders [`Watching::top`] names at most: the event's first places.
// PORT(choice): 3, the "Top 3" of the spectator's list: each with its recorded run, of which one at a time is in the
// watcher's level. The console had no spectator.
pub const TOP_RIDERS: usize = 3;
/// Seconds a watcher stays one after its last [`WatchEvent`]: the game asks again every [`RENEW_SECS`].
// PORT(choice): 60 s kept, asked every 15 s: a game that crashed or lost its connection stops being a watcher (its chat
// room, its streams) within a minute, and three lost requests in a row do not end a watch that goes on.
pub const KEEP_SECS: u32 = 60;
pub const RENEW_SECS: u32 = 15;

/// `/v1/liveevents/watchEvent`: the account watches the event from now on (and no other: an account watches one event
/// at a time), or goes on watching it. It is not a Blaze command.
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

/// The event an account watches, and the rider its camera is with (its place and result are answered).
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

/// What a watcher is told of its event at each [`WatchEvent`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Watching {
    /// The event's best riders from the first place down, at most [`TOP_RIDERS`]: each as the brackets name a rider
    /// (no name and no account while the event hides its standings, no ghost when it hides its leaders' ghosts).
    pub top: Vec<BracketPlayer>,
    /// The riders who entered the event (`CALC.PCNT`).
    pub players: u32,
    /// The riders whose run is on now: those a watcher is offered the streams of.
    pub riding: u32,
    /// When the event ends, in seconds on the hub's clock (`CALC.ENDT`).
    pub ends_at: u32,
    /// The result of the rider asked for ([`WatchRequest::rider`]); none while it has no result in the event, and none of
    /// an event that hides its standings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rider: Option<RiderPlace>,
}

/// Where a rider stands in the event with its best result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RiderPlace {
    pub account: EntityId,
    /// 1 for the first place.
    pub place: u32,
    pub score: u32,
}

impl Validate for Watching {
    /// At most [`TOP_RIDERS`], each with a result (a rider without one has no place), none an account without its
    /// name, and no more riders riding than entered.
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

/// `/v1/liveevents/stopWatching`: the account watches the event no more (nothing to end is no error). It is not a Blaze
/// command.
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
