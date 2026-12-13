use std::collections::BTreeMap;
use std::time::Instant;

use bevy_ecs::prelude::*;
use bevy_time::{Real, Time};
use lightyear::link::RecvPayload;
use lightyear::prelude::Link;

use super::Conditions;
use super::craft::Noise;

#[derive(Component)]
pub struct Conditioned {
    conditions: Conditions,
    noise: Noise,
    held: BTreeMap<(Instant, u64), RecvPayload>,
    taken: u64,
}

impl Conditioned {
    pub fn new(conditions: Conditions, seed: u64) -> Self {
        Self { conditions, noise: Noise(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1), held: BTreeMap::new(), taken: 0 }
    }

    pub fn take(&mut self, packet: RecvPayload, now: Instant) {
        let draw = (self.noise.draw() >> 11) as f64 / (1u64 << 53) as f64;
        if draw < f64::from(self.conditions.loss) {
            return;
        }
        let jitter = self.conditions.jitter.as_millis() as i64;
        let shift = if jitter > 0 { (self.noise.draw() % (2 * jitter as u64)) as i64 - jitter } else { 0 };
        let delay = (self.conditions.latency.as_millis() as i64 + shift).max(0);
        let due = now + std::time::Duration::from_millis(delay as u64);
        self.held.insert((due, self.taken), packet);
        self.taken += 1;
    }

    pub fn due(&mut self, now: Instant) -> Vec<RecvPayload> {
        let mut out = Vec::new();
        while let Some(entry) = self.held.first_entry() {
            if entry.key().0 > now {
                break;
            }
            out.push(entry.remove());
        }
        out
    }

    pub fn holding(&self) -> usize {
        self.held.len()
    }
}

#[derive(Resource)]
pub(super) struct LinkConditions {
    pub conditions: Conditions,
    pub base: u64,
    pub links: u64,
}

pub(super) fn condition_new_link(trigger: On<Add<Link>>, mut seeds: ResMut<LinkConditions>, mut commands: Commands) {
    let seed = seeds.base.wrapping_mul(1_000_003).wrapping_add(seeds.links);
    seeds.links += 1;
    commands.entity(trigger.entity).insert(Conditioned::new(seeds.conditions, seed));
}

pub(super) fn condition_received(time: Res<Time<Real>>, mut links: Query<(&mut Link, &mut Conditioned)>) {
    let now = time.last_update().unwrap_or_else(|| time.startup());
    for (mut link, mut conditioned) in &mut links {
        while let Some(packet) = link.recv.pop() {
            conditioned.take(packet, now);
        }
        for packet in conditioned.due(now) {
            link.recv.push_raw(packet);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn packet(k: u8) -> RecvPayload {
        RecvPayload::from(&[k][..])
    }

    #[test]
    fn a_packet_is_held_for_the_latency_on_the_apps_clock() {
        let c = Conditions { latency: Duration::from_millis(50), jitter: Duration::ZERO, loss: 0.0 };
        let mut link = Conditioned::new(c, 1);
        let t0 = Instant::now();
        link.take(packet(1), t0);
        link.take(packet(2), t0 + Duration::from_millis(10));
        assert!(link.due(t0 + Duration::from_millis(49)).is_empty());
        assert_eq!(link.due(t0 + Duration::from_millis(50)), vec![packet(1)]);
        assert_eq!(link.due(t0 + Duration::from_secs(1)), vec![packet(2)]);
        assert_eq!(link.holding(), 0);
    }

    #[test]
    fn the_same_seed_decides_the_same_and_the_draws_follow_the_conditions() {
        let c = Conditions { latency: Duration::from_millis(200), jitter: Duration::from_millis(30), loss: 0.05 };
        let t0 = Instant::now();
        let run = |seed: u64| {
            let mut link = Conditioned::new(c, seed);
            let mut delays = Vec::new();
            for k in 0..2_000u32 {
                let at = t0 + Duration::from_millis(u64::from(k));
                let n = link.taken;
                link.take(packet((k % 251) as u8), at);
                let kept = link.held.keys().find(|(_, seq)| *seq == n).filter(|_| link.taken > n);
                delays.push(kept.map(|(due, _)| due.duration_since(at).as_millis() as i64));
            }
            delays
        };
        let a = run(7);
        assert_eq!(a, run(7), "the same seed, the same decisions");
        assert_ne!(a, run(8), "another link's seed, other decisions");
        let lost = a.iter().filter(|d| d.is_none()).count();
        assert!((60..140).contains(&lost), "5 % of 2 000 lost: {lost}");
        let kept: Vec<i64> = a.iter().flatten().copied().collect();
        assert!(kept.iter().all(|d| (170..230).contains(d)), "200 ms ± 30 ms (whole ms, -30..30)");
        assert!(kept.contains(&170) && kept.contains(&229), "the jitter's whole range is drawn");
    }
}
