use ssx_formats::csvdb::Geotag;

use super::profile::Profile;

pub const RIDE_GEOTAGS: usize = 25;

pub const STAT_GEOCACHE_TOTAL_EARNINGS: &str = "GeoCacheTotalEarnings";
pub const STAT_GEOCACHE_COLLECTED_BY_PLAYER_EARNINGS: &str = "GeoCacheCollectedByPlayerEarnings";
pub const STAT_GEOCACHE_NUM_COLLECTED: &str = "GeoCacheNumCollected";
pub const STAT_GEOCACHE_NUM_COLLECTED_FROM_FRIEND: &str = "GeoCacheNumCollectedFromFriend";

pub fn pickup_value(level: u32, quality: u32) -> i64 {
    let pow = 2f64.powf(f64::from(level as f32)) as f32;
    (pow as i32 as i64) * (i64::from(quality) + 1) * 100
}

pub fn geotag_key(track: u32, id: u32) -> u64 {
    (u64::from(id) << 32).wrapping_add(u64::from(track).wrapping_mul(10_000_000_000))
}

impl Profile {
    pub fn collect_geotag(&mut self, track: u32, g: &Geotag) -> Option<i64> {
        let key = geotag_key(track, g.id);
        if !self.collected_geotags.insert(key) {
            return None;
        }
        let value = pickup_value(g.level, g.quality);
        let earned = u32::try_from(value).unwrap_or(u32::MAX);
        self.add_persistent_stat(STAT_GEOCACHE_TOTAL_EARNINGS, earned);
        self.add_persistent_stat(STAT_GEOCACHE_COLLECTED_BY_PLAYER_EARNINGS, earned);
        self.add_persistent_stat(STAT_GEOCACHE_NUM_COLLECTED, 1);
        self.add_persistent_stat(STAT_GEOCACHE_NUM_COLLECTED_FROM_FRIEND, 0);
        let value = value.max(-self.credits());
        self.add_credits(value, true);
        Some(value)
    }

    pub fn geotag_placed(&self, track: u32, id: u32) -> bool {
        !self.collected_geotags.contains(&geotag_key(track, id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_double_per_level_and_scale_with_quality() {
        assert_eq!(pickup_value(1, 0), 200);
        assert_eq!(pickup_value(5, 1), 6400);
        assert_eq!(pickup_value(11, 4), 1_024_000);
        assert_eq!(geotag_key(0, 7), 7 << 32);
        assert_eq!(geotag_key(1, 0), 10_000_000_000);
    }

    #[test]
    fn a_geotag_pays_once() {
        let mut p = Profile::new();
        let g = Geotag { id: 3, quality: 2, level: 4, position: [0.0; 3] };
        assert_eq!(p.collect_geotag(9, &g), Some(4800));
        assert_eq!((p.credits(), p.earned()), (4500 + 4800, 4800));
        assert_eq!(p.collect_geotag(9, &g), None);
        assert!(!p.geotag_placed(9, 3) && p.geotag_placed(9, 4));
    }

    #[test]
    fn a_pickup_counts_in_the_stats_while_they_are_writeable() {
        let mut p = Profile::new();
        let g = |id| Geotag { id, quality: 1, level: 5, position: [0.0; 3] };
        assert_eq!(p.collect_geotag(9, &g(1)), Some(6400));
        assert_eq!(p.collect_geotag(9, &g(2)), Some(6400));
        let stats = |p: &Profile| {
            [
                STAT_GEOCACHE_TOTAL_EARNINGS,
                STAT_GEOCACHE_COLLECTED_BY_PLAYER_EARNINGS,
                STAT_GEOCACHE_NUM_COLLECTED,
                STAT_GEOCACHE_NUM_COLLECTED_FROM_FRIEND,
            ]
            .map(|s| p.persistent_stat(s))
        };
        assert_eq!(stats(&p), [12800, 12800, 2, 0]);
        assert!(p.stats.records.contains_key(&ssx_formats::attrib::fnv1(b"GeoCacheNumCollectedFromFriend")));
        p.stats.writeable = false;
        assert_eq!(p.collect_geotag(9, &g(3)), Some(6400));
        assert_eq!((stats(&p), p.credits()), ([12800, 12800, 2, 0], 4500 + 3 * 6400));
    }
}
