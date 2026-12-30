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

    pub fn label(self) -> &'static str {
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

/// The rider's name and level, as far as either is known.
pub fn rider_line(loc: &mut Localization, who: &Who) -> String {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Camera {
    Follow,
    Rotate,
    Free,
}

/// The controls the bar lists: the camera's in use, for the device last used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guide {
    pub camera: Camera,
    pub pad: bool,
    /// A ghost is watched: its playback's controls too; `Some(true)`: it is paused.
    pub ghost: Option<bool>,
    /// The list is open: its own controls in place of the camera's.
    pub list: bool,
}

/// The view's bars, one per camera and device (`ava_chat.json`), by the field that shows each, and its width.
pub const GUIDES: [(&str, Camera, bool, u16); 6] = [
    ("bPadFollow", Camera::Follow, true, 463),
    ("bPadRotate", Camera::Rotate, true, 684),
    ("bPadFree", Camera::Free, true, 724),
    ("bKeysFollow", Camera::Follow, false, 454),
    ("bKeysRotate", Camera::Rotate, false, 692),
    ("bKeysFree", Camera::Free, false, 823),
];

/// The playback's controls per device: they go on where the camera's bar ends, `Guide::end`.
pub const GHOST_GUIDES: [(&str, bool); 2] = [("bPadGhost", true), ("bKeysGhost", false)];

pub const LIST_GUIDES: [(&str, bool); 2] = [("bPadList", true), ("bKeysList", false)];

impl Guide {
    pub fn shows(&self, camera: Camera, pad: bool) -> bool {
        !self.list && (self.camera, self.pad) == (camera, pad)
    }

    pub fn shows_ghost(&self, pad: bool) -> bool {
        !self.list && self.ghost.is_some() && self.pad == pad
    }

    /// The width of the camera's bar in the view.
    pub fn end(&self) -> f64 {
        GUIDES.iter().find(|g| (g.1, g.2) == (self.camera, self.pad)).map_or(0.0, |g| f64::from(g.3))
    }

    pub fn pause_label(&self) -> &'static str {
        if self.ghost == Some(true) { "TXT_AVA_SPECTATE_KEY_PLAY" } else { "TXT_AVA_SPECTATE_KEY_PAUSE" }
    }
}

pub const GUIDE_LABELS: [(&str, &str); 19] = [
    ("hintRider", "TXT_AVA_SPECTATE_KEY_RIDER"),
    ("hintCamFollow", "TXT_AVA_SPECTATE_KEY_CAMERA_FOLLOW"),
    ("hintCamRotate", "TXT_AVA_SPECTATE_KEY_CAMERA_ROTATE"),
    ("hintCamFree", "TXT_AVA_SPECTATE_KEY_CAMERA_FREE"),
    ("hintRotate", "TXT_AVA_SPECTATE_KEY_ROTATE"),
    ("hintZoom", "TXT_AVA_SPECTATE_KEY_ZOOM"),
    ("hintFly", "TXT_AVA_SPECTATE_KEY_FLY"),
    ("hintLook", "TXT_AVA_SPECTATE_KEY_LOOK"),
    ("hintHeight", "TXT_AVA_SPECTATE_KEY_HEIGHT"),
    ("hintFast", "TXT_AVA_SPECTATE_KEY_FAST"),
    ("hintHideUi", "TXT_AVA_SPECTATE_KEY_HIDE_UI"),
    ("hintList", "TXT_AVA_SPECTATE_KEY_LIST"),
    ("hintChoose", "TXT_AVA_SPECTATE_KEY_CHOOSE"),
    ("hintWatch", "TXT_AVA_SPECTATE_KEY_WATCH"),
    ("hintClose", "TXT_AVA_SPECTATE_KEY_CLOSE"),
    ("hintRewind", "TXT_AVA_SPECTATE_KEY_REWIND"),
    ("hintForward", "TXT_AVA_SPECTATE_KEY_FORWARD"),
    ("hintScrub", "TXT_AVA_SPECTATE_KEY_SCRUB"),
    ("hintAgain", "TXT_AVA_SPECTATE_KEY_AGAIN"),
];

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

    #[test]
    fn the_view_has_every_bar_and_label() {
        let text = include_str!("../../../../../../../assets/fe/views/ava_chat.json");
        let logic = crate::author::Layout::parse("ava_chat.json", text).expect("the layout").logic;
        for field in GUIDES.map(|g| g.0).into_iter().chain(GHOST_GUIDES.map(|g| g.0)).chain(LIST_GUIDES.map(|g| g.0)) {
            assert_eq!(logic.visibles.iter().filter(|v| v.field == field).count(), 1, "{field}");
        }
        let layout = crate::author::Layout::parse("ava_chat.json", text).expect("the layout");
        for (field, _, _, width) in GUIDES {
            let bar = layout.symbol(&format!("AvaHint{}", &field[1..])).expect("the bar");
            let back = bar.children.iter().find(|c| c.instance == "mcBack").map(|c| &c.kind);
            let Some(crate::author::ChildKind::Rect(r)) = back else { panic!("{field}: no back") };
            assert_eq!(r.width, f32::from(width), "{field}");
        }
        assert_eq!(logic.drops.iter().filter(|d| d.field == "ghostAcross" && d.across).count(), 2);
        for (field, key) in GUIDE_LABELS {
            assert!(logic.texts.iter().any(|t| t.field == field), "{field}");
            assert!(include_str!("../../../../../../../assets/fe/strings/eng_us.json").contains(&format!("\"{key}\"")));
        }
        let hints = logic.texts.iter().filter(|t| t.field.starts_with("hint"));
        assert!(hints.clone().count() > 0);
        for t in hints {
            assert!(t.field == "hintPause" || GUIDE_LABELS.iter().any(|(f, _)| *f == t.field), "{}", t.field);
        }
    }
}
