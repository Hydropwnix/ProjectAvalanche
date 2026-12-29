use ssx_assets::career::{CareerDb, DropType};
use ssx_physics::executable::Executable;
use ssx_ridernet_proto::liveevents::{EventId, EventSetting, EventSettings};

use crate::game::fe::{FeEnv, FrontEnd};
use crate::game::liveevents::cache::{Entry, EventCache};
use crate::game::liveevents::drops::{DropHandle, STATUS_CUSTOM, STATUS_FROM_TEMPLATE, record};
use crate::game::liveevents::screen::Rules;
use crate::game::liveevents::ui;
use crate::game::loc::{Language, Localization};
use crate::game::values::{DropPanel, UiValue, UiValues};

const ENGLISH: [&str; 12] = [
    "Wingsuit",
    "Ice Axe",
    "Armor",
    "Thermal Protection",
    "Oxygen Tank",
    "Headlamp",
    "Pulse Goggles",
    "Gear",
    "Rewind",
    "No %1s",
    "Max Gear:",
    "Lv",
];

fn texts(texts: [&str; 12]) -> Localization {
    let mut loc = Localization::empty(Language::English);
    let last = [super::ALL_GEAR_NAME, super::REWIND_NAME, super::RESTRICTED, "TXT_MAX_GEAR", "TXT_LEVEL_ABBR"];
    for (key, text) in super::GEAR_NAMES.into_iter().chain(last).zip(texts) {
        loc.add_port_string(key, text).expect("a free key");
    }
    loc
}

fn bar(rules: Rules, tu302: bool) -> DropPanel {
    let mut p = DropPanel::default();
    super::write(&mut texts(ENGLISH), &rules, tu302, &mut p);
    p
}

fn rules(settings: u32, level: u8) -> Rules {
    let mut e = Entry::new(EventId::new(31).expect("an id"));
    e.settings = EventSettings::from_bits(settings).expect("known bits");
    e.max_gear_level = level;
    Rules::of(&e)
}

const WINGSUIT: u32 = EventSetting::DisallowWingsuit.bit();
const ALL_GEAR: u32 = 0x7E;
const REWIND: u32 = EventSetting::DisallowRewind.bit();

#[test]
fn every_rule_is_named_by_its_own_bit() {
    let bits = [0x1, 0x2, 0x4, 0x8, 0x10, 0x20, 0x40, REWIND];
    let names = ENGLISH[..7].iter().chain(&ENGLISH[8..9]);
    for (bit, name) in bits.into_iter().zip(names) {
        for tu302 in [false, true] {
            let p = bar(rules(bit, 0), tu302);
            assert_eq!(p.restriction0, format!("No {name}"), "{bit:#x}, 3.02 {tu302}");
            assert_eq!((p.gear_restricted, p.restrictions, p.restriction_level), (true, 1, 0), "{bit:#x}");
            assert_eq!(p.restriction1, "");
        }
    }
}

#[test]
fn without_a_rule_there_is_no_bar() {
    for settings in [0, 0x80 | 0x100, 0x200 | 0x800 | 0x1000 | 0x8000, 0x2_0000] {
        for tu302 in [false, true] {
            let p = bar(rules(settings, 0), tu302);
            assert_eq!((p.gear_restricted, p.restrictions, p.restriction_level), (false, 0, 0), "{settings:#x}");
            assert_eq!((p.restriction0.as_str(), p.restriction1.as_str()), ("", ""));
            assert_eq!((p.max_gear.as_str(), p.level.as_str()), ("Max Gear:", "Lv"));
        }
    }
}

#[test]
fn the_bars_read_as_on_the_console() {
    let p = bar(rules(WINGSUIT | ALL_GEAR, 0), true);
    assert_eq!((p.restriction0.as_str(), p.restrictions, p.restriction_level), ("No Wingsuit No Gear", 1, 0));
    let p = bar(rules(WINGSUIT, 6), true);
    assert_eq!((p.restriction0.as_str(), p.restrictions, p.restriction_level), ("No Wingsuit", 1, 6));
    assert_eq!((p.max_gear.as_str(), p.level.as_str(), p.gear_restricted), ("Max Gear:", "Lv", true));
}

#[test]
fn a_gear_level_alone_is_a_restriction() {
    for level in 1..=10 {
        let p = bar(rules(0, level), true);
        assert_eq!((p.gear_restricted, p.restrictions, p.restriction_level), (true, 0, i32::from(level)));
        assert_eq!(p.restriction0, "");
    }
}

#[test]
fn gear_is_one_name_only_when_all_six_are_forbidden() {
    assert_eq!(bar(rules(ALL_GEAR, 0), true).restriction0, "No Gear");
    assert_eq!(bar(rules(ALL_GEAR & !0x40, 0), true).restriction0, "No Ice Axe No Armor", "five of six: each its own");
    assert_eq!(bar(rules(ALL_GEAR, 0), false).restriction0, "No Ice Axe", "the disc has no name for all");
}

#[test]
fn three_o_two_joins_what_fits_in_26_bytes() {
    let text = |settings| bar(rules(settings, 0), true).restriction0;
    assert_eq!(text(0x10 | 0x20), "No Oxygen Tank No Headlamp", "14 + 11 = 25");
    assert_eq!(text(0x2 | 0x40), "No Ice Axe", "10 + 16 = 26");
    assert_eq!(text(WINGSUIT | REWIND), "No Wingsuit No Rewind");
    assert_eq!(text(WINGSUIT | 0x8 | REWIND), "No Wingsuit No Rewind", "the 21 bytes between them left out");
    assert_eq!(text(WINGSUIT | ALL_GEAR | REWIND), "No Wingsuit No Gear", "19 + 9 = 28");
    let mut spanish = ENGLISH;
    (spanish[0], spanish[7], spanish[9]) = ("Traje aéreo", "Equipo", "Sin %1s");
    let mut p = DropPanel::default();
    super::write(&mut texts(spanish), &rules(WINGSUIT | ALL_GEAR, 0), true, &mut p);
    assert_eq!(p.restriction0, "Sin Traje aéreo");
}

#[test]
fn the_disc_shows_two_restrictions() {
    let p = bar(rules(WINGSUIT | 0x2 | 0x4 | REWIND, 3), false);
    assert_eq!((p.restriction0.as_str(), p.restriction1.as_str()), ("No Wingsuit", "Ice Axe"));
    assert_eq!((p.restrictions, p.restriction_level, p.gear_restricted), (2, 3, true));
}

const DROP: u32 = 0x0062_0001;
const SEED: u32 = 0x0062_0002;
const EMPTY: u32 = 0x0062_0003;

fn panel(executable: Executable, settings: u32, drop: u32) -> DropPanel {
    let of = |key, word, status| record(key, word, DropType::Custom, 2, status);
    let events = vec![of(DROP, 0x77, STATUS_FROM_TEMPLATE), of(SEED, 0x78, STATUS_CUSTOM), of(EMPTY, 0x79, 0)];
    let mut fe = FrontEnd::without_data(CareerDb { events, ..CareerDb::default() });
    fe.executable = executable;
    let mut e = Entry::new(EventId::new(31).expect("an id"));
    e.drop = DropHandle { collection: DROP, run_time: false, word: 0x77 };
    e.settings = EventSettings::from_bits(settings).expect("known bits");
    e.max_gear_level = 6;
    e.friends_competing = 3;
    let mut cache = EventCache::default();
    cache.entries.push(e);
    cache.answered = true;
    let mut values = UiValues::new();
    values.set_bool(ui::DISALLOW_REWIND, true);
    values.set_int(ui::GEAR_LEVEL_RESTRICTION, 2);
    let mut ridernet = crate::game::ridernet::NoRiderNet::default();
    let geocache = crate::game::geocache::GeoCache::new(0);
    let mut env = FeEnv {
        values: &mut values,
        loc: &mut texts(ENGLISH),
        nav_events: &mut Vec::new(),
        nav_idle: true,
        ridernet: &mut ridernet,
        live_events: (&mut cache, 0),
        geocache: &geocache,
    };
    crate::game::fe::globe::panel::write(&fe, &mut env, drop);
    match values.get(crate::game::fe::globe::panel::DROP_PANEL) {
        Some(UiValue::Panel(p)) => (**p).clone(),
        other => panic!("the panel: {other:?}"),
    }
}

#[test]
fn the_panel_shows_the_rules_of_its_own_drop_s_event() {
    let p = panel(Executable::TITLE_UPDATE_3_02, WINGSUIT, DROP);
    assert_eq!((p.restriction0.as_str(), p.restriction_level, p.gear_restricted), ("No Wingsuit", 6, true));
    let p = panel(Executable::TITLE_UPDATE_3_02, WINGSUIT, EMPTY);
    assert_eq!((p.restriction0.as_str(), p.restriction_level, p.gear_restricted), ("", 0, false));
    assert_eq!((p.max_gear.as_str(), p.level.as_str()), ("Max Gear:", "Lv"));
    let p = panel(Executable::TITLE_UPDATE_3_02, WINGSUIT, SEED);
    assert!(p.custom_seed && !p.gear_restricted);
    assert_eq!((p.max_gear.as_str(), p.level.as_str()), ("", ""));
}

#[test]
fn a_head_to_head_event_s_panel_has_no_friends_competing() {
    let h2h = EventSetting::HeadToHead.bit();
    let friends = |executable, settings| {
        let p = panel(executable, settings, DROP);
        (p.friends_in_event, p.friends_in_event_text)
    };
    assert_eq!(friends(Executable::TITLE_UPDATE_3_02, h2h), (0, "0".into()));
    assert_eq!(friends(Executable::TITLE_UPDATE_3_02, 0), (3, "3".into()));
    assert_eq!(friends(Executable::DISC, h2h), (3, "3".into()));
}
