use serde::{Deserialize, Serialize};

use crate::common::{DropKey, Invalid, Reason, Validate, check_all, check_unique, invalid};
use crate::liveevents::{EventData, EventId, MAX_QUERY_TRACKS, Network};

// PORT(choice): 32, ten windows of the game's list (3 rows) and more than the rows ahead the game loads (16), so one
// answer (about 11 KB, 33 KB at most) stays ahead of a held stick; how many events there are is not bounded, the next
// page goes on where the last one ended. The console listed no event of a stranger.
pub const PAGE_EVENTS: usize = 32;

// PORT(choice): an endpoint of the port's own beside queryPublicEvents, whose answer (256 events at most, over every
// asked drop) stays the operator's events and the player's circle: the strangers' events have no bound and are read as
// the player walks the list. The console listed no event of a stranger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublicPage;

impl crate::Endpoint for PublicPage {
    const PATH: &'static str = "/v1/liveevents/publicCustomEvents";
    const MAX_REQUEST_BYTES: usize = 128;
    const MAX_RESPONSE_BYTES: usize = PAGE_EVENTS * 1_024 + 256;
    // PORT(choice): 10 000 ms, the timeout the game passes with every RiderNet command (0x2710 at its send sites).
    const TIMEOUT_MS: u32 = 10_000;
    type Request = PublicPageRequest;
    type Response = PublicPageAnswer;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicPageRequest {
    pub track: DropKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<EventId>,
}

impl Validate for PublicPageRequest {
    fn validate(&self) -> Result<(), Invalid> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicPageAnswer {
    pub events: Vec<EventData>,
    pub more: bool,
}

impl Validate for PublicPageAnswer {
    fn validate(&self) -> Result<(), Invalid> {
        check_all("events", &self.events, PAGE_EVENTS)?;
        if self.events.iter().any(|e| e.network != Network::Public) {
            return Err(invalid("events.network", Reason::Inconsistent("not a public event")));
        }
        if !self.events.windows(2).all(|w| w[0].event > w[1].event) {
            return Err(invalid("events.event", Reason::Inconsistent("not newest first")));
        }
        if self.more && self.events.is_empty() {
            return Err(invalid("more", Reason::Inconsistent("more behind no event")));
        }
        Ok(())
    }
}

impl PublicPageAnswer {
    pub fn answers(&self, request: &PublicPageRequest) -> Result<(), Invalid> {
        if self.events.iter().any(|e| e.track != request.track) {
            return Err(invalid("events.track", Reason::Inconsistent("a drop the query did not name")));
        }
        if self.events.first().zip(request.before).is_some_and(|(e, before)| e.event >= before) {
            return Err(invalid("events.event", Reason::Inconsistent("not below the asked event")));
        }
        Ok(())
    }
}

// PORT(choice): so the globe's panels of a drop, a peak and a range (their events, riders and pots) count the strangers'
// events the game has not loaded, and a player sees where to look before opening a list. The console's panels summed
// the events of its cache alone, which held every event it could show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublicTotals;

impl crate::Endpoint for PublicTotals {
    const PATH: &'static str = "/v1/liveevents/publicCustomTotals";
    const MAX_REQUEST_BYTES: usize = 64;
    const MAX_RESPONSE_BYTES: usize = 32_768;
    // PORT(choice): 10 000 ms, the timeout the game passes with every RiderNet command (0x2710 at its send sites).
    const TIMEOUT_MS: u32 = 10_000;
    type Request = crate::common::Empty;
    type Response = PublicTotalsAnswer;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DropTotals {
    pub track: DropKey,
    pub events: u32,
    pub players: u32,
    pub pool: i64,
}

impl Validate for DropTotals {
    fn validate(&self) -> Result<(), Invalid> {
        if self.events == 0 || self.pool < 0 {
            return Err(invalid("drops", Reason::OutOfRange));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicTotalsAnswer {
    pub drops: Vec<DropTotals>,
}

impl Validate for PublicTotalsAnswer {
    fn validate(&self) -> Result<(), Invalid> {
        check_all("drops", &self.drops, MAX_QUERY_TRACKS)?;
        let tracks: Vec<DropKey> = self.drops.iter().map(|d| d.track).collect();
        check_unique("drops.track", &tracks)
    }
}
