// PORT(choice): the rider a spectator watches, on a card at the picture's bottom left over the controls' bar: the
// account's name, the rider's name and level, a tile with the name's first letters (the player card of the menus to
// come), the place in the event, and the time, the score or the distance of a completed run. The retail game has no
// spectator.

use ssx_physics::event::EventType;
use ssx_ridernet_proto::liveevents::ScoreId;

use crate::game::loc::Localization;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Viewing {
    /// The title over the card, or, without a card, why nobody is watched.
    pub title: String,
    pub card: Option<Card>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Card {
    pub name: String,
    pub initials: String,
    pub rider: String,
    pub place: String,
    pub kind: &'static str,
    pub result: String,
}

/// Who is watched, as far as the game was told.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Who {
    pub name: String,
    /// The rider's display name.
    pub character: Option<String>,
    /// From 1.
    pub level: Option<u8>,
    pub ghost: bool,
}

/// What the event ranks by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Measure {
    Time,
    Score,
    Distance,
}

impl Measure {
    pub fn of(event_type: EventType) -> Self {
        match crate::game::hud::results::result_kind(event_type as i32) {
            0 => Self::Time,
            2 => Self::Distance,
            _ => Self::Score,
        }
    }

    pub fn of_score(score: ScoreId) -> Self {
        match score {
            ScoreId::Time => Self::Time,
            ScoreId::Views => Self::Score,
            ScoreId::Descended => Self::Distance,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Time => "TXT_AVA_SPECTATE_TIME",
            Self::Score => "TXT_AVA_SPECTATE_SCORE",
            Self::Distance => "TXT_AVA_SPECTATE_DISTANCE",
        }
    }

    /// `value`: milliseconds, points or millimetres.
    pub fn text(self, loc: &mut Localization, value: u32) -> String {
        match self {
            Self::Time => loc.race_time(value),
            Self::Score => loc.int(i64::from(value)),
            Self::Distance => crate::game::leaderboard::distance_mm(loc, value, true),
        }
    }
}

/// The name's first two letters or digits, as capitals.
pub fn initials(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).take(2).flat_map(char::to_uppercase).collect()
}

fn rider_line(loc: &mut Localization, who: &Who) -> String {
    match (&who.character, who.level) {
        _ if who.ghost => loc.text("TXT_AVA_SPECTATE_CARD_GHOST"),
        (Some(c), Some(level)) => loc.format("TXT_AVA_SPECTATE_CARD_RIDER", &[c, &level.to_string()]),
        (Some(c), None) => c.clone(),
        (None, _) => String::new(),
    }
}

impl Viewing {
    /// Nobody to show a card of: the line that says so (none for an empty one).
    pub fn message(title: String) -> Self {
        Viewing { title, card: None }
    }

    /// The card of `who`: `place` from 1, `result` of a completed run; "N/A" for either that there is none of.
    pub fn of(loc: &mut Localization, who: &Who, measure: Measure, place: Option<u32>, result: Option<u32>) -> Self {
        let none = loc.text("TXT_N_A");
        let card = Card {
            name: who.name.clone(),
            initials: initials(&who.name),
            rider: rider_line(loc, who),
            place: place.map_or_else(|| none.clone(), |p| loc.ordinal(i64::from(p))),
            kind: measure.label(),
            result: result.map_or(none, |v| measure.text(loc, v)),
        };
        Viewing { title: loc.text("TXT_AVA_SPECTATE_VIEWING"), card: Some(card) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::loc::Language;

    #[test]
    fn a_card_tells_the_account_the_rider_and_a_completed_run() {
        let mut loc = Localization::empty(Language::English);
        let who = Who { name: "Ridgerunner".into(), character: Some("Kaori".into()), level: Some(8), ghost: false };
        let v = Viewing::of(&mut loc, &who, Measure::Time, Some(2), Some(83_456));
        let c = v.card.expect("a card");
        assert_eq!((c.name.as_str(), c.initials.as_str(), c.result.as_str()), ("Ridgerunner", "RI", "01:23.45"));
        assert!(c.place.starts_with('2'), "{}", c.place);
        assert_eq!(c.kind, "TXT_AVA_SPECTATE_TIME");
        // no completed run, a level nobody told
        let who = Who { level: None, ..who };
        let c = Viewing::of(&mut loc, &who, Measure::Distance, None, None).card.expect("a card");
        assert_eq!((c.rider.as_str(), c.place.as_str(), c.result.as_str()), ("Kaori", "TXT_N_A", "TXT_N_A"));
    }

    #[test]
    fn the_initials_are_the_names_first_two_letters_or_digits() {
        assert_eq!(initials("Ridgerunner"), "RI");
        assert_eq!(initials("_x9_"), "X9");
        assert_eq!(initials("a"), "A");
        assert_eq!(initials("--"), "");
    }
}
