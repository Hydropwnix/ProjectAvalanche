use super::*;
use crate::career::profile::{GeneratedItem, Rules, level_purchase_tables, update_rider_level};

fn rules(levels: i64, paid_from: usize) -> Rules {
    let level_thresholds: Vec<i64> = (1..=levels).map(|i| i * 1000).collect();
    let mut level_prices = vec![0; level_thresholds.len()];
    for (i, p) in level_prices.iter_mut().enumerate().skip(paid_from) {
        *p = 1_000_000 * (i as i64 - 9);
    }
    Rules { level_thresholds, level_prices, ..Rules::default() }
}

fn level_of(p: &Profile, r: &Rules, rider: u32) -> i64 {
    update_rider_level(&mut p.riders[&rider].clone(), &r.level_thresholds, &r.level_prices).0 + 1
}

#[test]
fn a_level_is_reached_with_the_xp_its_threshold_asks() {
    let (d, r, mut p, zoe) = (db(), rules(10, 10), profile(), key("zoe"));
    assert_eq!(p.package_set_rider_level(&d, &r, zoe, 5), Ok(4_001));
    assert_eq!(level_of(&p, &r, zoe), 5);
    assert_eq!(p.riders[&zoe].max_achieved_level, 4, "Rider_UpdateLevel ran on the row");
    assert_eq!(p.package_set_rider_level(&d, &r, zoe, 5), Ok(4_001), "the same level: nothing to do");
    assert_eq!(p.package_set_rider_level(&d, &r, zoe, 3), Ok(2_001));
    assert_eq!((level_of(&p, &r, zoe), p.riders[&zoe].max_achieved_level), (3, 2));
    assert_eq!(p.package_set_rider_level(&d, &r, 0, 10), Ok(9_001));
    assert_eq!(level_of(&p, &r, zoe), 10);
    for bad in [0, 11, -3, i64::MAX] {
        assert_eq!(
            p.package_set_rider_level(&d, &r, zoe, bad),
            Err(CareerError::LevelOutOfRange { level: bad, top: 10 })
        );
    }
}

#[test]
fn levels_past_ten_take_the_purchase_fields_without_the_spend() {
    let (d, r, mut p, zoe) = (db(), rules(15, 10), profile(), key("zoe"));
    let credits = p.credits();
    let xp = p.package_set_rider_level(&d, &r, zoe, 15).unwrap();
    let s = &p.riders[&zoe];
    assert_eq!((level_of(&p, &r, zoe), s.max_purchased_level, s.max_achieved_level), (15, 14, 14));
    assert_eq!(s.money_earned, xp);
    assert_eq!(p.credits(), credits, "a set level is not bought");
    assert_eq!(level_purchase_tables(s, &r.level_thresholds, &r.level_prices), None);
    let broken = Rules { level_thresholds: vec![1000, 2000, 3000], level_prices: vec![0, -5, 0], ..Rules::default() };
    let mut q = profile();
    assert_eq!(
        q.package_set_rider_level(&d, &broken, zoe, 2),
        Err(CareerError::LevelUnreachable { level: 2, reached: 1 })
    );
    assert_eq!(q.riders[&zoe], RiderStats::default(), "a refusal writes nothing");
}

#[test]
fn grants_follow_inventory_add_and_the_tables_room() {
    let (d, mut p) = (db(), profile());
    let flags = p.attribs[&ATTRIB_FLAGS];
    assert_eq!(p.package_grant(&d, key("gear_headlamp")), Ok(Granted { kind: 2, key: key("gear_headlamp") }));
    assert_eq!(p.attribs[&ATTRIB_FLAGS], flags | 1 << 5, "the gear type joins GLFG");
    assert_eq!(p.package_grant(&d, key("gear_headlamp")), Err(CareerError::AlreadyOwned(key("gear_headlamp"))));
    assert!(p.package_grant(&d, key("gear_far")).is_ok());
    assert_eq!(p.attribs[&ATTRIB_FLAGS], flags | 1 << 5, "slw: a type from 32 on adds no bit");
    assert_eq!(p.package_grant(&d, 0xDEAD_BEEF), Err(CareerError::UnknownItem(0xDEAD_BEEF)));
    assert!(p.package_grant(&d, key("geotag_one")).is_ok());
    assert_eq!(
        p.package_grant(&d, key("suit_default_zoe")),
        Err(CareerError::TableFull { table: "equipment", capacity: 3 }),
        "the rows at the open (0) + maxinsert (3)"
    );
    p.rows_at_open.equipment = 10;
    assert_eq!(p.package_grant(&d, key("elise")), Ok(Granted { kind: 5, key: key("elise") }));
    assert!(p.riders.contains_key(&key("elise")));
    assert_eq!(p.persistent_stat("RiderUnlock_Elise"), 1);
    assert_eq!(
        p.package_grant(&d, key("eddie")),
        Err(CareerError::TableFull { table: "character_stats", capacity: 2 })
    );
    assert!(!p.owned_items.contains(&key("eddie")), "a refusal writes nothing");
    p.rows_at_open.character_stats = 1;
    assert!(p.package_grant(&d, key("eddie")).is_ok());
    assert_eq!(p.persistent_stat("RiderUnlock_Eddie"), 0, "not a name the stats service registers");
}

#[test]
fn removals_take_the_row_out_without_paying() {
    let (d, mut p) = (db(), profile());
    let headlamp = ItemRef { key: key("gear_headlamp"), src: 0 };
    p.owned_items.insert(headlamp.key);
    p.generated.insert(7, GeneratedItem { equip_id: 7, kind: 1, cost: 9000, ..GeneratedItem::default() });
    let credits = p.credits();
    assert_eq!(p.package_remove(&d, headlamp), Ok(2));
    assert_eq!(p.package_remove(&d, headlamp), Err(CareerError::NotOwned(headlamp.key)));
    assert_eq!(p.package_remove(&d, ItemRef { key: 7, src: 1 }), Ok(1));
    assert!(p.generated.is_empty());
    assert_eq!(p.package_remove(&d, ItemRef { key: 7, src: 1 }), Err(CareerError::NotOwned(7)));
    assert_eq!(p.package_remove(&d, ItemRef { key: key("zoe"), src: 0 }), Err(CareerError::NotAnItem(key("zoe"))));
    assert_eq!(p.package_remove(&d, ItemRef { key: 1, src: 2 }), Err(CareerError::UnknownItem(1)));
    assert_eq!(p.credits(), credits);
}

fn fresh_row(d: &CareerDb, r: &Rules, level: i64) -> RiderStats {
    let mut q = profile();
    q.package_set_rider_level(d, r, key("zoe"), level).unwrap();
    q.riders[&key("zoe")].clone()
}

fn game_row(p: &Profile, r: &Rules, rider: u32) -> bool {
    let s = &p.riders[&rider];
    let index = level_of(p, r, rider) - 1;
    s.max_purchased_level <= index + 1 && s.max_achieved_level == index
}

#[test]
fn a_lowered_level_is_the_row_the_game_makes_for_it() {
    let (d, r, zoe) = (db(), rules(15, 10), key("zoe"));
    let mut p = profile();
    p.riders.get_mut(&zoe).unwrap().last_board = (key("board_zoe_default"), 0);
    let top = fresh_row(&d, &r, 15);
    for level in 1..=15 {
        p.package_set_rider_level(&d, &r, zoe, 15).unwrap();
        let credits = p.credits();
        let xp = p.package_set_rider_level(&d, &r, zoe, level).unwrap();
        assert_eq!(level_of(&p, &r, zoe), level);
        assert!(game_row(&p, &r, zoe), "level {level}: {:?}", p.riders[&zoe]);
        assert_eq!(p.credits(), credits, "level {level}: nothing paid or paid back");
        assert_eq!(p.riders[&zoe].last_board, (key("board_zoe_default"), 0), "LASTEQUIPPED kept");
        let mut want = fresh_row(&d, &r, level);
        want.last_board = (key("board_zoe_default"), 0);
        if (10..15).contains(&level) {
            assert_eq!(want.max_purchased_level, if level > 10 { level - 1 } else { 0 });
            assert_eq!(p.riders[&zoe].max_purchased_level, level, "level {level}: the bought next level kept");
            assert_eq!(level_purchase_tables(&p.riders[&zoe], &r.level_thresholds, &r.level_prices), None);
        } else {
            assert_eq!(p.riders[&zoe], want, "level {level}: the raise's row");
        }
        assert_eq!(xp, want.money_earned, "level {level}: the level's first XP");
        p.package_set_rider_level(&d, &r, zoe, 15).unwrap();
        let mut back = top.clone();
        back.last_board = (key("board_zoe_default"), 0);
        assert_eq!(p.riders[&zoe], back, "level {level}: raised again, the raise's row");
    }
}

#[test]
fn a_lowered_xp_is_its_level_on_a_new_row() {
    let (d, r, mut p, zoe) = (db(), rules(10, 10), profile(), key("zoe"));
    for (xp, level) in [(9_500, 10), (3_000, 3), (3_001, 4), (2_999, 3), (1_000, 1), (1_001, 2), (0, 1)] {
        p.package_set_rider_level(&d, &r, zoe, 10).unwrap();
        assert_eq!(p.package_set_rider_xp(&d, &r, zoe, xp), Ok(xp));
        let s = &p.riders[&zoe];
        assert_eq!((level_of(&p, &r, zoe), s.max_achieved_level), (level, level - 1), "{xp} XP");
        assert_eq!((s.next_level_offset, s.max_purchased_level), (0, 0), "{xp} XP");
    }
    assert_eq!(p.package_add_rider_xp(&d, zoe, 4_500), Ok(4_500));
    assert_eq!(level_of(&p, &r, zoe), 5);
}

#[test]
fn a_lowered_xp_buys_again_only_what_was_bought() {
    let (d, r, zoe) = (db(), rules(15, 10), key("zoe"));
    let mut p = profile();
    let top_xp = p.package_set_rider_level(&d, &r, zoe, 15).unwrap();
    for xp in [top_xp - 1, 12_000, 10_500, 9_001, 9_000, 5_000, 0] {
        p.package_set_rider_level(&d, &r, zoe, 15).unwrap();
        assert_eq!(p.package_set_rider_xp(&d, &r, zoe, xp), Ok(xp));
        assert!(game_row(&p, &r, zoe), "{xp} XP: {:?}", p.riders[&zoe]);
        assert!(level_of(&p, &r, zoe) <= 15);
    }
    let mut q = profile();
    q.package_set_rider_level(&d, &r, zoe, 10).unwrap();
    q.package_add_rider_xp(&d, zoe, 50_000).unwrap();
    assert_eq!(q.package_set_rider_xp(&d, &r, zoe, 20_000), Ok(20_000));
    let s = &q.riders[&zoe];
    assert_eq!((level_of(&q, &r, zoe), s.max_purchased_level), (10, 0));
    assert_eq!(level_purchase_tables(s, &r.level_thresholds, &r.level_prices), Some((10, 1_000_000)), "offered");
}
