use std::fmt;

use serde::{Deserialize, Serialize};

use crate::common::{AccountName, Invalid, Validate};
use crate::liveevents::{EventData, EventId, Network};

pub const SHARE_PATH: &str = "/v1/events/share";
pub const OPEN_PATH: &str = "/v1/events/open";

// PORT(choice): the project's own website, whose page reads the card and offers "Join in game"; the console had no
// links.
pub const PAGE: &str = "https://projavalanche.com/event/";
pub const SCHEME: &str = "avalanche://event/";

// PORT(choice): 80 random bits in Crockford's base32 (no i, l, o or u, so a code read aloud or typed is not mistaken),
// lower case only: at the service's rates nobody finds a running event's code by trying (2^80 codes), and the one
// spelling keeps every reader's check a plain one. The console had no links.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct LinkCode([u8; LinkCode::LEN]);

impl std::fmt::Debug for LinkCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl LinkCode {
    pub const LEN: usize = 16;
    pub const ALPHABET: &'static [u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

    pub fn of(random: [u8; 10]) -> Self {
        let mut code = [0u8; Self::LEN];
        for (group, out) in random.as_chunks::<5>().0.iter().zip(code.as_chunks_mut::<8>().0) {
            let bits = group.iter().fold(0u64, |bits, &b| bits << 8 | u64::from(b));
            for (n, c) in out.iter_mut().enumerate() {
                *c = Self::ALPHABET[(bits >> (35 - 5 * n)) as usize & 31];
            }
        }
        Self(code)
    }

    pub fn read(text: &str) -> Option<Self> {
        let code: [u8; Self::LEN] = text.as_bytes().try_into().ok()?;
        code.iter().all(|c| Self::ALPHABET.contains(c)).then_some(Self(code))
    }

    pub fn of_link(link: &str) -> Option<Self> {
        link.strip_prefix(SCHEME).and_then(Self::read)
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or_default()
    }

    pub fn page(&self) -> String {
        format!("{PAGE}{self}")
    }
}

impl fmt::Display for LinkCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl TryFrom<String> for LinkCode {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::read(&text).ok_or("not an event's code")
    }
}

impl From<LinkCode> for String {
    fn from(code: LinkCode) -> Self {
        code.as_str().to_string()
    }
}

// PORT(choice): any player who may enter the event gets its one code (its creator's "Share event", a rider's Discord
// presence), so a link says no more than its reader may see anyway: who joins stays the service's to decide. The
// console had no links.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Share;

impl crate::Endpoint for Share {
    const PATH: &'static str = SHARE_PATH;
    const MAX_REQUEST_BYTES: usize = 64;
    const MAX_RESPONSE_BYTES: usize = 64;
    // PORT(choice): 10 000 ms, the timeout the game passes with every RiderNet command (0x2710 at its send sites); the
    // endpoint is the port's and has no timeout in the game.
    const TIMEOUT_MS: u32 = 10_000;
    type Request = ShareRequest;
    type Response = Shared;
}

// PORT(choice): the answer is the event's record as `queryEvent` gives it, so the game puts it into its own event list
// and its drop screen checks the join as any other; nothing is joined here. The console had no links.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Open;

impl crate::Endpoint for Open {
    const PATH: &'static str = OPEN_PATH;
    const MAX_REQUEST_BYTES: usize = 64;
    const MAX_RESPONSE_BYTES: usize = 2048;
    // PORT(choice): 10 000 ms as the share's.
    const TIMEOUT_MS: u32 = 10_000;
    type Request = OpenRequest;
    type Response = Opened;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShareRequest {
    pub event: EventId,
}

impl Validate for ShareRequest {
    fn validate(&self) -> Result<(), Invalid> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shared {
    pub code: LinkCode,
}

impl Validate for Shared {
    fn validate(&self) -> Result<(), Invalid> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenRequest {
    pub code: LinkCode,
}

impl Validate for OpenRequest {
    fn validate(&self) -> Result<(), Invalid> {
        Ok(())
    }
}

// PORT(choice): a player who may not enter the event is told whose friends may, by the creator's name as every player
// sees it, so a link or a Join on Discord that ends there says why (the user's decision, 2026-12-28). The console had
// no links.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Opened {
    Event(EventData),
    FriendsOf(FriendsOf),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FriendsOf {
    pub creator: AccountName,
    pub network: Network,
}

impl Validate for Opened {
    fn validate(&self) -> Result<(), Invalid> {
        match self {
            Opened::Event(event) => event.validate(),
            Opened::FriendsOf(_) => Ok(()),
        }
    }
}
