use ssx_assets::career::Profile;

use crate::game::values::UiValues;

pub fn credit(profile: &mut Profile, values: &mut UiValues, amount: i32, earned: bool, shown: bool) {
    crate::game::bank::credit(profile, values, amount, earned, shown);
}
