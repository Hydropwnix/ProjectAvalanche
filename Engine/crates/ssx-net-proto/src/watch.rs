//! What a player tells a server beside the messages of protocol 16: its choice to watch or to ride, and its rider's
//! level; and the riders' levels a server tells the clients that told theirs.
// Docs/architecture/net-protocol.md §36

// PORT(choice): these go as events without a package on the script channel, not as control messages of their own, so the
// protocol's version stays 16. Every server that speaks 16 takes them: it was in the project's public builds 1 to 16
// alone (the releases up to 0.4.4 speak 12 to 15 and refuse a client of 16 at the join), whose code for them is the
// same: a server with a script host refuses such an event ("an event without its package"), counts it and logs a line, a
// server without one drops it, and neither ends the connection, as both do for a control message they do not know. The
// answer to a choice is the player's status; the levels go to nobody who did not tell its own, so no older client gets
// the event. The original has no spectator and no server.

use std::collections::BTreeMap;

use crate::info::MAX_ANNOUNCED_PLAYERS;
use crate::scripts::{ScriptBody, ScriptItem};

const WATCH: &str = "avalanche:watch";
const LEVEL: &str = "avalanche:level";
const LEVELS: &str = "avalanche:levels";

// PORT(choice): the highest level taken from the wire: two digits on the spectator's card. The game's own table ends at
// 10, the port's at 15; a package can lengthen it.
pub const MAX_LEVEL: u8 = 99;

fn event(name: &str, args: Vec<u8>) -> ScriptItem {
    ScriptItem { package: None, body: ScriptBody::Event { name: name.into(), source: 1, args } }
}

/// An event's name and bytes, when it has no package.
fn read(item: &ScriptItem) -> Option<(&str, &[u8])> {
    match &item.body {
        ScriptBody::Event { name, args, .. } if item.package.is_none() => Some((name, args)),
        _ => None,
    }
}

/// The player's choice to watch (`on`) or to ride.
pub fn request(on: bool) -> ScriptItem {
    event(WATCH, vec![u8::from(on)])
}

/// The level of the player's rider, from 1; none for a rider without one (a package's).
pub fn own_level(level: Option<u8>) -> ScriptItem {
    event(LEVEL, vec![level.map_or(0, |l| l.min(MAX_LEVEL))])
}

/// What an item of a client says of itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Watch(bool),
    Level(Option<u8>),
}

impl Said {
    /// None for any other item: a script's, or one that does not read.
    pub fn of(item: &ScriptItem) -> Option<Self> {
        match read(item)? {
            (WATCH, &[on @ (0 | 1)]) => Some(Self::Watch(on == 1)),
            (LEVEL, &[level @ 0..=MAX_LEVEL]) => Some(Self::Level((level > 0).then_some(level))),
            _ => None,
        }
    }
}

/// The levels by rider number, every one the server was told: three bytes each (the number's two, big-endian).
pub fn levels(of: &BTreeMap<u16, u8>) -> ScriptItem {
    let most = MAX_ANNOUNCED_PLAYERS as usize;
    let bytes =
        of.iter().take(most).flat_map(|(rider, level)| [rider.to_be_bytes()[0], rider.to_be_bytes()[1], *level]);
    event(LEVELS, bytes.collect())
}

/// The levels an item of a server carries, in place of those before; none for any other item.
pub fn told_levels(item: &ScriptItem) -> Option<BTreeMap<u16, u8>> {
    let (LEVELS, args) = read(item)? else { return None };
    let (rows, rest) = args.as_chunks::<3>();
    let sound = rest.is_empty()
        && rows.len() <= MAX_ANNOUNCED_PLAYERS as usize
        && rows.iter().all(|r| (1..=MAX_LEVEL).contains(&r[2]));
    sound.then(|| rows.iter().map(|&[a, b, level]| (u16::from_be_bytes([a, b]), level)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scripts::Direction;

    #[test]
    fn what_a_player_says_reads_back_and_nothing_else_does() {
        let said = |item: &ScriptItem| {
            let bytes = item.encode().expect("encodes");
            Said::of(&ScriptItem::decode(&bytes, Direction::ToServer).expect("a client's item"))
        };
        assert_eq!([false, true].map(|on| said(&request(on))), [Some(Said::Watch(false)), Some(Said::Watch(true))]);
        assert_eq!(said(&own_level(None)), Some(Said::Level(None)));
        assert_eq!(said(&own_level(Some(15))), Some(Said::Level(Some(15))));
        assert_eq!(said(&own_level(Some(255))), Some(Said::Level(Some(MAX_LEVEL))));
        let mods = ScriptItem { package: Some("mod".into()), ..request(true) };
        let other = [
            mods,
            event("avalanche:other", vec![1]),
            event(WATCH, vec![]),
            event(WATCH, vec![2]),
            event(WATCH, vec![1, 1]),
            event(LEVEL, vec![]),
            event(LEVEL, vec![MAX_LEVEL + 1]),
            levels(&BTreeMap::new()),
        ];
        for item in other {
            assert_eq!(Said::of(&item), None, "{item:?}");
        }
    }

    #[test]
    fn the_levels_read_back_and_a_hostile_list_does_not() {
        let of = BTreeMap::from([(1, 15), (700, 1)]);
        let bytes = levels(&of).encode().expect("encodes");
        let item = ScriptItem::decode(&bytes, Direction::ToClient).expect("a server's item");
        assert_eq!(told_levels(&item), Some(of));
        assert_eq!(told_levels(&levels(&BTreeMap::new())), Some(BTreeMap::new()));
        let full: BTreeMap<u16, u8> = (0..500).map(|r| (r, 1)).collect();
        assert_eq!(told_levels(&levels(&full)).map(|l| l.len()), Some(MAX_ANNOUNCED_PLAYERS as usize));
        for bytes in [vec![0, 1], vec![0, 1, 0], vec![0, 1, MAX_LEVEL + 1], [0, 1, 5].repeat(65)] {
            assert_eq!(told_levels(&event(LEVELS, bytes.clone())), None, "{bytes:?}");
        }
        assert_eq!(told_levels(&own_level(Some(3))), None);
    }
}
