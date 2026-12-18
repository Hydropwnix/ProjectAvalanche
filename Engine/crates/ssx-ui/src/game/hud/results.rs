use super::{DataField, DataObject};
use crate::game::loc::Localization;
use crate::game::plain::Plain;
use crate::game::values::{UiValue, UiValues, id};

const fn f(value: u16, kind: u8, name: &'static str) -> DataField {
    DataField { value, kind, name, fmt: 0 }
}

pub const RESULTS_DATA: &[DataObject] = &[
    DataObject {
        name: "dp_race_results_data",
        fields: &[
            f(0x1ED, 0, "isEnabled"),
            f(0x1EA, 1, "moneyPrevious"),
            f(0x1D4, 1, "gameMode"),
            f(0x1D7, 0, "goalComplete"),
            f(0x1D5, 4, "goalHeading"),
            f(0x1D6, 4, "goalIcon"),
            f(0x1DB, 4, "goalSuccessLabel"),
            f(0x1D8, 4, "goalPlayerScore"),
            f(0x1D9, 4, "goalPlayerScoreLabel"),
            f(0x1DC, 4, "goalTargetLabel"),
            f(0x1DD, 4, "goalTargetScore"),
            f(0x1DA, 1, "goalTargetReward"),
            f(0x1DE, 1, "goalMedal"),
            f(0x1CC, 5, "bonusIconList"),
            f(0x1CD, 5, "bonusLabelList"),
            f(0x1C8, 5, "bonusDescriptionList"),
            f(0x1CA, 5, "bonusDescriptionValueList"),
            f(0x1C9, 5, "bonusRewardList"),
            f(0x1CF, 7, "bonusTotalRewardList"),
            f(0x1D0, 4, "zeroCreditsString"),
            f(0x1E0, 0, "leaderboardIsEnabled"),
            f(0x1E2, 1, "leaderboardTotalPassedCount"),
            f(0x1E3, 1, "leaderboardTotalReward"),
            f(0x1E1, 8, "leaderboard"),
            f(0x1E4, 4, "levelupCharacterPic"),
            f(0x1E5, 1, "levelupOldPercent"),
            f(0x1E6, 1, "levelupOldLevel"),
            f(0x1E7, 1, "levelupNewPercent"),
            f(0x1E8, 1, "levelupNewLevel"),
            f(0x1E9, 4, "levelupXpGained"),
            f(0x1D2, 4, "deathBody"),
        ],
        statics: &[
            ("bonusHeading", "TXT_EXPLORE_RESULTS_BONUS_HEADING"),
            ("bonusTotalLabel", "TXT_EXPLORE_RESULTS_BONUS_TOTALLABEL"),
            ("leaderboardHeading", "TXT_EXPLORE_RESULTS_LEADERBOARD_HEADING"),
            ("leaderboardTotalPassedLabel", "TXT_EXPLORE_RESULTS_LEADERBOARD_TOTALPASSEDLABEL"),
            ("deathHeader", "TXT_RESULTS_DEATH_BURIED_CAPS"),
        ],
    },
    DataObject { name: "dp_race_results_campaign_data", fields: &[f(0x1D1, 0, "isDropSuccess")], statics: &[] },
];

pub fn campaign_fields(o: &mut Plain, campaign: Option<(bool, String, String)>) {
    let Plain::Record(fields) = o else { return };
    let mut set = |name: &'static str, v: Plain| match fields.iter_mut().find(|(k, _)| *k == name) {
        Some(f) => f.1 = v,
        None => fields.push((name, v)),
    };
    match campaign {
        Some((success, title, body)) => {
            set("isCampaign", Plain::Bool(true));
            set("isDropSuccess", Plain::Bool(success));
            set("objectiveTitle", Plain::Str(title));
            set("objectiveBody", Plain::Str(body));
        }
        None => set("isCampaign", Plain::Bool(false)),
    }
}

pub fn death_body(values: &mut UiValues, loc: &mut Localization, course_mm: i64, descent_mm: u32, free_ride: bool) {
    if free_ride {
        values.set_str(id::RESULT_DEATH_BODY, String::new());
        return;
    }
    let left = (course_mm as i32).wrapping_sub(descent_mm as i32);
    let d = loc.distance_long(left as f32 / 1000.0, 2);
    let body = loc.format("TXT_RESULTS_DEATH_BODY", &[&d]);
    values.set_str(id::RESULT_DEATH_BODY, body);
}

pub const EVENT_TYPE_NAMES: [&str; 9] = [
    "TXT_EVENTTYPE_TRICK_SCORE",
    "TXT_EVENTTYPE_TRICK_BOTS",
    "TXT_EVENTTYPE_TRICK_GHOSTS",
    "TXT_EVENTTYPE_SURVIVE_TO_BOTTOM",
    "TXT_EVENTTYPE_SURVIVE_TO_DEATH",
    "TXT_EVENTTYPE_RACE_CLOCK",
    "TXT_EVENTTYPE_RACE_GHOSTS",
    "TXT_EVENTTYPE_RACE_BOTS",
    "TXT_EVENTTYPE_FREERIDE",
];

pub fn medal_icon(medal: i32) -> &'static str {
    match medal {
        0 => "assets\\drop_selector_icons\\explore_bronze_large.dds",
        1 => "assets\\drop_selector_icons\\explore_silver_large.dds",
        2 => "assets\\drop_selector_icons\\explore_gold_large.dds",
        _ => "",
    }
}

#[derive(Clone, Debug, Default)]
pub struct ResultsInput {
    pub event_type: i32,
    pub game_mode: i32,
    pub points: u32,
    pub time_ms: u32,
    pub descent_mm: u32,
    pub rewinds: u32,
    pub failed: bool,
    pub rank: Option<usize>,
    pub medal: i32,
    pub career: CareerResults,
    pub tutorial: bool,
    pub character_pic: String,
    pub executable: ssx_physics::executable::Executable,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BonusLine {
    pub icon: String,
    pub label: String,
    pub arg: Option<String>,
    pub desc_value: String,
    pub credits: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CareerResults {
    pub reward: i64,
    pub bonuses: Vec<BonusLine>,
    pub money_previous: i64,
    pub total: i64,
    pub level_before: (i64, i64),
    pub level_after: (i64, i64),
    pub success: bool,
    pub medal: Option<ssx_assets::career::profile::Medal>,
    pub notices: Vec<ssx_assets::career::profile::Notice>,
    pub best_not_kept: Option<ssx_assets::career::profile::BestNotKept>,
    pub keep_ghost: bool,
    pub rival_beaten: bool,
}

pub const ACTIVITYFEED_CHALLENGE_FRIEND_BLAZE_ID: u16 = 0x12;

pub fn bonus_lines(
    first_run: bool,
    track: &[&ssx_assets::career::profile::BadgeText],
    repeat: bool,
    failed: bool,
    geotag_credits: i64,
    geotag_count: u32,
    beaten_rival: Option<&crate::game::values::RivalPanel>,
) -> Vec<BonusLine> {
    if failed {
        return Vec::new();
    }
    let mut out = Vec::new();
    if first_run {
        out.push(BonusLine {
            icon: "assets\\results_Icons\\bonus_FirstDescent.dds".into(),
            label: "TXT_BONUS_FIRST_DESCENT".into(),
            arg: None,
            desc_value: String::new(),
            credits: ssx_assets::career::profile::FIRST_RUN_BONUS,
        });
    }
    for b in track {
        out.push(BonusLine {
            icon: b.icon.clone(),
            label: b.title.clone(),
            arg: None,
            desc_value: String::new(),
            credits: b.credits,
        });
    }
    if !first_run && repeat {
        out.push(BonusLine {
            icon: "assets\\results_Icons\\bonus_RunCompleted.dds".into(),
            label: "TXT_BONUS_RUN_COMPLETED".into(),
            arg: None,
            desc_value: String::new(),
            credits: ssx_assets::career::profile::REPEAT_BONUS,
        });
    }
    if geotag_credits > 0 {
        let (label, arg) = if geotag_count == 1 {
            ("TXT_GEOTAG_TITLE", None)
        } else {
            ("TXT_MULTIPLE_GEOTAG_TITLE", Some(geotag_count.to_string()))
        };
        out.push(BonusLine {
            icon: "assets\\results_Icons\\bonus_Geotag.dds".into(),
            label: label.into(),
            arg,
            desc_value: String::new(),
            credits: geotag_credits,
        });
    }
    if let Some(p) = beaten_rival {
        let label = if p.personal_best { "TXT_TRACKBONUS_BEAT_PERSONALBEST" } else { "TXT_TRACKBONUS_BEAT_RIVAL" };
        out.push(BonusLine {
            icon: p.gamertag_icon.clone(),
            label: label.into(),
            arg: None,
            desc_value: p.reward_value.clone(),
            credits: i64::from(p.reward),
        });
    }
    out
}

pub fn measure(event_type: i32, points: u32, time_ms: u32, descent_mm: u32) -> (&'static str, u32) {
    match event_type {
        5..=7 => ("TXT_YOUR_TIME_COLON", time_ms),
        3 | 4 => ("TXT_YOU_DESCENDED_COLON", descent_mm),
        _ => ("TXT_YOUR_SCORE_COLON", points),
    }
}

pub fn result_kind(event_type: i32) -> u8 {
    match event_type {
        0..=2 => 1,
        3 | 4 | 8 => 2,
        5..=7 => 0,
        _ => u8::MAX,
    }
}

pub fn value_text(loc: &mut Localization, event_type: i32, v: u32) -> String {
    let with_unit = matches!(event_type, 3 | 4);
    crate::game::leaderboard::value_text(loc, result_kind(event_type), v as i32, with_unit)
}

pub fn post_results(values: &mut UiValues, loc: &mut Localization, r: &ResultsInput) {
    post_results_with(values, loc, r, r.game_mode == 0);
}

pub fn post_results_with(values: &mut UiValues, loc: &mut Localization, r: &ResultsInput, explore: bool) {
    values.set_int(id::RESULT_POINTS, r.points as i32);
    values.set_int(id::RESULT_TIME, r.time_ms as i32);
    values.set_int(id::RESULT_DESCENDED, r.descent_mm as i32);
    values.set_int(id::RESULT_REWIND_COUNT, r.rewinds as i32);
    if r.executable.clears_the_explore_board_at_the_results() {
        values.set_bool(id::EXPLORE_LEADERBOARD_IS_ACTIVE, false);
    }
    values.set_int(id::RESULT_GAME_MODE, r.game_mode);
    let heading = if r.game_mode == 1 && r.tutorial {
        loc.text("TXT_EVENTTYPE_TUTORIAL")
    } else {
        EVENT_TYPE_NAMES.get(r.event_type as usize).map_or(String::new(), |k| loc.text(k))
    };
    let (label_key, value) = measure(r.event_type, r.points, r.time_ms, r.descent_mm);
    let label = loc.text(label_key);
    let score = value_text(loc, r.event_type, value);
    let complete = if explore { !r.failed && r.medal >= 0 } else { r.career.success };
    let success = if explore {
        match r.medal {
            2 => loc.text("TXT_YOU_WON_GOLD_CAPS"),
            1 => loc.text("TXT_YOU_WON_SILVER_CAPS"),
            0 => loc.text("TXT_YOU_WON_BRONZE_CAPS"),
            _ => loc.text("TXT_NO_MEDAL_AWARDED_CAPS"),
        }
    } else if complete {
        loc.text("EXPLORE_RESULTS_GOAL_SUCCESS")
    } else {
        String::new()
    };
    values.set_bool(id::RESULT_GOAL_IS_COMPLETE, complete);
    values.set_str(id::RESULT_GOAL_HEADING, heading);
    let icon = if explore { medal_icon(r.medal).to_string() } else { values.str(0x74).to_string() };
    values.set_str(id::RESULT_GOAL_ICON, icon);
    values.set_str(id::RESULT_GOAL_PLAYER_SCORE, score);
    let goal_body = values.str(0x71).to_string();
    values.set_str(id::RESULT_GOAL_TARGET_LABEL, goal_body);
    let target = if !explore && !complete { loc.text("EXPLORE_RESULTS_GOAL_FAIL") } else { " ".to_string() };
    values.set_str(id::RESULT_GOAL_TARGET_SCORE, target);
    values.set_int(id::RESULT_GOAL_MEDAL, r.medal);
    values.set_str(id::RESULT_GOAL_PLAYER_SCORE_LABEL, label);
    if explore || complete {
        values.set_str(id::RESULT_GOAL_SUCCESS_LABEL, success);
    }
    values.set_bool(id::RESULT_CAMPAIGN_TRACK_SUCCESS, if r.game_mode == 1 { r.career.success } else { !r.failed });
    post_career(values, loc, &r.career);
    values.set_bool(id::RESULT_SCREEN_DATA_READY_FOR_PUBLISH, true);
    let c = &r.career;
    values.set_str(id::RESULT_LEVELUP_CHARACTER_PIC, &r.character_pic);
    values.set_int(id::RESULT_LEVELUP_OLD_PERCENT, c.level_before.1 as i32);
    values.set_int(id::RESULT_LEVELUP_OLD_LEVEL, c.level_before.0 as i32 + 1);
    values.set_int(id::RESULT_LEVELUP_NEW_PERCENT, c.level_after.1 as i32);
    values.set_int(id::RESULT_LEVELUP_NEW_LEVEL, c.level_after.0 as i32 + 1);
    let gained = loc.int(c.total);
    let xp = loc.format("TXT_XP_GAINED", &[&gained]);
    values.set_str(id::RESULT_LEVELUP_XP_GAINED, xp);
}

fn post_career(values: &mut UiValues, loc: &mut Localization, c: &CareerResults) {
    values.set_int(id::RESULT_GOAL_REWARD, c.reward as i32);
    if c.rival_beaten {
        values.set_int(ACTIVITYFEED_CHALLENGE_FRIEND_BLAZE_ID, 0);
    }
    let mut total = 0;
    let mut cols: [Vec<String>; 6] = Default::default();
    for b in &c.bonuses {
        total += b.credits;
        cols[0].push(b.icon.clone());
        cols[1].push(match &b.arg {
            Some(a) => loc.format(&b.label, &[a]),
            None => loc.text(&b.label),
        });
        cols[2].push(String::new());
        cols[3].push(b.desc_value.clone());
        cols[4].push(loc.currency(b.credits, true));
        cols[5].push(total.to_string());
    }
    let [icons, labels, descs, desc_values, rewards, totals] = cols;
    values.set(id::RESULT_BONUS_ICON_LIST, UiValue::List(icons));
    values.set(id::RESULT_BONUS_LABEL_LIST, UiValue::List(labels));
    values.set(id::RESULT_BONUS_DESCRIPTION_LIST, UiValue::List(descs));
    values.set(id::RESULT_BONUS_DESCRIPTION_VALUE_LIST, UiValue::List(desc_values));
    values.set(id::RESULT_BONUS_REWARD_LIST, UiValue::List(rewards));
    values.set(id::RESULT_BONUS_TOTAL_REWARD_LIST, UiValue::List(totals));
    let zero = loc.currency(0, true);
    values.set_str(id::RESULT_ZERO_CREDITS_STRING, zero);
    values.set_bool(id::RESULT_LEADERBOARD_IS_ENABLED, false);
    values.set(id::RESULT_LEADERBOARD_LEADERBOARD, UiValue::Rows(Vec::new()));
    values.set_int(id::RESULT_LEADERBOARD_TOTAL_PASSED_COUNT, 0);
    values.set_int(id::RESULT_LEADERBOARD_TOTAL_REWARD, 0);
    values.set_int(id::RESULT_MONEY_PREVIOUS, c.money_previous as i32);
}

#[cfg(test)]
mod tests {
    use super::{ResultsInput, post_results};
    use crate::game::loc::{Language, Localization};
    use crate::game::values::{UiValues, id};
    use ssx_physics::executable::Executable;

    #[test]
    fn the_results_value_by_the_event_type() {
        use super::{result_kind, value_text};
        let kinds: Vec<_> = (-1..=9).map(result_kind).collect();
        assert_eq!(kinds, [u8::MAX, 1, 1, 1, 2, 2, 0, 0, 0, 2, u8::MAX]);
        let mut loc = Localization::empty(Language::English);
        loc.add_port_string("TXT_METER_SHORT_LOWER_CAPS", "%1s m").expect("a free key");
        assert_eq!(value_text(&mut loc, 3, 55_468_370), "55,468.37 m");
        assert_eq!(value_text(&mut loc, 4, 328_110), "328.11 m");
        assert_eq!(value_text(&mut loc, 8, 328_110), "328.11");
        assert_eq!(value_text(&mut loc, 9, 328_110), "");
        assert_eq!(value_text(&mut loc, 0, 1_234_567), "1,234,567");
        assert_eq!(value_text(&mut loc, 7, 61_000), "01:01.00");
        assert_eq!(value_text(&mut loc, 3, u32::MAX), "TXT_N_A");
    }

    #[test]
    fn the_death_body_gives_the_distance_left_with_two_decimals() {
        use super::death_body;
        let mut v = UiValues::new();
        let mut loc = Localization::empty(Language::English);
        loc.add_port_string("TXT_METER_LONG_LOWER_CAPS", "%1s meters").expect("a free key");
        loc.add_port_string("TXT_RESULTS_DEATH_BODY", "%1s left").expect("a free key");
        death_body(&mut v, &mut loc, 1_457_480, 1_000_005, false);
        assert_eq!(v.str(id::RESULT_DEATH_BODY), "457.48 meters left");
        death_body(&mut v, &mut loc, 1_000, 3_125, false);
        assert_eq!(v.str(id::RESULT_DEATH_BODY), "-2.13 meters left");
        death_body(&mut v, &mut loc, 1_000, 3_125, true);
        assert_eq!(v.str(id::RESULT_DEATH_BODY), "");
    }

    #[test]
    fn the_3_02_results_clear_the_explore_board() {
        for (exe, active) in
            [(Executable::DISC, true), (Executable::TITLE_UPDATE_1_02, true), (Executable::TITLE_UPDATE_3_02, false)]
        {
            let mut v = UiValues::new();
            let mut loc = Localization::empty(Language::English);
            v.set_bool(id::EXPLORE_LEADERBOARD_IS_ACTIVE, true);
            let r = ResultsInput { points: 1200, time_ms: 61_000, executable: exe, ..Default::default() };
            post_results(&mut v, &mut loc, &r);
            assert_eq!(v.bool(id::EXPLORE_LEADERBOARD_IS_ACTIVE), active, "{exe:?}");
            assert_eq!(v.int(id::RESULT_TIME), 61_000);
        }
    }

    #[test]
    fn a_beaten_rival_challenge_is_the_last_bonus_line() {
        use super::{ACTIVITYFEED_CHALLENGE_FRIEND_BLAZE_ID, CareerResults, bonus_lines};
        use crate::game::fe::globe::RIVAL_PANEL;
        use crate::game::ride::rival_challenge;
        use crate::game::values::{RivalPanel, UiValue};
        let mut v = UiValues::new();
        let mut loc = Localization::empty(Language::English);
        let mut panel = RivalPanel {
            gamertag_icon: "assets\\gamertagIcons\\elise.dds".into(),
            reward_value: "$ 2,500".into(),
            target: 61_000,
            reward: 2500,
            visible: false,
            personal_best: true,
            ..Default::default()
        };
        v.set(RIVAL_PANEL, UiValue::Rival(Box::new(panel.clone())));
        assert!(rival_challenge(&v, 0).is_none(), "not shown");
        panel.visible = true;
        v.set(RIVAL_PANEL, UiValue::Rival(Box::new(panel.clone())));
        assert!(rival_challenge(&v, 1).is_none(), "World Tour");
        assert_eq!(rival_challenge(&v, 0), Some(&panel));
        let lines = bonus_lines(true, &[], false, false, 0, 0, Some(&panel));
        assert_eq!(lines.len(), 2);
        let line = &lines[1];
        assert_eq!(
            (line.icon.as_str(), line.label.as_str()),
            (panel.gamertag_icon.as_str(), "TXT_TRACKBONUS_BEAT_PERSONALBEST")
        );
        assert_eq!((line.desc_value.as_str(), line.credits), ("$ 2,500", 2500));
        assert!(bonus_lines(true, &[], false, true, 0, 0, Some(&panel)).is_empty(), "failed");
        let rival = RivalPanel { personal_best: false, ..panel.clone() };
        assert_eq!(bonus_lines(false, &[], false, false, 0, 0, Some(&rival))[0].label, "TXT_TRACKBONUS_BEAT_RIVAL");
        for beaten in [false, true] {
            let mut v = UiValues::new();
            let bonuses = bonus_lines(true, &[], false, false, 0, 0, beaten.then_some(&panel));
            let career = CareerResults { bonuses, rival_beaten: beaten, ..Default::default() };
            let r = ResultsInput { career, ..Default::default() };
            post_results(&mut v, &mut loc, &r);
            assert_eq!(v.written(ACTIVITYFEED_CHALLENGE_FRIEND_BLAZE_ID), beaten);
            let values = v.list(id::RESULT_BONUS_DESCRIPTION_VALUE_LIST);
            let totals = v.list(id::RESULT_BONUS_TOTAL_REWARD_LIST);
            if beaten {
                assert_eq!(values, ["", "$ 2,500"]);
                assert_eq!(totals, ["500", "3000"]);
            } else {
                assert_eq!((values, totals), (&[String::new()][..], &["500".to_string()][..]));
            }
        }
    }
}
