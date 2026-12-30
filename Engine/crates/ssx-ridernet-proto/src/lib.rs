mod command;
mod common;

pub mod achievements;
pub mod activityfeed;
pub mod association;
pub mod authentication;
pub mod batch;
pub mod bigworld;
pub mod blocks;
pub mod build;
pub mod chat;
pub mod error;
pub mod event_links;
pub mod event_riders;
pub mod extensions;
pub mod friend_events;
pub mod gamereporting;
pub mod geocache;
pub mod ghost;
pub mod heat;
pub mod liveevents;
pub mod locker;
pub mod notifications;
pub mod online;
pub mod public_events;
pub mod session;
pub mod social;
pub mod spectate;
pub mod stats;
pub mod switch;
pub mod useridentification;
pub mod util;
pub mod wall;

#[cfg(any(test, feature = "testkit"))]
pub mod testkit;

pub use command::{
    COMMANDS, Command, CommandInfo, Component, DecodeError, EncodeError, Endpoint, decode_request, decode_response,
    encode_request, encode_response,
};
pub use common::{AccountName, DropKey, Empty, EntityId, Invalid, Reason, Validate};
pub use error::{
    AssociationListsError, AuthenticationError, BigWorldError, ErrorAnswer, ErrorCode, LiveEventsError, Refusal,
    Suspension, UserSessionsError, UtilError,
};
pub use online::{
    BytesMethod, BytesPath, BytesRequest, ConnectionState, Offline, Online, OnlineError, Pending, PendingBytes,
    RequestId, Status,
};
pub use switch::Switch;

#[cfg(test)]
mod tests;
