use crate::DecodeError;
use crate::round::{ProgressReport, REPORT_SIZE};

// PORT(choice): 200 bytes, a few lines of the game's popup text; tuning: the notice and refusal popups' text fields
// (phase F2), their width and line count at the fonts' widest glyphs; the original has no dedicated server.
pub const MAX_CONTROL_TEXT: usize = 200;

pub const MAX_CONTROL_SIZE: usize = 4 + max(BAN_END + MAX_CONTROL_TEXT, crate::instance::MAX_MAP_ID);

const fn max(a: usize, b: usize) -> usize {
    if a > b { a } else { b }
}

pub const MAX_PLACE_M: f32 = ssx_core::WORLD_EXTENT_M;
pub const MAX_HEADING_DEG: f32 = 360.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Placement {
    Restart,
    At { position: [f32; 3], heading: f32 },
}

impl Placement {
    pub fn check(&self) -> Result<(), DecodeError> {
        match *self {
            Self::Restart => Ok(()),
            Self::At { position, heading } => {
                let inside = |v: f32| v.is_finite() && v.abs() <= MAX_PLACE_M;
                if !position.iter().all(|&c| inside(c)) {
                    return Err(DecodeError::Field("control message: a placement's position beyond the world"));
                }
                if !(heading.is_finite() && heading.abs() <= MAX_HEADING_DEG) {
                    return Err(DecodeError::Field("control message: a placement's heading beyond ±360°"));
                }
                Ok(())
            }
        }
    }
}

const BAN_END: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GoodbyeReason {
    Kicked = 1,
    Replaced = 2,
    ServerFull = 3,
    ServerStopping = 4,
    Ticket = 5,
    ChatFlood = 6,
    Validation = 7,
    Banned = 8,
    ScriptFlood = 20,
    ScriptBacklog = 21,
}

impl GoodbyeReason {
    fn from_byte(b: u8) -> Option<Self> {
        Some(match b {
            1 => Self::Kicked,
            2 => Self::Replaced,
            3 => Self::ServerFull,
            4 => Self::ServerStopping,
            5 => Self::Ticket,
            6 => Self::ChatFlood,
            7 => Self::Validation,
            8 => Self::Banned,
            20 => Self::ScriptFlood,
            21 => Self::ScriptBacklog,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ServerControl {
    Goodbye { reason: GoodbyeReason, text: String, ban: Option<crate::operator::Expiry> },
    Welcome { rider: u16, instance: u16, chat: bool },
    StartAt { round: u16, tick: u32 },
    Invalidated { round: u16, check: crate::round::Check },
    ResourcesChanged { manifest: [u8; 32] },
    Place { round: u16, placement: Placement, rerun: bool },
    Freeze { frozen: bool },
    Character { character: String },
    Moved { rider: u16, instance: u16 },
}

impl ServerControl {
    const GOODBYE: u8 = 2;
    const WELCOME: u8 = 3;
    const START_AT: u8 = 4;
    const INVALIDATED: u8 = 5;
    const RESOURCES_CHANGED: u8 = 6;
    const PLACE: u8 = 7;
    const FREEZE: u8 = 8;
    const CHARACTER: u8 = 9;
    const MOVED: u8 = 10;
    const PLACE_AT: u8 = 1;
    const PLACE_RERUN: u8 = 2;
    const WELCOME_CHAT: u8 = 1;

    pub fn goodbye(reason: GoodbyeReason, text: &str) -> Result<Self, DecodeError> {
        check_text(text)?;
        if reason == GoodbyeReason::Banned {
            return Err(DecodeError::Field("control message: a goodbye Banned carries the ban's end"));
        }
        Ok(Self::Goodbye { reason, text: text.to_string(), ban: None })
    }

    pub fn banned(text: &str, until: crate::operator::Expiry) -> Result<Self, DecodeError> {
        check_text(text)?;
        Ok(Self::Goodbye { reason: GoodbyeReason::Banned, text: text.to_string(), ban: Some(until) })
    }

    pub fn encode(&self) -> Vec<u8> {
        let (kind, reason, payload) = match self {
            Self::Goodbye { reason, text, ban } => {
                let end = ban.map(|b| b.to_wire().to_be_bytes().to_vec()).unwrap_or_default();
                (Self::GOODBYE, *reason as u8, [end.as_slice(), text.as_bytes()].concat())
            }
            Self::Welcome { rider, instance, chat } => {
                let flags = if *chat { Self::WELCOME_CHAT } else { 0 };
                (Self::WELCOME, 0, [&rider.to_be_bytes()[..], &instance.to_be_bytes(), &[flags]].concat())
            }
            Self::StartAt { round, tick } => {
                (Self::START_AT, 0, [&round.to_be_bytes()[..], &tick.to_be_bytes()].concat())
            }
            Self::Invalidated { round, check } => (Self::INVALIDATED, check.code(), round.to_be_bytes().to_vec()),
            Self::ResourcesChanged { manifest } => (Self::RESOURCES_CHANGED, 0, manifest.to_vec()),
            Self::Place { round, placement, rerun } => {
                let mut p = round.to_be_bytes().to_vec();
                let mut flags = 0;
                if *rerun {
                    flags |= Self::PLACE_RERUN;
                }
                if let Placement::At { position, heading } = placement {
                    flags |= Self::PLACE_AT;
                    for v in position.iter().chain([heading]) {
                        p.extend_from_slice(&v.to_be_bytes());
                    }
                }
                (Self::PLACE, flags, p)
            }
            Self::Freeze { frozen } => (Self::FREEZE, u8::from(*frozen), Vec::new()),
            Self::Character { character } => (Self::CHARACTER, 0, character.as_bytes().to_vec()),
            Self::Moved { rider, instance } => {
                (Self::MOVED, 0, [&rider.to_be_bytes()[..], &instance.to_be_bytes()].concat())
            }
        };
        let mut out = Vec::with_capacity(4 + payload.len());
        out.extend_from_slice(&[kind, reason]);
        out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        out.extend_from_slice(&payload);
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        if bytes.len() < 4 || bytes.len() > MAX_CONTROL_SIZE {
            return Err(DecodeError::Size { kind: "control message", expected: MAX_CONTROL_SIZE, actual: bytes.len() });
        }
        let len = usize::from(u16::from_be_bytes([bytes[2], bytes[3]]));
        if len != bytes.len() - 4 {
            return Err(DecodeError::Field("control message: the text length does not match"));
        }
        if bytes[0] == Self::WELCOME {
            return match (bytes[1], &bytes[4..]) {
                (0, &[r0, r1, i0, i1, flags]) if flags & !Self::WELCOME_CHAT == 0 => Ok(Self::Welcome {
                    rider: u16::from_be_bytes([r0, r1]),
                    instance: u16::from_be_bytes([i0, i1]),
                    chat: flags & Self::WELCOME_CHAT != 0,
                }),
                _ => Err(DecodeError::Field("control message: a welcome is a rider, an instance and its flags")),
            };
        }
        if bytes[0] == Self::START_AT {
            return match (bytes[1], &bytes[4..]) {
                (0, &[r0, r1, t0, t1, t2, t3]) => Ok(Self::StartAt {
                    round: u16::from_be_bytes([r0, r1]),
                    tick: u32::from_be_bytes([t0, t1, t2, t3]),
                }),
                _ => Err(DecodeError::Field("control message: a start is a round and a tick")),
            };
        }
        if bytes[0] == Self::INVALIDATED {
            return match (crate::round::Check::from_code(bytes[1]), &bytes[4..]) {
                (Some(check), &[r0, r1]) => Ok(Self::Invalidated { round: u16::from_be_bytes([r0, r1]), check }),
                _ => Err(DecodeError::Field("control message: an invalidation is a known check and a round")),
            };
        }
        if bytes[0] == Self::RESOURCES_CHANGED {
            return match (bytes[1], <[u8; 32]>::try_from(&bytes[4..])) {
                (0, Ok(manifest)) => Ok(Self::ResourcesChanged { manifest }),
                _ => Err(DecodeError::Field("control message: a change of resources is the manifest's hash")),
            };
        }
        if let Some(world) = Self::decode_world(bytes[0], bytes[1], &bytes[4..]) {
            return world;
        }
        if bytes[0] != Self::GOODBYE {
            return Err(DecodeError::Field("control message: unknown kind"));
        }
        let reason = GoodbyeReason::from_byte(bytes[1]).ok_or(DecodeError::Field("control message: unknown reason"))?;
        let (ban, text) = match reason {
            GoodbyeReason::Banned => match bytes[4..].split_first_chunk::<BAN_END>() {
                Some((end, text)) => (Some(crate::operator::Expiry::from_wire(u64::from_be_bytes(*end))), text),
                None => return Err(DecodeError::Field("control message: a goodbye Banned without the ban's end")),
            },
            _ => (None, &bytes[4..]),
        };
        let text =
            core::str::from_utf8(text).map_err(|_| DecodeError::Field("control message: the text is not UTF-8"))?;
        check_text(text)?;
        Ok(Self::Goodbye { reason, text: text.to_string(), ban })
    }

    fn decode_world(kind: u8, reason: u8, payload: &[u8]) -> Option<Result<Self, DecodeError>> {
        let field = |what: &'static str| Err(DecodeError::Field(what));
        Some(match kind {
            Self::PLACE => {
                if reason & !(Self::PLACE_AT | Self::PLACE_RERUN) != 0 {
                    return Some(field("control message: a placement's unknown flags"));
                }
                let (at, rerun) = (reason & Self::PLACE_AT != 0, reason & Self::PLACE_RERUN != 0);
                if at && rerun {
                    return Some(field("control message: a re-run restarts at the level's start, not at a place"));
                }
                if payload.len() != 2 + if at { 16 } else { 0 } {
                    return Some(field("control message: a placement is a round and its place"));
                }
                let round = u16::from_be_bytes([payload[0], payload[1]]);
                let mut rest = &payload[2..];
                let mut word = || {
                    let (w, r) = rest.split_first_chunk::<4>()?;
                    rest = r;
                    Some(*w)
                };
                let placement = if at {
                    let mut v = [0.0f32; 4];
                    for x in &mut v {
                        *x = word().map_or(f32::NAN, f32::from_be_bytes);
                    }
                    Placement::At { position: [v[0], v[1], v[2]], heading: v[3] }
                } else {
                    Placement::Restart
                };
                if let Err(e) = placement.check() {
                    return Some(Err(e));
                }
                Ok(Self::Place { round, placement, rerun })
            }
            Self::FREEZE => match (reason, payload) {
                (0 | 1, []) => Ok(Self::Freeze { frozen: reason == 1 }),
                _ => field("control message: a freeze is its flag alone"),
            },
            Self::CHARACTER => match core::str::from_utf8(payload) {
                Ok(id) if reason == 0 && character_id(id) => Ok(Self::Character { character: id.to_string() }),
                _ => field("control message: a character is a rider's content id (`<namespace>:character/<path>`)"),
            },
            Self::MOVED => match (reason, payload) {
                (0, &[r0, r1, i0, i1]) => {
                    Ok(Self::Moved { rider: u16::from_be_bytes([r0, r1]), instance: u16::from_be_bytes([i0, i1]) })
                }
                _ => field("control message: a move is a rider and an instance"),
            },
            _ => return None,
        })
    }
}

pub fn character_id(id: &str) -> bool {
    crate::instance::content_id(id, "character").is_ok()
}

#[derive(Clone, Debug, PartialEq)]
pub enum ClientControl {
    Appearance(crate::instance::Appearance),
    Loaded { round: u16 },
    Ready { round: u16, sample: Box<crate::NetPose>, second: Box<crate::NetPose> },
    LevelLeft,
    StartAck { round: u16 },
    Report(Box<ProgressReport>),
    Followed(Followed),
    Answered(Answer),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Followed {
    Rerun = 1,
    Moved = 2,
}

impl Followed {
    fn from_byte(b: u8) -> Option<Self> {
        match b {
            1 => Some(Self::Rerun),
            2 => Some(Self::Moved),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ordered {
    Place = 1,
    Character = 2,
    Move = 3,
}

impl Ordered {
    fn from_byte(b: u8) -> Option<Self> {
        match b {
            1 => Some(Self::Place),
            2 => Some(Self::Character),
            3 => Some(Self::Move),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Place => "placement",
            Self::Character => "character",
            Self::Move => "move",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub order: Ordered,
    pub refusal: Option<String>,
}

impl Answer {
    pub fn done(order: Ordered) -> Self {
        Self { order, refusal: None }
    }

    pub fn refused(order: Ordered, why: &str) -> Self {
        let mut text = String::new();
        for c in why.chars().filter(|c| !c.is_control()) {
            if text.len() + c.len_utf8() > MAX_CONTROL_TEXT {
                break;
            }
            text.push(c);
        }
        if text.is_empty() {
            text.push_str("refused");
        }
        Self { order, refusal: Some(text) }
    }
}

impl ClientControl {
    const APPEARANCE: u8 = 1;
    const LOADED: u8 = 2;
    const READY: u8 = 3;
    const LEVEL_LEFT: u8 = 4;
    const START_ACK: u8 = 5;
    const REPORT: u8 = 6;
    const FOLLOWED: u8 = 7;
    const ANSWERED: u8 = 8;
    const READY_SIZE: usize = 2 + 2 * crate::NET_POSE_SIZE;
    pub const MAX_SIZE: usize = 3 + if Self::READY_SIZE > REPORT_SIZE { Self::READY_SIZE } else { REPORT_SIZE };

    pub fn encode(&self) -> Vec<u8> {
        let (kind, payload): (u8, Vec<u8>) = match self {
            Self::Appearance(a) => (Self::APPEARANCE, a.encode().to_vec()),
            Self::Loaded { round } => (Self::LOADED, round.to_be_bytes().to_vec()),
            Self::Ready { round, sample, second } => {
                let mut p = round.to_be_bytes().to_vec();
                p.extend_from_slice(&sample.encode());
                p.extend_from_slice(&second.encode());
                (Self::READY, p)
            }
            Self::LevelLeft => (Self::LEVEL_LEFT, Vec::new()),
            Self::StartAck { round } => (Self::START_ACK, round.to_be_bytes().to_vec()),
            Self::Report(r) => (Self::REPORT, r.encode().to_vec()),
            Self::Followed(f) => (Self::FOLLOWED, vec![*f as u8]),
            Self::Answered(a) => {
                let mut p = vec![a.order as u8, u8::from(a.refusal.is_some())];
                p.extend_from_slice(a.refusal.as_deref().unwrap_or_default().as_bytes());
                (Self::ANSWERED, p)
            }
        };
        let mut out = Vec::with_capacity(3 + payload.len());
        out.push(kind);
        out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        out.extend_from_slice(&payload);
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        if bytes.len() > Self::MAX_SIZE {
            return Err(DecodeError::Size {
                kind: "client control message",
                expected: Self::MAX_SIZE,
                actual: bytes.len(),
            });
        }
        let Some((&[kind, l0, l1], payload)) = bytes.split_first_chunk::<3>() else {
            return Err(DecodeError::Size { kind: "client control message", expected: 3, actual: bytes.len() });
        };
        if usize::from(u16::from_be_bytes([l0, l1])) != payload.len() {
            return Err(DecodeError::Field("client control message: the length does not match"));
        }
        let round = || match payload {
            &[r0, r1] => Ok(u16::from_be_bytes([r0, r1])),
            _ => Err(DecodeError::Field("client control message: a round is 2 bytes")),
        };
        match kind {
            Self::APPEARANCE => Ok(Self::Appearance(crate::instance::Appearance::decode(payload)?)),
            Self::LOADED => Ok(Self::Loaded { round: round()? }),
            Self::READY => match payload.split_first_chunk::<2>() {
                Some((&r, samples)) if payload.len() == Self::READY_SIZE => {
                    let (sample, second) = samples.split_at(crate::NET_POSE_SIZE);
                    Ok(Self::Ready {
                        round: u16::from_be_bytes(r),
                        sample: Box::new(crate::NetPose::decode(sample)?),
                        second: Box::new(crate::NetPose::decode(second)?),
                    })
                }
                _ => Err(DecodeError::Field("client control message: `Ready` is a round and two samples")),
            },
            Self::LEVEL_LEFT if payload.is_empty() => Ok(Self::LevelLeft),
            Self::START_ACK => Ok(Self::StartAck { round: round()? }),
            Self::REPORT => Ok(Self::Report(Box::new(ProgressReport::decode(payload)?))),
            Self::FOLLOWED => match payload {
                &[b] => Followed::from_byte(b)
                    .map(Self::Followed)
                    .ok_or(DecodeError::Field("client control message: `Followed` names an unknown order")),
                _ => Err(DecodeError::Field("client control message: `Followed` is one byte")),
            },
            Self::ANSWERED => match payload {
                &[o, outcome, ref reason @ ..] => {
                    let order = Ordered::from_byte(o)
                        .ok_or(DecodeError::Field("client control message: `Answered` names an unknown order"))?;
                    let refusal = match (outcome, reason) {
                        (0, []) => None,
                        (1, [_, ..]) => {
                            let text = core::str::from_utf8(reason).map_err(|_| {
                                DecodeError::Field("client control message: an answer's reason is not UTF-8")
                            })?;
                            check_text(text)?;
                            Some(text.to_string())
                        }
                        _ => {
                            return Err(DecodeError::Field(
                                "client control message: an answer is carried out (no reason) or refused (a reason)",
                            ));
                        }
                    };
                    Ok(Self::Answered(Answer { order, refusal }))
                }
                _ => Err(DecodeError::Field("client control message: `Answered` is an order and an outcome")),
            },
            _ => Err(DecodeError::Field("client control message: unknown kind or a payload it does not have")),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Appearance(_) => "its look",
            Self::Loaded { .. } => "loaded",
            Self::Ready { .. } => "ready",
            Self::LevelLeft => "level left",
            Self::StartAck { .. } => "the start's acknowledgement",
            Self::Report(r) => r.kind.name(),
            Self::Followed(Followed::Rerun) => "the re-run's acknowledgement",
            Self::Followed(Followed::Moved) => "the move's acknowledgement",
            Self::Answered(_) => "an order's answer",
        }
    }
}

fn check_text(text: &str) -> Result<(), DecodeError> {
    if text.len() > MAX_CONTROL_TEXT {
        return Err(DecodeError::Text { kind: "control message", detail: format!("{} bytes of text", text.len()) });
    }
    if let Some(c) = text.chars().find(|c| c.is_control()) {
        return Err(DecodeError::Text { kind: "control message", detail: format!("control character {c:?}") });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_bytes_never_panic_and_round_trips_hold() {
        let good = [
            ServerControl::goodbye(GoodbyeReason::Kicked, "").unwrap(),
            ServerControl::goodbye(GoodbyeReason::ChatFlood, "too many chat lines").unwrap(),
            ServerControl::Welcome { rider: 0x1234, instance: 7, chat: true },
            ServerControl::Welcome { rider: 0, instance: 1, chat: false },
            ServerControl::StartAt { round: 7, tick: 0xDEAD_BEEF },
            ServerControl::StartAt { round: u16::MAX, tick: 0 },
            ServerControl::goodbye(GoodbyeReason::Validation, "validation: a clock that does not match").unwrap(),
            ServerControl::Invalidated { round: 9, check: crate::Check::Clock },
            ServerControl::Invalidated { round: u16::MAX, check: crate::Check::Tricks },
            ServerControl::ResourcesChanged { manifest: [0xAB; 32] },
            ServerControl::ResourcesChanged { manifest: [0; 32] },
            ServerControl::banned("griefing", crate::operator::Expiry::from_wire(1_794_076_500)).unwrap(),
            ServerControl::banned(&"b".repeat(MAX_CONTROL_TEXT), crate::operator::Expiry::Never).unwrap(),
        ];
        for m in &good {
            assert_eq!(ServerControl::decode(&m.encode()).as_ref(), Ok(m));
        }
        let mut x = 0x2545_F491_4F6C_DD1Du64;
        for len in 0..300usize {
            for _ in 0..200 {
                let bytes: Vec<u8> = (0..len)
                    .map(|_| {
                        x ^= x << 13;
                        x ^= x >> 7;
                        x ^= x << 17;
                        x as u8
                    })
                    .collect();
                if let Ok(m) = ServerControl::decode(&bytes) {
                    assert_eq!(m.encode(), bytes);
                }
            }
        }
        for bad in [
            &[1u8, 0, 0, 0][..],
            &[1, 0, 0, 1, b'a'],
            &[2, 0, 0, 0],
            &[2, 9, 0, 0],
            &[2, 8, 0, 0],
            &[2, 8, 0, 7, 0, 0, 0, 0, 0, 0, 0],
            &[2, 8, 0, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0x0A],
            &[2, 1, 0, 1, 0x0A],
            &[3, 0, 0, 0],
            &[2, 1, 0, 2, b'a'],
            &[3, 1, 0, 5, 0, 1, 0, 1, 0],
            &[3, 0, 0, 4, 0, 1, 0, 1],
            &[3, 0, 0, 5, 0, 1, 0, 1, 2],
            &[3, 0, 0, 5, 0, 1, 0, 1, 0x81],
            &[3, 0, 0, 6, 0, 1, 0, 1, 1, 0],
            &[4, 1, 0, 6, 0, 1, 0, 0, 0, 1],
            &[4, 0, 0, 5, 0, 1, 0, 0, 0],
            &[4, 0, 0, 7, 0, 1, 0, 0, 0, 1, 0],
            &[5, 0, 0, 0],
            &[5, 0, 0, 2, 0, 1],
            &[5, 7, 0, 2, 0, 1],
            &[5, 1, 0, 1, 0],
            &[5, 1, 0, 3, 0, 1, 0],
            &[6, 0, 0, 0],
        ] {
            assert!(ServerControl::decode(bad).is_err(), "{bad:?}");
        }
        assert!(ServerControl::goodbye(GoodbyeReason::Kicked, &"a".repeat(MAX_CONTROL_TEXT + 1)).is_err());
        let changed = |reason: u8, len: usize| {
            let mut b = vec![6u8, reason];
            b.extend_from_slice(&(len as u16).to_be_bytes());
            b.extend(std::iter::repeat_n(0xAB, len));
            ServerControl::decode(&b)
        };
        assert!(changed(0, 32).is_ok());
        for (reason, len) in [(1, 32), (0, 31), (0, 33), (0, 0)] {
            assert!(changed(reason, len).is_err(), "{reason} {len}");
        }
        assert!(ServerControl::goodbye(GoodbyeReason::Banned, "x").is_err());
        assert_eq!(
            ServerControl::decode(&[2, 8, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0]),
            Ok(ServerControl::Goodbye {
                reason: GoodbyeReason::Banned,
                text: String::new(),
                ban: Some(crate::operator::Expiry::Never)
            })
        );
    }

    #[test]
    fn world_controls_are_strict() {
        let long = format!("ava:character/{}", "x".repeat(crate::instance::MAX_MAP_ID - 14));
        let good = [
            ServerControl::Place { round: 3, placement: Placement::Restart, rerun: false },
            ServerControl::Place { round: u16::MAX, placement: Placement::Restart, rerun: true },
            ServerControl::Place {
                round: 0,
                placement: Placement::At { position: [1.5, -2.0, MAX_PLACE_M], heading: -360.0 },
                rerun: false,
            },
            ServerControl::Place {
                round: u16::MAX,
                placement: Placement::At { position: [0.0; 3], heading: 90.0 },
                rerun: false,
            },
            ServerControl::Freeze { frozen: true },
            ServerControl::Freeze { frozen: false },
            ServerControl::Character { character: "ssx:character/elise".into() },
            ServerControl::Character { character: long.clone() },
            ServerControl::Moved { rider: 7, instance: 9 },
        ];
        for m in &good {
            let b = m.encode();
            assert!(b.len() <= MAX_CONTROL_SIZE, "{m:?}");
            assert_eq!(ServerControl::decode(&b).as_ref(), Ok(m));
        }
        assert_eq!(ServerControl::Character { character: long }.encode().len(), MAX_CONTROL_SIZE);
        let place = |flags: u8, payload: &[u8]| {
            let mut b = vec![7u8, flags];
            b.extend_from_slice(&(payload.len() as u16).to_be_bytes());
            b.extend_from_slice(payload);
            ServerControl::decode(&b)
        };
        let at = |v: [f32; 4]| -> Vec<u8> {
            let mut p = vec![0, 1];
            for x in v {
                p.extend_from_slice(&x.to_be_bytes());
            }
            p
        };
        assert!(place(0, &[0, 1]).is_ok());
        assert!(place(4, &[0, 1]).is_err(), "unknown flags");
        assert!(place(2, &[0, 1]).is_ok(), "a re-run: its start follows (`StartAt`)");
        assert!(place(2, &[0, 1, 0, 0, 0, 1]).is_err(), "a re-run carries no tick");
        assert!(place(0, &[0, 1, 0, 0, 0, 1]).is_err(), "trailing bytes");
        assert!(place(3, &at([1.0, 2.0, 3.0, 4.0])).is_err(), "a re-run at a place");
        assert!(place(1, &at([1.0, 2.0, 3.0, 4.0])).is_ok());
        assert!(place(1, &at([f32::NAN, 2.0, 3.0, 4.0])).is_err(), "not finite");
        assert!(place(1, &at([MAX_PLACE_M * 2.0, 2.0, 3.0, 4.0])).is_err(), "beyond the world");
        assert!(place(1, &at([1.0, 2.0, 3.0, 361.0])).is_err(), "a heading beyond 360");
        assert!(place(1, &at([1.0, 2.0, 3.0, f32::INFINITY])).is_err());
        for bad in [
            &[8u8, 2, 0, 0][..],
            &[8, 1, 0, 1, 0],
            &[9, 0, 0, 0],
            &[9, 1, 0, 4, b'a', b':', b'b', b'c'],
            &[10, 0, 0, 3, 0, 1, 0],
            &[10, 1, 0, 4, 0, 1, 0, 2],
            &[10, 0, 0, 5, 0, 1, 0, 2, 0],
        ] {
            assert!(ServerControl::decode(bad).is_err(), "{bad:?}");
        }
        let id = |s: &str| {
            let mut b = vec![9u8, 0];
            b.extend_from_slice(&(s.len() as u16).to_be_bytes());
            b.extend_from_slice(s.as_bytes());
            ServerControl::decode(&b)
        };
        assert!(id("ssx:character/elise").is_ok());
        for bad in ["ssx:map/elise", "ssx:character/", "SSX:character/elise", "ssx:character/../x", "elise"] {
            assert!(id(bad).is_err(), "{bad}");
        }
        let mut x = 0xD1B5_4A32_D192_ED03u64;
        let mut decoded = 0;
        for k in 0..200_000u32 {
            let kind = 7 + (k % 4) as u8;
            let len = (k / 4 % 40) as usize;
            let mut b = vec![kind, (x % 4) as u8];
            b.extend_from_slice(&(len as u16).to_be_bytes());
            b.extend((0..len).map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            }));
            if let Ok(m) = ServerControl::decode(&b) {
                decoded += 1;
                assert_eq!(m.encode(), b);
            }
        }
        assert!(decoded > 0);
    }

    #[test]
    fn followed_is_strict() {
        for f in [Followed::Rerun, Followed::Moved] {
            let b = ClientControl::Followed(f).encode();
            assert_eq!(b, [7, 0, 1, f as u8]);
            assert_eq!(ClientControl::decode(&b), Ok(ClientControl::Followed(f)));
        }
        let mut decoded = 0;
        for len in 0..4u16 {
            for v in 0..=255u8 {
                let mut b = vec![7u8];
                b.extend_from_slice(&len.to_be_bytes());
                b.extend(std::iter::repeat_n(v, usize::from(len)));
                if let Ok(m) = ClientControl::decode(&b) {
                    assert_eq!(m.encode(), b);
                    decoded += 1;
                }
            }
        }
        assert_eq!(decoded, 2, "one byte, 1 or 2");
    }

    #[test]
    fn answered_is_strict() {
        let longest = "é".repeat(MAX_CONTROL_TEXT / 2);
        for order in [Ordered::Place, Ordered::Character, Ordered::Move] {
            for a in [Answer::done(order), Answer::refused(order, "x"), Answer::refused(order, &longest)] {
                let b = ClientControl::Answered(a.clone()).encode();
                assert_eq!(b[0], 8);
                assert_eq!(ClientControl::decode(&b), Ok(ClientControl::Answered(a)));
            }
        }
        let refused = |payload: &[u8]| {
            let mut b = vec![8u8];
            b.extend_from_slice(&(payload.len() as u16).to_be_bytes());
            b.extend_from_slice(payload);
            ClientControl::decode(&b).is_err()
        };
        assert!(refused(&[]));
        assert!(refused(&[1]));
        assert!(refused(&[0, 0]), "no order 0");
        assert!(refused(&[4, 0]), "no order 4");
        assert!(refused(&[1, 2]), "no outcome 2");
        assert!(refused(&[1, 0, b'x']), "a carried-out answer has no reason");
        assert!(refused(&[1, 1]), "a refusal has a reason");
        assert!(refused(&[1, 1, 0xFF]), "not UTF-8");
        assert!(refused(&[1, 1, b'a', b'\n']), "a control character");
        let mut over = vec![1u8, 1];
        over.extend(std::iter::repeat_n(b'a', MAX_CONTROL_TEXT + 1));
        assert!(refused(&over));
        let mut decoded = 0;
        for order in 0..=255u8 {
            for outcome in 0..=255u8 {
                for tail in [&[][..], &b"r"[..]] {
                    let mut p = vec![order, outcome];
                    p.extend_from_slice(tail);
                    if !refused(&p) {
                        decoded += 1;
                    }
                }
            }
        }
        assert_eq!(decoded, 6, "three orders, carried out without a reason or refused with one");
        let cut = Answer::refused(Ordered::Move, &format!("a\u{7}{}", "€".repeat(MAX_CONTROL_TEXT)));
        let text = cut.refusal.expect("a reason");
        assert!(text.len() <= MAX_CONTROL_TEXT && text.len() > MAX_CONTROL_TEXT - 3 && text.starts_with("a€"));
        assert_eq!(Answer::refused(Ordered::Place, "\n").refusal.as_deref(), Some("refused"));
    }

    fn sample() -> crate::NetPose {
        let mut b = [0u8; ssx_formats::ghost::POSE_BLOCK_SIZE];
        b[12..16].copy_from_slice(&1.0f32.to_be_bytes());
        b[0x48..0x4C].copy_from_slice(&1.0f32.to_be_bytes());
        let block = ssx_formats::ghost::PoseBlock::parse(&b).expect("240 bytes parse");
        crate::NetPose::new(900, crate::PoseFlags::default(), block).expect("a sample")
    }

    #[test]
    fn client_control_is_strict() {
        let a = crate::instance::Appearance::new(0x405D_C1D5, 3).unwrap();
        let report = ProgressReport {
            instance: 1,
            round: 3,
            kind: crate::round::ReportKind::Finish,
            split: None,
            clock_ms: 75_000,
            points: 10,
            descent_mm: 1_000_000,
            rewinds: 2,
            loops: 0,
            sample: sample(),
        };
        let good = [
            ClientControl::Appearance(a),
            ClientControl::Loaded { round: 0 },
            ClientControl::Ready {
                round: 65_535,
                sample: Box::new(sample()),
                second: Box::new(sample().with_execution(2).expect("an execution")),
            },
            ClientControl::LevelLeft,
            ClientControl::StartAck { round: 9 },
            ClientControl::Report(Box::new(report.clone())),
        ];
        for m in &good {
            assert_eq!(ClientControl::decode(&m.encode()).as_ref(), Ok(m));
            assert!(m.encode().len() <= ClientControl::MAX_SIZE);
        }
        assert_eq!(good[2].encode().len(), ClientControl::MAX_SIZE);
        assert_eq!(ClientControl::Report(Box::new(report.clone())).encode().len(), 3 + REPORT_SIZE);
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        for len in 0..16usize {
            for _ in 0..20_000 {
                let bytes: Vec<u8> = (0..len)
                    .map(|_| {
                        x ^= x << 13;
                        x ^= x >> 7;
                        x ^= x << 17;
                        (x % 8) as u8
                    })
                    .collect();
                if let Ok(m) = ClientControl::decode(&bytes) {
                    assert_eq!(m.encode(), bytes);
                }
            }
        }
        for bad in [
            &[][..],
            &[2],
            &[2, 0],
            &[2, 0, 0],
            &[2, 0, 1, 0],
            &[3, 0, 3, 0, 0, 0],
            &[3, 0, 2, 0, 1],
            &[4, 0, 1, 0],
            &[5, 0, 0],
            &[7, 0, 0],
            &[1, 0, 6, 0, 0, 0, 1, 0, 4],
            &[1, 0, 5, 0, 0, 0, 1, 0],
            &[1, 0, 7, 0, 0, 0, 1, 0, 1, 0],
            &[6, 0, 0],
            &[6, 0, 2, 0, 0],
        ] {
            assert!(ClientControl::decode(bad).is_err(), "{bad:?}");
        }
        let mut one = 7u16.to_be_bytes().to_vec();
        one.extend_from_slice(&sample().encode());
        let mut seven = vec![3, 0, 0];
        seven[1..3].copy_from_slice(&(one.len() as u16).to_be_bytes());
        seven.extend_from_slice(&one);
        assert!(ClientControl::decode(&seven).is_err());
        let ready = ClientControl::Ready { round: 7, sample: Box::new(sample()), second: Box::new(sample()) }.encode();
        assert_eq!(ready.len(), 3 + 2 + 2 * crate::NET_POSE_SIZE);
        let mut short = ready.clone();
        short.pop();
        let len = (short.len() - 3) as u16;
        short[1..3].copy_from_slice(&len.to_be_bytes());
        assert!(ClientControl::decode(&short).is_err());
        let mut long = ready;
        long.push(0);
        let len = (long.len() - 3) as u16;
        long[1..3].copy_from_slice(&len.to_be_bytes());
        assert!(ClientControl::decode(&long).is_err());
        let bytes = ClientControl::Report(Box::new(report)).encode();
        let mut short = bytes.clone();
        short.pop();
        assert!(ClientControl::decode(&short).is_err());
        let mut long = bytes.clone();
        long.push(0);
        assert!(ClientControl::decode(&long).is_err());
        let mut lying = bytes;
        lying[1..3].copy_from_slice(&u16::MAX.to_be_bytes());
        assert!(ClientControl::decode(&lying).is_err());
        assert!(ClientControl::decode(&vec![6u8; ClientControl::MAX_SIZE + 1]).is_err());
    }
}
