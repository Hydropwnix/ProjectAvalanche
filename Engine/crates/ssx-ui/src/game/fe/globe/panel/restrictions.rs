use crate::game::liveevents::screen::Rules;
use crate::game::loc::Localization;
use crate::game::values::DropPanel;

const GEAR_NAMES: [&str; 7] = [
    "TXT_REQUIREDEQUIPMENT_WINGSUIT",
    "TXT_REQUIREDEQUIPMENT_ICEAXE",
    "TXT_REQUIREDEQUIPMENT_ARMOUR",
    "TXT_REQUIREDEQUIPMENT_THERMALPROTECTION",
    "TXT_REQUIREDEQUIPMENT_OXYGEN",
    "TXT_REQUIREDEQUIPMENT_NIGHTVISION",
    "TXT_REQUIREDEQUIPMENT_WHITEOUTVISION",
];
const ALL_GEAR_NAME: &str = "TXT_BADGE_CATEGORY_ECONOMY";
const REWIND_NAME: &str = "TXT_EQUIPSCREEN_STAT32_LONG";
const RESTRICTED: &str = "TXT_GEAR_RESTRICTED";
const JOINED_BYTES: usize = 0x1A;

pub(super) fn write(loc: &mut Localization, rules: &Rules, tu302: bool, p: &mut DropPanel) {
    let [wingsuit, others @ ..] = rules.gear;
    let mut names = Vec::new();
    if wingsuit {
        names.push(GEAR_NAMES[0]);
    }
    if tu302 && others.iter().all(|&forbidden| forbidden) {
        names.push(ALL_GEAR_NAME);
    } else {
        names.extend(GEAR_NAMES[1..].iter().zip(others).filter(|&(_, forbidden)| forbidden).map(|(&name, _)| name));
    }
    if rules.rewind {
        names.push(REWIND_NAME);
    }
    for name in names {
        let name = loc.text(name);
        if tu302 { joined(loc, &name, p) } else { first_two(loc, name, p) }
    }
    p.restriction_level = i32::from(rules.max_gear_level);
    p.gear_restricted = p.restriction_level > 0 || p.restrictions > 0;
    p.max_gear = loc.text("TXT_MAX_GEAR");
    p.level = loc.text("TXT_LEVEL_ABBR");
}

fn first_two(loc: &mut Localization, name: String, p: &mut DropPanel) {
    match p.restrictions {
        0 => p.restriction0 = loc.format(RESTRICTED, &[&name]),
        1 => p.restriction1 = name,
        _ => return,
    }
    p.restrictions += 1;
}

fn joined(loc: &mut Localization, name: &str, p: &mut DropPanel) {
    let text = loc.format(RESTRICTED, &[name]);
    if p.restrictions == 0 {
        p.restriction0 = text;
        p.restrictions = 1;
    } else if p.restriction0.len() + text.len() < JOINED_BYTES {
        p.restriction0.push(' ');
        p.restriction0.push_str(&text);
    }
}

#[cfg(test)]
mod tests;
