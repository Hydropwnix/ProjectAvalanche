use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use crate::http::limits::{Bucket, Rate, Verdict};

pub struct Throttle<K> {
    rate: Rate,
    capacity: usize,
    buckets: Mutex<HashMap<K, Bucket>>,
}

impl<K: Hash + Eq + Copy> Throttle<K> {
    pub fn new(rate: Rate, capacity: usize) -> Self {
        Self { rate, capacity, buckets: Mutex::new(HashMap::new()) }
    }

    pub fn spend(&self, key: K, now: Instant) -> Verdict {
        let mut buckets = self.buckets.lock().unwrap_or_else(PoisonError::into_inner);
        if !buckets.contains_key(&key) && buckets.len() >= self.capacity {
            let rate = self.rate;
            buckets.retain(|_, b| {
                b.refill(rate, now);
                !b.is_full(rate)
            });
            if buckets.len() >= self.capacity {
                return Verdict::Full;
            }
        }
        let bucket = buckets.entry(key).or_insert_with(|| Bucket::full(self.rate, now));
        bucket.refill(self.rate, now);
        bucket.take(self.rate)
    }

    pub fn peek(&self, key: K, now: Instant) -> Verdict {
        let mut buckets = self.buckets.lock().unwrap_or_else(PoisonError::into_inner);
        match buckets.get_mut(&key) {
            None => Verdict::Allowed,
            Some(b) => {
                b.refill(self.rate, now);
                b.peek(self.rate)
            }
        }
    }

    pub fn tracked(&self) -> usize {
        self.buckets.lock().map_or(0, |b| b.len())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn failures_lock_a_key_out_until_its_bucket_refills() {
        let t = Throttle::new(Rate { per_second: 1.0 / 60.0, burst: 3.0 }, 2);
        let t0 = Instant::now();
        assert_eq!(t.peek(7u8, t0), Verdict::Allowed);
        for _ in 0..3 {
            assert_eq!(t.spend(7u8, t0), Verdict::Allowed);
        }
        assert!(matches!(t.peek(7u8, t0), Verdict::Limited(d) if d.as_secs() == 60));
        assert!(matches!(t.spend(7u8, t0), Verdict::Limited(_)));
        assert_eq!(t.peek(7u8, t0 + Duration::from_secs(61)), Verdict::Allowed);
        assert_eq!(t.spend(8u8, t0), Verdict::Allowed);
        assert_eq!(t.spend(9u8, t0), Verdict::Full);
        assert_eq!(t.spend(9u8, t0 + Duration::from_secs(600)), Verdict::Allowed);
        assert!(t.tracked() <= 2);
    }

    #[test]
    fn an_older_time_after_a_newer_one_unlocks_nobody() {
        let t = Throttle::new(Rate { per_second: 1.0 / 60.0, burst: 3.0 }, 2);
        let t0 = Instant::now();
        let later = t0 + Duration::from_secs(90);
        for _ in 0..3 {
            assert_eq!(t.spend(7u8, later), Verdict::Allowed);
        }
        for now in [t0, later, t0, later] {
            assert!(matches!(t.peek(7u8, now), Verdict::Limited(_)), "{:?}", now - t0);
            assert!(matches!(t.spend(7u8, now), Verdict::Limited(_)), "{:?}", now - t0);
        }
        assert_eq!(t.peek(7u8, later + Duration::from_secs(61)), Verdict::Allowed);
    }
}
