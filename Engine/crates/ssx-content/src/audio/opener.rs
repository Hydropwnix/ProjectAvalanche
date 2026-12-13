use std::collections::BTreeSet;

use crate::id::ContentId;
use crate::profile_state::{ModState, StateValue};

pub const PLAYED: &str = "opener_played";
pub const DAY: &str = "opener_day";

// PORT(choice): three rules for a mod's song that plays first: `once` (the profile's first such ride, its mark kept
// beside the save), `session` (the first since the game started, kept in memory) and `day` (the first on the PC's local
// calendar day); the console's MusicBox drew every ride's first song.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Opener {
    Once,
    Session,
    Day,
}

impl Opener {
    pub const ALL: [Opener; 3] = [Opener::Once, Opener::Session, Opener::Day];

    pub fn name(self) -> &'static str {
        match self {
            Opener::Once => "once",
            Opener::Session => "session",
            Opener::Day => "day",
        }
    }

    pub fn parse(s: &str) -> Option<Opener> {
        Opener::ALL.into_iter().find(|o| o.name() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day {
    year: u16,
    month: u8,
    day: u8,
}

impl Day {
    pub const MIN: Day = Day { year: 1, month: 1, day: 1 };

    pub fn new(year: u16, month: u8, day: u8) -> Option<Day> {
        let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return None,
        };
        ((1..=9999).contains(&year) && (1..=days).contains(&day)).then_some(Day { year, month, day })
    }

    pub fn parse(s: &str) -> Option<Day> {
        let b = s.as_bytes();
        let digits = |r: std::ops::Range<usize>| -> Option<u16> {
            let part = b.get(r)?;
            if !part.iter().all(u8::is_ascii_digit) {
                return None;
            }
            std::str::from_utf8(part).ok()?.parse().ok()
        };
        if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
            return None;
        }
        let (y, m, d) = (digits(0..4)?, digits(5..7)?, digits(8..10)?);
        Day::new(y, u8::try_from(m).ok()?, u8::try_from(d).ok()?)
    }
}

impl std::fmt::Display for Day {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marks {
    pub played: BTreeSet<ContentId>,
    pub played_today: BTreeSet<ContentId>,
    pub session: BTreeSet<ContentId>,
    pub today: Day,
    pub damaged: Vec<String>,
}

impl Marks {
    pub fn read(state: &ModState, today: Day, session: BTreeSet<ContentId>) -> Marks {
        let mut m =
            Marks { played: BTreeSet::new(), played_today: BTreeSet::new(), session, today, damaged: Vec::new() };
        for (id, fields) in &state.entries {
            match fields.get(PLAYED) {
                None | Some(StateValue::Bool(false)) => {}
                Some(StateValue::Bool(true)) => _ = m.played.insert(id.clone()),
                Some(_) => m.damaged.push(format!("{id}.{PLAYED}: not true or false; the opener counts as not played")),
            }
            match fields.get(DAY) {
                None => {}
                Some(StateValue::Text(t)) => match Day::parse(t) {
                    Some(d) if d == today => _ = m.played_today.insert(id.clone()),
                    Some(_) => {}
                    None => m.damaged.push(format!(
                        "{id}.{DAY}: {} is no day (YYYY-MM-DD); the opener counts as not played today",
                        ssx_core::text::quoted(t)
                    )),
                },
                Some(_) => m.damaged.push(format!("{id}.{DAY}: not a text; the opener counts as not played today")),
            }
        }
        m
    }

    pub fn due(&self, key: &ContentId, rule: Opener) -> bool {
        match rule {
            Opener::Once => !self.played.contains(key),
            Opener::Session => !self.session.contains(key),
            Opener::Day => !self.played_today.contains(key),
        }
    }
}

pub fn mark(state: &mut ModState, key: &ContentId, rule: Opener, day: Day) -> bool {
    match rule {
        Opener::Once => state.set(key, PLAYED, StateValue::Bool(true)),
        Opener::Day => state.set(key, DAY, StateValue::Text(day.to_string())),
        Opener::Session => true,
    }
}

#[cfg(test)]
mod tests;
