use ssx_ridernet_proto::liveevents::EventSetting;

use super::super::cache::Entry;
use super::super::ui;
use crate::game::values::UiValues;

pub(super) const DISALLOWED_GEAR: [EventSetting; 7] = [
    EventSetting::DisallowWingsuit,
    EventSetting::DisallowIceAxe,
    EventSetting::DisallowArmour,
    EventSetting::DisallowThermal,
    EventSetting::DisallowOxygen,
    EventSetting::DisallowHeadLamp,
    EventSetting::DisallowPulseGoggles,
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    pub gear: [bool; 7],
    pub rewind: bool,
    pub max_gear_level: u8,
}

impl Rules {
    pub fn of(e: &Entry) -> Self {
        Rules {
            gear: DISALLOWED_GEAR.map(|s| e.settings.contains(s)),
            rewind: e.settings.contains(EventSetting::DisallowRewind),
            max_gear_level: e.max_gear_level,
        }
    }

    pub(super) fn write(&self, v: &mut UiValues) {
        for (id, disallowed) in (ui::DISALLOW_WINGSUIT..).zip(self.gear) {
            v.set_bool(id, disallowed);
        }
        v.set_bool(ui::DISALLOW_REWIND, self.rewind);
        v.set_int(ui::GEAR_LEVEL_RESTRICTION, i32::from(self.max_gear_level));
    }
}
