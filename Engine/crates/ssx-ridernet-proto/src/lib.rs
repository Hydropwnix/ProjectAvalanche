//! RiderNet's wire types: every Blaze command the game sends in the accepted lanes, and every answer and notification
//! it reads, as JSON request and response types with their limits (`Docs/architecture/ridernet.md` §4.1, the table in
//! `Docs/architecture/ridernet-proto.md`).
//!
//! One endpoint per command, `POST /v1/<component>/<command>`, named after the image's component and command names.
//! A request carries the TDF fields the game fills, a response the fields the game reads, each named in words with its
//! tag, its Blaze type and the address of its class descriptor or of the function that fills or reads it in its doc
//! comment. A field the game neither fills nor reads is not here, and neither is one it always sends with one value
//! (a constant on the type, not a JSON field); the document lists each with its reason. A field the game fills or
//! reads whose meaning is open keeps its tag as `unk_*`.
//!
//! Every value is hostile until checked: [`decode_request`] and [`decode_response`] refuse a body over the command's
//! byte limit, unknown and duplicate fields, wrong types and numbers out of range, then run [`Validate`], which checks
//! every string, list and range the type has. No I/O and no Bevy: bytes in, values out.
//!
//! A refused request, or a command whose component answers with one of the game's decoded errors, is answered with an
//! [`ErrorAnswer`] ([`error`]); the notifications the game receives without waiting for them come by polling
//! ([`notifications`]). The service, the client and the game share both definitions.
//!
//! The game reaches RiderNet through [`Online`], the one interface between the game and any transport: it sends a
//! command with [`online::send`] and polls the [`Pending`] request each frame. [`Offline`] answers every request with
//! the offline error; the scripted transport for tests is `testkit::Scripted` (feature `testkit`).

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
