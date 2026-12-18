use super::super::{Profile, RiderStats, Rules, level_purchase_tables, level_row, update_rider_level};
use super::CareerError;
use crate::career::CareerDb;

const LEVEL_STEPS: usize = 64;

#[derive(Clone, Copy)]
enum Goal {
    Level(i64),
    Xp(i64),
}

fn purchase_fields(s: &mut RiderStats, thresholds: &[i64], next: i64) {
    let previous = next.checked_sub(2).and_then(|i| usize::try_from(i).ok()).and_then(|i| thresholds.get(i));
    s.max_purchased_level = next;
    s.next_level_offset = s.money_earned - previous.copied().unwrap_or(0);
}

fn raise(s: &mut RiderStats, rider: u32, rules: &Rules, goal: Goal, bought: i64) -> Result<(), CareerError> {
    let (thr, prices) = (&rules.level_thresholds, &rules.level_prices);
    for _ in 0..LEVEL_STEPS {
        let index = update_rider_level(s, thr, prices).0;
        if let Goal::Level(level) = goal
            && index + 1 >= level
        {
            return Ok(());
        }
        if let Some((next, _price)) = level_purchase_tables(s, thr, prices)
            && next <= bought
        {
            purchase_fields(s, thr, next);
            continue;
        }
        let row = level_row(s, thr, prices, usize::try_from(index).unwrap_or(0));
        let need = row.hi.saturating_add(1).saturating_sub(s.money_earned);
        if row.stop || need <= 0 {
            break;
        }
        let xp = s.money_earned.saturating_add(need);
        if let Goal::Xp(goal) = goal
            && xp > goal
        {
            return Ok(());
        }
        if xp > i64::from(i32::MAX) {
            return Err(CareerError::XpOverflow { rider, xp: s.money_earned, amount: need });
        }
        s.money_earned = xp;
    }
    match goal {
        Goal::Level(level) => {
            Err(CareerError::LevelUnreachable { level, reached: update_rider_level(s, thr, prices).0 + 1 })
        }
        Goal::Xp(_) => Ok(()),
    }
}

fn level_fields_made_again(s: &RiderStats) -> RiderStats {
    // PORT(choice): an XP or a level below the rider's makes the row's four level fields again (`CharacterStats_Create`
    // 0x824A9160's zeros) and raises them to the value asked; the console never lowers one (`CharacterStats_Add`
    // 0x824A9A00 takes only amounts above 0, `MAXACHIEVEDLEVEL` / `MAXPURCHASEDLEVEL` only grow). Stays: owned items
    // fixed and generated (rows, `LEVEL`, stats), the store's stock until its next purge (`Store_Refresh` 0x82524078
    // shows only offers of the current level), the inventory's slots until the next rider equip (0x82496F40), the
    // `LASTEQUIPPED_*` pairs, the `CharacterLevel_<Rider>` / `MaxCharacterLevel` stats (0x8251B008 raises them only).
    // Goes: a bought level above the new level + 1 (every row the game writes has `MAXPURCHASEDLEVEL` ≤ the level
    // index + 1: its only purchase is the next level at 0 %, 0x82410288 → 0x824993D0), not paid back.
    RiderStats { money_earned: 0, next_level_offset: 0, max_achieved_level: 0, max_purchased_level: 0, ..s.clone() }
}

fn keep_next_bought(s: &mut RiderStats, rules: &Rules, bought: i64) {
    let (thr, prices) = (&rules.level_thresholds, &rules.level_prices);
    update_rider_level(s, thr, prices);
    if let Some((next, _price)) = level_purchase_tables(s, thr, prices)
        && next <= bought
    {
        purchase_fields(s, thr, next);
        update_rider_level(s, thr, prices);
    }
}

impl Profile {
    pub fn package_set_rider_xp(
        &mut self,
        db: &CareerDb,
        rules: &Rules,
        rider: u32,
        value: i64,
    ) -> Result<i64, CareerError> {
        if !(0..=i64::from(i32::MAX)).contains(&value) {
            return Err(CareerError::XpOutOfRange(value));
        }
        let key = self.package_rider(db, rider)?;
        let old = self.rider_row(db, key).clone();
        if value >= old.money_earned {
            return self.package_add_rider_xp(db, key, value - old.money_earned);
        }
        let mut s = level_fields_made_again(&old);
        raise(&mut s, key, rules, Goal::Xp(value), old.max_purchased_level)?;
        s.money_earned = value;
        keep_next_bought(&mut s, rules, old.max_purchased_level);
        self.riders.insert(key, s);
        Ok(value)
    }

    pub fn package_set_rider_level(
        &mut self,
        db: &CareerDb,
        rules: &Rules,
        rider: u32,
        level: i64,
    ) -> Result<i64, CareerError> {
        let (thr, prices) = (&rules.level_thresholds, &rules.level_prices);
        let top = thr.len() as i64;
        if !(1..=top).contains(&level) {
            return Err(CareerError::LevelOutOfRange { level, top });
        }
        let rider = self.package_rider(db, rider)?;
        let old = self.rider_row(db, rider).clone();
        let now = update_rider_level(&mut old.clone(), thr, prices).0 + 1;
        let mut s = if level < now { level_fields_made_again(&old) } else { old.clone() };
        let bought = if level < now { old.max_purchased_level } else { i64::MAX };
        raise(&mut s, rider, rules, Goal::Level(level), bought)?;
        if level < now {
            keep_next_bought(&mut s, rules, bought);
        }
        self.riders.insert(rider, s);
        Ok(self.riders[&rider].money_earned)
    }
}
