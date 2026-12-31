//! BigWorld (component 0x0801): the live event's player streams (`Docs/research/ridernet/r12e-x36-bigworld-player-streams.md`,
//! `r13b-bigworld.md`). The six commands the game sends (1 `join`, 2 `leave`, 3 `requestInterestingPlayers`, 4
//! `updatePlayerStreams`, 5 `rejectInterestingPlayer`, 6 `ping`; the name switch 0x82AF7A20), the notification it reads
//! (0x65 `NotifyInterestingPlayer`, the name switch 0x82AF7B68, its handler 0x8289F5F8), the 0x28-byte `BIGD` block both
//! carry, the game's UDP packet ([`packet`]) and the port's carriage of it between a client and the service
//! ([`envelope`]).
//!
//! The session is the game's `0x828A0108` state machine (`X36` §1.6): a join gives the player its stream id (`PLID`), the
//! server's clock, the send period, the quantiser of the packed position and the UDP addresses; the game then sends its
//! position packets, asks for interesting players every 3.0 s, pings every `KEEP` seconds and leaves on teardown.

mod datagrams;
pub mod envelope;
pub mod packet;

#[cfg(any(test, feature = "testkit"))]
pub use datagrams::ScriptedDatagrams;
pub use datagrams::{Datagrams, NoDatagrams};

use std::fmt;
use std::net::{Ipv4Addr, SocketAddrV4};

use serde::{Deserialize, Serialize};

use crate::association::MAX_FRIENDS;
use crate::command::define_command;
use crate::common::{Empty, Invalid, Reason, Validate, check_finite, check_len, check_unique, invalid};
use crate::liveevents::EventId;

/// Every command's timeout: the game passes 0x2710 to each stub (join `0x828A020C`, leave `0x828A0574`'s caller,
/// command 3 `0x828A0404`, command 4 `0x82504C3C`'s caller, command 5 `0x8289F59C`, ping `0x828A04E4`).
pub const TIMEOUT_MS: u32 = 10_000;

/// The players the service offers one session over its life, at most (each a notification 0x65 record).
// PORT(choice): 256: the client adds every accepted `SNDR` to its set at manager+0x6C (0x8289F69C) and empties it only
// at the next join answer (0x8289FE18…0x8289FE40), and command 3 sends that whole set (0x828A0378…0x828A03F0), so the
// service's bound on what it offers bounds the list it is sent; a live event has fewer riders. EA's bound was its own.
pub const MAX_OFFERED: usize = 256;
/// The players one notification 0x65 carries, at most.
// PORT(choice): 16 records, each 0x28 bytes of data and its id, well within a queued notification's 4000 bytes
// (`crate::notifications::MAX_NOTIFICATION_BYTES`); the handler 0x8289F5F8 walks any count.
pub const MAX_OFFERED_AT_ONCE: usize = 16;
/// The ids one command 3 names, at most: the session's offered players and the friends the join answer adds
/// (0x8289F700 from 0x8289FF00, at most one per friend), or 3.02's heat members (X35 §2.3, at most five others).
pub const MAX_INTERESTING: usize = MAX_OFFERED + MAX_FRIENDS;
/// The pairs one command 4 names, at most: one per record the client holds, one record per offered player.
pub const MAX_STREAM_PAIRS: usize = MAX_OFFERED;
/// The UDP addresses a join answer names in `SLIP` and in `DNST`, at most.
// PORT(choice): 8: the client picks one `SLIP` entry at random (0x8289FC78 `bl 0x831500D0`) and sends a heartbeat to
// every `DNST` entry on the ping timer (0x8289F0CC…0x8289F120); the port's service names one of each. EA's lists were
// its own.
pub const MAX_ADDRESSES: usize = 8;

/// `requestInterestingPlayers`' `FLAG` bit 0x4: title update 3.02's head-to-head session (manager+0x10E0 set, X35 §2.3);
/// the client then names its heat's members in `FRND`. Retail sends 0.
pub const FLAG_HEAD_TO_HEAD: u32 = 0x4;
/// `SEND.JSET` bit 0: the position packets are sent (0x8289EEA0…0x8289EEAC test `manager+0x10C0 & 1`).
pub const SEND_STREAMS: u32 = 0x1;

/// The masks command 4 sends: 1 (the `POSI` record alone) and 3 (`POSI` and `GMPY`): the ghost updater's stores
/// 0x824FE0D4 / 0x824FE390 (1) and 0x824FE2C4 / 0x824FE444 (3), the flag-0 branch's 0x82539A20 (1).
pub const MASK_POSITION: u32 = 1;
pub const MASK_POSE: u32 = 3;

define_command! {
    /// `join`, command 1: the stub 0x828A0978 from the state-0 branch of 0x828A0108 (0x828A0214); its answer handler
    /// 0x8289FAA0, its failure 0x8289EDD8 (state 4, a retry 5000 ms later).
    Join: BigWorld "bigworld", 1 "join",
    JoinRequest => JoinResponse,
    request 256, response 1024, timeout TIMEOUT_MS
}

define_command! {
    /// `leave`, command 2: the stub 0x828A07A0 from state 3 (0x828A0574), after the socket is closed; no request
    /// fields of the game's, no answer read.
    Leave: BigWorld "bigworld", 2 "leave",
    SessionRequest => Empty,
    request 64, response 64, timeout TIMEOUT_MS
}

define_command! {
    /// `requestInterestingPlayers`, command 3: the stub 0x8244BD90 from state 2 every 3.0 s (0x828A0430; the timer
    /// reset from `[0x82101AD0]` = 3.0 at 0x828A043C); no answer read (the players come as notification 0x65).
    RequestInterestingPlayers: BigWorld "bigworld", 3 "requestInterestingPlayers",
    InterestingPlayersRequest => Empty,
    request 8192, response 64, timeout TIMEOUT_MS
}

define_command! {
    /// `updatePlayerStreams`, command 4: the stub 0x82503C90 from the sender 0x82504B98 (0x82504C3C), called by the
    /// flag-0 branch (0x82539A44) and the ghost updater (0x824FE484); no answer read.
    UpdatePlayerStreams: BigWorld "bigworld", 4 "updatePlayerStreams",
    PlayerStreamsRequest => Empty,
    request 8192, response 64, timeout TIMEOUT_MS
}

define_command! {
    /// `rejectInterestingPlayer`, command 5: the stub 0x828A0848 from 0x8289F558 (0x8289F5C8), the notification's
    /// reject branch (0x8289F6A4…0x8289F6AC) and the flag-0 branch's (0x825399A4…0x825399AC); no answer read.
    RejectInterestingPlayer: BigWorld "bigworld", 5 "rejectInterestingPlayer",
    RejectRequest => Empty,
    request 64, response 64, timeout TIMEOUT_MS
}

define_command! {
    /// `ping`, command 6: the stub 0x828A0A30 from state 2's ping timer (0x828A04EC), beside the type-0 heartbeat; its
    /// answer handler 0x8289FF40 moves the clocks.
    Ping: BigWorld "bigworld", 6 "ping",
    SessionRequest => PingResponse,
    request 64, response 64, timeout TIMEOUT_MS
}

/// The `BIGD` block, 0x28 bytes in the console's (big-endian) order: the client builds it in 0x824B57A0 and sends it as
/// the join's `DATA` (0x828A01D8…0x828A01E8, from GhostController+0x190); the server's notification 0x65 carries one per
/// player, which the validator 0x824B6430 reads. On the wire it is the 0x28 bytes written as 80 lowercase hex digits.
///
/// | offset | content | writer (0x824B57A0) | reader (0x824B6430) |
/// |---|---|---|---|
/// | +0x00 | u32 tag `0x42494744` ("BIGD") | 0x824B57CC | 0x824B64A4 (must match) |
/// | +0x04 | u32: UI value 0xA7 (0x823A0128 at 0x82422894…0x824228A4) | 0x824B57B0 | 0x824B64E0 → record+0x188C |
/// | +0x08 | u32: the high word of the hub's local user's +0x20 (0x825050B0) | 0x824B581C | 0x824B64E8 → record+0x1868 |
/// | +0x0C | u32: its low word | 0x824B580C | 0x824B64F0 → record+0x1868 |
/// | +0x10 | char[0x11]: the player's name (`strncpy` 0x82FEE5E0 of 0x11, stopping at the NUL); +0x20 = 0 | 0x824B57F8, 0x824B5804 | not tested; copied into the record (0x823A0BD0 at 0x824B6578, 0x82539528) |
/// | +0x22 | u16 `0x001A` | 0x824B57D8 | 0x824B64C0 (must match) |
/// | +0x24 | u8 1 | 0x824B57E0 | 0x824B64B0 (must match) |
/// | +0x25 | u8 flags: bit 0 = UI 0x239's +0x30 ≠ −1, bit 1 = UI 0x235's | 0x824B583C…0x824B5860 | not tested; copied with the name into the record (0x82539528 at 0x824B65A4) |
///
/// The console left the name's bytes after its NUL, +0x21 and +0x26…+0x27 as they were on its stack; the port writes
/// them 0 ([`Bigd::new`]), and the rider's level at +0x26 ([`Bigd::with_level`]). Both builds have the tag in these two
/// functions alone, 3.02's at TU2 0x8247EB50 (builder) and 0x8247F8B0 (reader), with the same writes and reads.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Bigd([u8; Bigd::BYTES]);

impl Bigd {
    pub const BYTES: usize = 0x28;
    pub const TAG: u32 = 0x4249_4744;
    /// The u16 at +0x22 and the byte at +0x24 the validator tests.
    pub const KIND: u16 = 0x001A;
    pub const VERSION: u8 = 1;
    /// The name's array: 0x11 bytes at +0x10, the last always 0, so at most 16 bytes of name.
    pub const NAME_BYTES: usize = 0x10;
    /// The flags' two bits (+0x25).
    pub const FLAGS: u8 = 0x3;

    /// The block 0x824B57A0 builds: the tag, `word` (+4), `user` (+8 high, +0xC low), `name` cut at 16 bytes
    /// (`strncpy` of 0x11 and the forced NUL at +0x20), 0x1A, 1 and the two flag bits of `flags`.
    pub fn new(word: u32, user: u64, name: &[u8], flags: u8) -> Self {
        let mut b = [0u8; Self::BYTES];
        b[0..4].copy_from_slice(&Self::TAG.to_be_bytes());
        b[4..8].copy_from_slice(&word.to_be_bytes());
        b[8..16].copy_from_slice(&user.to_be_bytes());
        let name = name.iter().take(Self::NAME_BYTES).take_while(|c| **c != 0).copied().collect::<Vec<u8>>();
        b[0x10..0x10 + name.len()].copy_from_slice(&name);
        b[0x22..0x24].copy_from_slice(&Self::KIND.to_be_bytes());
        b[0x24] = Self::VERSION;
        b[0x25] = flags & Self::FLAGS;
        Self(b)
    }

    /// The highest level the block carries.
    // PORT(choice): two digits on the spectator's card. The game's own level table ends at 10, the port's at 15; a
    // package can lengthen it.
    pub const MAX_LEVEL: u8 = 99;

    /// The block with the rider's level (from 1; 0: not told) at +0x26.
    // PORT(choice): the rider's level, for a spectator's card, in the first of the two bytes the console left as they
    // were on its stack (the builder 0x824B57A0 stores +0x00…+0x20, +0x22, +0x24 and +0x25, then copies ten words) and
    // nothing reads (the reader 0x824B6430 loads +0x00…+0x0C, the name, +0x22, +0x24 and +0x25); an older game or
    // service of the port reads or builds the block without it. The console told no level.
    pub fn with_level(mut self, level: u8) -> Self {
        self.0[0x26] = level.min(Self::MAX_LEVEL);
        self
    }

    /// The rider's level (from 1), none when it was not told or is none a game tells.
    pub fn level(&self) -> Option<u8> {
        Some(self.0[0x26]).filter(|l| (1..=Self::MAX_LEVEL).contains(l))
    }

    pub const fn from_bytes(bytes: [u8; Self::BYTES]) -> Self {
        Self(bytes)
    }

    pub const fn bytes(&self) -> &[u8; Self::BYTES] {
        &self.0
    }

    fn word_at(&self, at: usize) -> u32 {
        u32::from_be_bytes([self.0[at], self.0[at + 1], self.0[at + 2], self.0[at + 3]])
    }

    /// The validator's three tests (0x824B6430): the tag (0x824B64A4), the byte +0x24 = 1 (0x824B64B0) and the u16 +0x22
    /// = 0x1A (0x824B64C0). The length (exactly 0x28, 0x824B648C) is the type's.
    pub fn passes(&self) -> bool {
        self.word_at(0) == Self::TAG
            && self.0[0x24] == Self::VERSION
            && u16::from_be_bytes([self.0[0x22], self.0[0x23]]) == Self::KIND
    }

    /// +0x04, which the validator copies to the record's +0x188C.
    pub fn word(&self) -> u32 {
        self.word_at(4)
    }

    /// +0x08 (high) and +0x0C (low), the record's +0x1868 (0x824B64E8…0x824B6520).
    pub fn user(&self) -> u64 {
        (u64::from(self.word_at(8)) << 32) | u64::from(self.word_at(12))
    }

    /// The name's bytes up to its NUL (at most 16: +0x20 is the array's last byte).
    pub fn name(&self) -> &[u8] {
        let field = &self.0[0x10..0x10 + Self::NAME_BYTES + 1];
        let end = field.iter().position(|c| *c == 0).unwrap_or(field.len());
        &field[..end]
    }

    /// +0x25.
    pub fn flags(&self) -> u8 {
        self.0[0x25]
    }
}

impl fmt::Debug for Bigd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Bigd({})", hex(&self.0))
    }
}

/// `bytes` as lowercase hex digits.
pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        text.push(char::from(DIGITS[usize::from(b >> 4)]));
        text.push(char::from(DIGITS[usize::from(b & 0xF)]));
    }
    text
}

/// Exactly `N` bytes from `2·N` lowercase hex digits; anything else is refused.
pub(crate) fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digits = text.as_bytes();
    if digits.len() != 2 * N {
        return None;
    }
    let value = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut out = [0u8; N];
    for (o, [high, low]) in out.iter_mut().zip(digits.as_chunks::<2>().0) {
        *o = (value(*high)? << 4) | value(*low)?;
    }
    Some(out)
}

impl Serialize for Bigd {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&hex(&self.0))
    }
}

impl<'de> Deserialize<'de> for Bigd {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        unhex::<{ Bigd::BYTES }>(&text)
            .map(Self)
            .ok_or_else(|| serde::de::Error::custom("a BIGD block is 80 lowercase hex digits"))
    }
}

/// `BigWorldJoinRequest` (descriptor 0x8213BBE0) as the state-0 branch fills it (0x828A01AC…0x828A01E8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JoinRequest {
    /// `EVID` (uint32 @0x08): manager+0x104C, the live event's id the session was made with (`*(session+0x234)`,
    /// 0x824228B0).
    pub event: EventId,
    /// `DATA` (blob @0x0C): the `BIGD` block at GhostController+0x190 and its length 0x28 (0x824B54E0).
    pub data: Bigd,
}

impl Validate for JoinRequest {
    /// The block as 0x824B57A0 builds it: the validator's three tests pass, and no flag but the two it sets.
    fn validate(&self) -> Result<(), Invalid> {
        if !self.data.passes() {
            return Err(invalid("data", Reason::Inconsistent("not a BIGD block the game builds")));
        }
        if self.data.flags() & !Bigd::FLAGS != 0 {
            return Err(invalid("data", Reason::Inconsistent("a flag the game never sets")));
        }
        Ok(())
    }
}

/// A UDP address of the join answer's `SLIP` and `DNST` lists: `IpAddress`, its IPv4 address (+8, the four bytes
/// 0x8289FC9C…0x8289FCB8 put into the sockaddr) and port (+0xC, 0x8289FC8C…0x8289FC98). On the wire `a.b.c.d:port`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct UdpAddress(SocketAddrV4);

impl UdpAddress {
    /// The address, when it is one a client may send to: a unicast IPv4 address (not 0.0.0.0, not broadcast, not
    /// multicast) and a port other than 0.
    pub fn new(address: SocketAddrV4) -> Option<Self> {
        let ip = address.ip();
        let unicast = !ip.is_unspecified() && !ip.is_broadcast() && !ip.is_multicast();
        (unicast && address.port() != 0).then_some(Self(address))
    }

    pub const fn get(self) -> SocketAddrV4 {
        self.0
    }
}

impl TryFrom<String> for UdpAddress {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let address: SocketAddrV4 = text.parse().map_err(|_| "a UDP address is a.b.c.d:port")?;
        Self::new(address).ok_or("a UDP address is a unicast IPv4 address and a port other than 0")
    }
}

impl From<UdpAddress> for String {
    fn from(address: UdpAddress) -> Self {
        address.0.to_string()
    }
}

impl Default for UdpAddress {
    /// 127.0.0.1:1000, the console's local port (`[0x83837688]` = 0x3E8 at 0x8289FB6C): only for tests' values.
    fn default() -> Self {
        Self(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 1000))
    }
}

/// `BigWorldHashingConfig` (descriptor 0x8213BCB4): the packed position's quantiser (0x8289E8C0, called at 0x8289FAF4).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HashingConfig {
    /// `MINE` (float32 @0x08): the base every coordinate is taken from (quantiser +0).
    pub min: f32,
    /// `MAXE` (float32 @0x0C): with `MINE` the range whose ceil(log2) the shift is made from (quantiser +4).
    pub max: f32,
    /// `BITS` (int32 @0x10): the bits of each coordinate (quantiser +8).
    pub bits: i32,
}

/// The bits of one coordinate the port takes: three of them fill the 32-bit packed position at most.
pub const MAX_HASH_BITS: i32 = 10;

impl HashingConfig {
    /// The quantiser's shift (+0xC, 0x8289E8C0): `k − BITS`, `k` the least with `range ≤ 2^k` (1 for a range up to
    /// 2), `range` the low word of `fctidz(MAXE − MINE)` compared unsigned (0x8289E8D0…0x8289E8DC).
    pub fn shift(&self) -> i32 {
        let range = packet::fctidz_low(self.max - self.min);
        let k = (1..=31).find(|k| range <= 1u32 << k).unwrap_or(32);
        k - self.bits
    }
}

impl Validate for HashingConfig {
    /// A quantiser the port keeps defined: finite bounds, 1 to [`MAX_HASH_BITS`] bits, and a range of at least
    /// `2^BITS` and at most 2^30 (so the shift is 0 to 30, which `srw` takes as written).
    // PORT(choice): these bounds refuse a hostile answer the console's quantiser would turn into shifts of 32 and more
    // (`srw`/`slw` then give 0) or a packed word whose coordinates overlap; the service's values (`config/bigworld.rs`)
    // are within them. The console trusted EA's server.
    fn validate(&self) -> Result<(), Invalid> {
        check_finite("hashing.min", self.min)?;
        check_finite("hashing.max", self.max)?;
        if !(1..=MAX_HASH_BITS).contains(&self.bits) {
            return Err(invalid("hashing.bits", Reason::OutOfRange));
        }
        let range = self.max - self.min;
        if !(range >= (1u32 << self.bits) as f32 && range <= (1u32 << 30) as f32) {
            return Err(invalid("hashing.max", Reason::OutOfRange));
        }
        Ok(())
    }
}

/// `BigWorldSendUpdateConfig` (descriptor 0x8213C0FC) as the join answer reads it (0x8289FB3C…0x8289FBF0).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SendConfig {
    /// `JSET` (bitfield @0x08, its value word @0x0C): manager+0x10C0 (0x8289FB40); bit 0 ([`SEND_STREAMS`]) lets the
    /// position packets go.
    pub flags: u32,
    /// `MINR` (float32 @0x10): manager+0x10A8 (0x8289FBA4), seconds.
    pub min_period: f32,
    /// `MAXR` (float32 @0x14): manager+0x10AC (0x8289FBAC), seconds.
    pub max_period: f32,
    /// `CURS` (uint8 @0x18): the send period +0x10B0 = MINR + CURS/255·(MAXR − MINR) (0x8289FBB0…0x8289FBD8).
    pub current: u8,
    /// `KEEP` (uint8 @0x19, class default 0x3C): the ping period +0x10B4 in seconds (0x8289FBDC…0x8289FBF0).
    pub keep_alive: u8,
}

/// The longest period a join answer may name, in seconds.
// PORT(choice): 86 400 s (a day) on MINR and MAXR, and a ping period of at least 1 s (`KEEP` 0 would ping, heartbeat and
// send command 6 on every tick of the session, 0x828A044C…0x828A0490): a hostile answer gets no more from a client. The
// console's defaults are MINR 10 000, MAXR 10 001 and KEEP 600 (0x8289F970…0x8289F994).
pub const MAX_PERIOD_S: f32 = 86_400.0;

impl Validate for SendConfig {
    fn validate(&self) -> Result<(), Invalid> {
        check_finite("send.min_period", self.min_period)?;
        check_finite("send.max_period", self.max_period)?;
        if !(0.0..=MAX_PERIOD_S).contains(&self.min_period) {
            return Err(invalid("send.min_period", Reason::OutOfRange));
        }
        if !(self.min_period..=MAX_PERIOD_S).contains(&self.max_period) {
            return Err(invalid("send.max_period", Reason::OutOfRange));
        }
        if self.keep_alive == 0 {
            return Err(invalid("send.keep_alive", Reason::OutOfRange));
        }
        Ok(())
    }
}

/// `BigWorldJoinResponse` (descriptor 0x8213C2A4; 3.02's TU2 0x821438F4 adds `EXSN`) as the answer handler 0x8289FAA0
/// (TU2 0x8286F740) reads it, and the port's stream key. `REQI` (`BigWorldRequestInterestsConfig` @0x94) is not
/// carried: the handler reads no byte of it (its loads from the response are +0x08, +0x10, +0x14…+0x24, +0x44…+0x48,
/// +0x6C…+0x74, +0x84…+0x91; 3.02's also +0xAC…+0xB9).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JoinResponse {
    /// `TIME` (uint64 @0x08): the server's clock in milliseconds; the client keeps `TIME` + half the round trip as its
    /// stream clocks +0x1088 and +0x1090 (0x8289FAF8…0x8289FB38).
    pub time: u64,
    /// `PLID` (uint32 @0x10): the player's stream id, manager+0x1098 (0x8289FB9C), the u32 at +4 of every packet it
    /// sends.
    pub player: u32,
    /// `SLIP` (`SlaveIpAddresses` @0x14, its `LIST`): the UDP destinations, of which the client takes one at random
    /// (0x8289FC64…0x8289FCD8).
    pub servers: Vec<UdpAddress>,
    /// `DNST` (list @0x40): the heartbeat's destinations (0x8289FD08…0x8289FDD4 into manager+0x80).
    pub downstream: Vec<UdpAddress>,
    /// `HASH` (@0x64).
    pub hashing: HashingConfig,
    /// `SEND` (@0x78).
    pub send: SendConfig,
    /// `EXSN` (`BigWorldSendUpdateConfig` @0xA0, which title update 3.02 adds; `r12b-blaze.md` §5): the send
    /// configuration a 3.02 head-to-head session (session+0x10E0 set) takes in place of `SEND` (TU2 0x8286F82C…
    /// 0x8286F87C read its +0xAC…+0xB9, else `SEND`'s +0x84…+0x91). Absent for another build.
    pub head_to_head_send: Option<SendConfig>,
    /// The key of the session's datagrams ([`envelope`]); the port's.
    pub stream_key: envelope::StreamKey,
}

impl Validate for JoinResponse {
    /// A stream id other than 0 (the port's envelope names its session by it), one to [`MAX_ADDRESSES`] servers, at
    /// most [`MAX_ADDRESSES`] heartbeat destinations each of which is one of the servers, and the two configurations'
    /// checks.
    // PORT(choice): a client sends its datagrams only to the service's own addresses: a `DNST` entry that is not in
    // `SLIP` is refused, so a hostile answer cannot point a client's heartbeats at a third party. The console sent one
    // to every `DNST` entry EA's server named.
    fn validate(&self) -> Result<(), Invalid> {
        if self.player == 0 {
            return Err(invalid("player", Reason::OutOfRange));
        }
        if self.servers.is_empty() {
            return Err(invalid("servers", Reason::TooFew { min: 1, got: 0 }));
        }
        check_len("servers", &self.servers, MAX_ADDRESSES)?;
        check_len("downstream", &self.downstream, MAX_ADDRESSES)?;
        if self.downstream.iter().any(|d| !self.servers.contains(d)) {
            return Err(invalid("downstream", Reason::Inconsistent("an address that is not one of the servers")));
        }
        self.hashing.validate()?;
        self.send.validate()?;
        self.head_to_head_send.as_ref().map_or(Ok(()), Validate::validate)
    }
}

/// The session a command after the join is for: the stream id its join answer gave (`PLID`); the port's.
// PORT(choice): every command after the join names the session it is for, because the service answers an account's
// requests from any of its connections and two games of one account may each be in a session: a command of a game whose
// session ended (replaced by another game's join, or timed out) is then refused (`BIGWORLD_ERR_INVALID_STREAM_ID`)
// instead of acting on the other game's. The console's Blaze connection was its session's own; `leave` and `ping` carry
// no field of the game's (`Blaze::BigWorld` sends an empty request), commands 3 to 5 carry theirs beside this one.
pub type Session = u32;

/// `leave` and `ping`: the session alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionRequest {
    pub session: Session,
}

impl Validate for SessionRequest {
    fn validate(&self) -> Result<(), Invalid> {
        check_session(self.session)
    }
}

fn check_session(session: Session) -> Result<(), Invalid> {
    if session == 0 {
        return Err(invalid("session", Reason::OutOfRange));
    }
    Ok(())
}

/// `BigWorldInterestingPlayerRequest` (descriptor 0x8213C528) as the state-2 branch builds it (0x828A034C…0x828A03F0).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InterestingPlayersRequest {
    /// The session ([`Session`]).
    pub session: Session,
    /// `HASH` (uint32 @0x08): the local player's packed position (0x828A0370…0x828A03EC).
    pub hash: u32,
    /// `FLAG` (bitfield @0x0C, value word @0x10): 0 in retail; 3.02 sets [`FLAG_HEAD_TO_HEAD`] in a head-to-head session.
    pub flags: u32,
    /// `FRND` (list of uint32 @0x14, `mFriends`): the manager's set at +0x6C (retail) or 3.02's heat members' `UID`s
    /// (session+0x10CC while +0x10E0 is set, X35 §2.3). 3.02 copies a member's `UID` as it came, the class default 0
    /// among them, so an id may repeat.
    pub players: Vec<u32>,
}

impl Validate for InterestingPlayersRequest {
    fn validate(&self) -> Result<(), Invalid> {
        check_session(self.session)?;
        if self.flags & !FLAG_HEAD_TO_HEAD != 0 {
            return Err(invalid("flags", Reason::Inconsistent("a flag the game never sets")));
        }
        check_len("players", &self.players, MAX_INTERESTING)
    }
}

/// `BigWorldPlayerStreamMaskPair` (descriptor 0x8213BD8C), one entry of command 4's list as 0x82504B98 copies it
/// (0x82504BD0, 0x82504BDC).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreamMask {
    /// `TRGT` (uint32 @0x08): the player's stream id, the record's `SNDR` (+0x1864; the flag-0 branch's map entry +0,
    /// 0x82539A24).
    pub player: u32,
    /// `STID` (uint32 @0x0C): [`MASK_POSITION`] or [`MASK_POSE`].
    pub mask: u32,
}

impl Validate for StreamMask {
    fn validate(&self) -> Result<(), Invalid> {
        if self.mask != MASK_POSITION && self.mask != MASK_POSE {
            return Err(invalid("mask", Reason::Inconsistent("a mask the game never sends")));
        }
        Ok(())
    }
}

/// `BigWorldPlayerStreamsRequest` (descriptor 0x8213C38C).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerStreamsRequest {
    /// The session ([`Session`]).
    pub session: Session,
    /// `LIST` (@0x08, `mUpdates`): the caller's 8-byte pairs in its order (0x82504BC4…0x82504BE4), at least one: the
    /// sender sends no empty list (0x82504BF4…0x82504BF8).
    pub streams: Vec<StreamMask>,
}

impl Validate for PlayerStreamsRequest {
    fn validate(&self) -> Result<(), Invalid> {
        check_session(self.session)?;
        if self.streams.is_empty() {
            return Err(invalid("streams", Reason::TooFew { min: 1, got: 0 }));
        }
        check_len("streams", &self.streams, MAX_STREAM_PAIRS)?;
        self.streams.iter().try_for_each(Validate::validate)
    }
}

/// `BigWorldRejectInterestingPlayerRequest` (descriptor 0x8213BE00) as 0x8289F558 fills it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RejectRequest {
    /// The session ([`Session`]).
    pub session: Session,
    /// `TRGT` (uint32 @0x08): the refused player's stream id: the notification record's `SNDR` (0x8289F6A4) or the
    /// owner's map entry +0 of the record (0x825399A4: the entry maps `SNDR` → record key, 0x8253A110…0x8253A124, and
    /// the walk matches the key at +4, 0x82539960).
    pub player: u32,
}

impl Validate for RejectRequest {
    fn validate(&self) -> Result<(), Invalid> {
        check_session(self.session)
    }
}

/// `BigWorldPingResponse` (descriptor 0x8213C098) as 0x8289FF40 reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PingResponse {
    /// `TIME` (uint64 @0x08): the server's clock in milliseconds (0x8289FFA8).
    pub time: u64,
}

impl Validate for PingResponse {
    fn validate(&self) -> Result<(), Invalid> {
        Ok(())
    }
}

/// `BigWorldInterestingPlayerData` (descriptor 0x8213BD18): one record the handler 0x8289F5F8 hands the validator
/// (`SNDR` at +8, the blob's length at +0xC and data at +0x10: 0x8289F61C…0x8289F63C).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InterestingPlayer {
    /// `SNDR` (uint32 @0x08): the player's stream id, the u32 at +4 of its packets.
    pub player: u32,
    /// `DATA` (blob @0x0C): the player's `BIGD` block. The validator tests it (0x824B6430); a block that fails is the
    /// record's refusal (command 5, 0x8289F6A4), so the vocabulary carries any 0x28 bytes.
    pub data: Bigd,
}

/// Notification 0x65 `NotifyInterestingPlayer` (`BigWorldInterestingPlayerNotification`, descriptor 0x8213C308).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InterestingPlayers {
    /// The session it is for: the receiving session's `PLID`; the port's.
    // PORT(choice): the service queues a notification for an account's connections, and two games of one account may
    // each hold a session, so the notification names the session it is for and a game takes it only for its own; the
    // console's Blaze connection was its session's own.
    pub to: Session,
    /// `LIST` (@0x08, `mPlayers`): 1 to [`MAX_OFFERED_AT_ONCE`] players.
    pub players: Vec<InterestingPlayer>,
}

impl Validate for InterestingPlayers {
    fn validate(&self) -> Result<(), Invalid> {
        if self.to == 0 {
            return Err(invalid("to", Reason::OutOfRange));
        }
        if self.players.is_empty() {
            return Err(invalid("players", Reason::TooFew { min: 1, got: 0 }));
        }
        check_len("players", &self.players, MAX_OFFERED_AT_ONCE)?;
        let ids: Vec<u32> = self.players.iter().map(|p| p.player).collect();
        check_unique("players", &ids)
    }
}
