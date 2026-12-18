use std::collections::BTreeSet;

use ssx_assets::career::profile::{Profile, RiderStats};

use super::worn_and_shown;

#[test]
fn before_the_inventory_the_equipped_riders_saved_loadout_is_worn() {
    let mut p = Profile::default();
    assert_eq!(worn_and_shown(&p, None), (BTreeSet::new(), BTreeSet::new()), "no rider: nothing worn");
    let (zoe, elise) = (0x405D_C1D5, 0x5C44_61EF);
    p.set_last_rider(zoe);
    let none = (0, 2);
    p.riders.insert(
        zoe,
        RiderStats {
            last_board: (5, 1),
            last_suit: (7, 0),
            last_gear: [(9, 1), none, none, none],
            last_geotags: [none, (11, 1), none, none],
            ..RiderStats::default()
        },
    );
    p.riders.insert(elise, RiderStats { last_suit: (13, 1), ..RiderStats::default() });
    let (worn, shown) = worn_and_shown(&p, None);
    assert_eq!(worn, BTreeSet::from([5, 9, 11]), "the generated rows of the equipped rider's slots, not another's");
    assert!(shown.is_empty(), "no store before the front end stocks one");
}
