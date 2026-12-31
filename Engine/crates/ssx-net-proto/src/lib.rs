//! The multiplayer wire types. Port feature, not in the original (`Docs/architecture/multiplayer.md` §4.1, §5;
//! the crates as built: `Docs/architecture/network.md`; the wire and the join: `Docs/architecture/net-protocol.md`).
//! No Bevy and no network library: `ssx-net` registers these types with lightyear and calls the decoders on every
//! received message; the dedicated server and the client's join use the join's types and keys.
//!
//! Every decoder takes the exact byte count of its type and checks every field it can check without game data; it
//! never panics on any input (the unit tests feed it every length and pseudo-random bytes).

// blocklists (net6c): an operator's blocklist file, read by the master and by a dedicated server
pub mod blocklist_file;
pub mod chat;
pub mod control;
mod error;
pub mod info;
pub mod instance;
pub mod join;
pub mod keyfile;
pub mod keys;
// the master server's wire and the UDP query / LAN discovery (phase 5, round net5)
pub mod master;
pub mod name;
// operation (net4b): bans' and mutes' ends, the operator's remote console, the server's dynamic state, its icon
pub mod dynamic;
#[cfg(feature = "icon")]
pub mod icon;
pub mod operator;
pub mod players;
mod pose;
// props (modprops1): the props a server script placed in a running level
pub mod props;
pub mod query;
pub mod rcon;
// a server's resources on the wire (multiplayer phase 6, round net6)
pub mod resources;
pub mod round;
// world (modworld1): a level's scene as scripts set it
pub mod scene;
// the scripts' messages (multiplayer phase 7, round net7)
pub mod scripts;
pub mod ticket;
// the title update a session plays with (round tunet1)
pub mod title_update;
mod version;
pub mod watch;

pub use chat::{ChatRefusal, ClientChat, ServerChat};
pub use control::{Answer, ClientControl, Followed, GoodbyeReason, Ordered, Placement, ServerControl};
pub use error::{DecodeError, JoinError, KeyError, NameError};
pub use instance::{Appearance, GhostStyle, InstanceSpec, InstanceState, Mode, PlayerStatus, Rewinds};
pub use pose::{MAX_EXECUTION, NET_POSE_SIZE, NetPose, PoseFlag, PoseFlags, RELAYED_POSE_SIZE, RelayedPose, RiderId};
pub use round::{Check, ProgressReport, ReportKind, StandingRow, StandingState};
pub use title_update::{TitleUpdate, TitleUpdateMismatch};
pub use version::{
    API_LEVEL, DEFAULT_PORT, MAX_MESSAGE_SIZE, PROTOCOL_MAGIC, PROTOCOL_VERSION, TICK_HZ, build_id, netcode_protocol_id,
};
