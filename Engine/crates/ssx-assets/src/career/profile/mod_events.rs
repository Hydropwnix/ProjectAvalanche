use ssx_content::profile_state::{ModState, StateValue};
use ssx_content::{ContentId, Kind};
use ssx_formats::attrib::fnv1;

use super::mod_state::ModKey;
use super::{DropCounts, DropState, ExploreScore, Profile};
use crate::career::CareerDb;

pub fn added_id(name: &str, kind: Kind) -> Option<ContentId> {
    let (ns, path) = name.split_once(':')?;
    ContentId::new(ns, kind, path).ok().filter(|id| id.namespace() != ssx_content::BASE_NAMESPACE)
}

fn visit_field(stat: u32) -> String {
    format!("visit_{stat:08x}")
}

const SCORE: [&str; 10] = [
    "score",
    "split0",
    "split1",
    "split2",
    "split3",
    "attempts",
    "deaths",
    "rewinds",
    "score_modified",
    "attempts_remaining",
];
const MEDALS: [&str; 3] = ["bronze", "silver", "gold"];

fn u32_of(state: &ModState, id: &ContentId, field: &str) -> Option<u32> {
    state.int(id, field).and_then(|v| u32::try_from(v).ok())
}

fn words(state: &ModState, id: &ContentId, key: u32) -> Option<[u32; 5]> {
    let w: Vec<u32> = (1..5).map(|i| u32_of(state, id, &format!("w{i}")).unwrap_or(0)).collect();
    w.iter().any(|&x| x != 0).then(|| [key, w[0], w[1], w[2], w[3]])
}

impl Profile {
    pub fn added_event_id(&self, drop: u32) -> Option<&ContentId> {
        match self.mod_keys.get(&drop) {
            Some(ModKey::Event { id }) => Some(id),
            _ => None,
        }
    }

    pub(super) fn record_added_places(&mut self, db: &CareerDb) {
        for e in &db.events {
            if let Some(id) = added_id(&e.name, Kind::Event) {
                self.mod_keys.insert(e.key, ModKey::Event { id });
            }
        }
        for p in &db.peaks {
            if let Some(id) = added_id(&p.name, Kind::Peak) {
                self.mod_keys.insert(p.key, ModKey::Peak { id });
            }
        }
        for r in &db.ranges {
            if let Some(id) = added_id(&r.name, Kind::Range) {
                let visits = db
                    .riders
                    .iter()
                    .map(|x| fnv1(crate::career::new_game::range_visit_stat(r.key, &x.display_name).as_bytes()))
                    .collect();
                self.mod_keys.insert(r.key, ModKey::Range { id, visits });
            }
        }
    }

    pub(super) fn adopt_place(&mut self, key: u32, m: &ModKey, state: &ModState) {
        match m {
            ModKey::Event { id } => {
                match state.int(id, "state") {
                    Some(1) => _ = self.drop_states.insert(key, DropState::Unlocked),
                    Some(2) => _ = self.drop_states.insert(key, DropState::Completed),
                    _ => {}
                }
                let n = |f: &str| u32_of(state, id, f);
                if let (Some(c), Some(f)) = (n("completions"), n("failures")) {
                    let unk_flag = n("unk_flag").and_then(|v| u8::try_from(v).ok()).unwrap_or(0);
                    self.drop_counts.insert(key, DropCounts { completions: c, failures: f, unk_flag });
                }
                if let Some(score) = n("score") {
                    let g = |i: usize| n(SCORE[i]).unwrap_or(0);
                    self.explore_scores.insert(
                        key,
                        ExploreScore {
                            score,
                            splits: [g(1), g(2), g(3), g(4)],
                            attempts: g(5),
                            deaths: g(6),
                            rewinds: g(7),
                            score_modified: g(8),
                            unk_attempts_remaining: g(9),
                        },
                    );
                }
                if state.bool(id, "purchased") == Some(true) {
                    self.purchased.insert(key);
                }
                let medals = MEDALS.map(|f| n(f).unwrap_or(0));
                if medals.iter().any(|&c| c > 0) {
                    self.medals.insert(key, medals);
                }
            }
            ModKey::Peak { id } => {
                if let Some(w) = words(state, id, key) {
                    self.peak_modes.insert(key, w);
                }
            }
            ModKey::Range { id, visits } => {
                if let Some(w) = words(state, id, key) {
                    self.range_modes.insert(key, w);
                }
                for &stat in visits {
                    if let Some(v) = u32_of(state, id, &visit_field(stat)).filter(|&v| v > 0) {
                        let r = ssx_formats::save::chunks::StatRecord {
                            key: stat,
                            value: v,
                            key_again: stat,
                            scope: 2,
                            kind: 0,
                            initial: 0,
                        };
                        self.stats.records.insert(stat, r);
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn remove_place(&mut self, key: u32, m: &ModKey) {
        match m {
            ModKey::Event { .. } => {
                self.drop_states.remove(&key);
                self.drop_counts.remove(&key);
                self.explore_scores.remove(&key);
                self.purchased.remove(&key);
                self.medals.remove(&key);
            }
            ModKey::Peak { .. } => _ = self.peak_modes.remove(&key),
            ModKey::Range { visits, .. } => {
                self.range_modes.remove(&key);
                for stat in visits {
                    self.stats.records.remove(stat);
                }
            }
            _ => {}
        }
    }

    pub(super) fn place_to_state(&self, key: u32, m: &ModKey, st: &mut ModState) {
        let id = match m {
            ModKey::Event { id } | ModKey::Peak { id } | ModKey::Range { id, .. } => id,
            _ => return,
        };
        st.entries.remove(id);
        let set = |st: &mut ModState, f: &str, v: u32| _ = st.set(id, f, StateValue::Int(i64::from(v)));
        match m {
            ModKey::Event { .. } => {
                match self.drop_state(key) {
                    DropState::Unlocked => set(st, "state", 1),
                    DropState::Completed => set(st, "state", 2),
                    DropState::Locked => {}
                }
                if let Some(c) = self.drop_counts.get(&key) {
                    set(st, "completions", c.completions);
                    set(st, "failures", c.failures);
                    set(st, "unk_flag", u32::from(c.unk_flag));
                }
                if let Some(s) = self.explore_scores.get(&key) {
                    let v = [s.score, s.splits[0], s.splits[1], s.splits[2], s.splits[3], s.attempts, s.deaths];
                    let w = [s.rewinds, s.score_modified, s.unk_attempts_remaining];
                    for (f, x) in SCORE.iter().zip(v.into_iter().chain(w)) {
                        set(st, f, x);
                    }
                }
                if let Some(m) = self.medals.get(&key) {
                    for (f, &c) in MEDALS.iter().zip(m).filter(|(_, c)| **c > 0) {
                        set(st, f, c);
                    }
                }
                if self.purchased.contains(&key) {
                    st.set(id, "purchased", StateValue::Bool(true));
                }
            }
            ModKey::Peak { .. } | ModKey::Range { .. } => {
                let w = if matches!(m, ModKey::Peak { .. }) { &self.peak_modes } else { &self.range_modes };
                if let Some(w) = w.get(&key) {
                    for (i, &x) in w.iter().enumerate().skip(1).filter(|(_, x)| **x != 0) {
                        set(st, &format!("w{i}"), x);
                    }
                }
                if let ModKey::Range { visits, .. } = m {
                    for &stat in visits {
                        if let Some(r) = self.stats.records.get(&stat).filter(|r| r.value > 0) {
                            set(st, &visit_field(stat), r.value);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(s: &str) -> ContentId {
        s.parse().unwrap()
    }

    #[test]
    fn an_added_record_is_known_by_its_name() {
        assert_eq!(added_id("pkg:tests/one", Kind::Event), Some(id("pkg:event/tests/one")));
        assert_eq!(added_id("alps_peak_1", Kind::Peak), None);
        assert_eq!(added_id("ssx:alps", Kind::Range), None);
    }

    #[test]
    fn added_progress_lives_beside_the_save() {
        let (ev, pk, rg, stat) = (0x1111_0001, 0x1111_0002, 0x1111_0003, 0x2222_0001);
        let text = r#"format = 1
["pkg:event/e"]
state = 2
completions = 3
failures = 1
unk_flag = 0
score = 61000
split0 = 15000
split1 = 30000
split2 = 45000
split3 = 0
attempts = 4
deaths = 1
rewinds = 2
score_modified = 4294967295
attempts_remaining = 0
gold = 1
silver = 2
purchased = true
["pkg:peak/p"]
w1 = 1
w4 = 1
["pkg:range/r"]
w1 = 1
w4 = 1
visit_22220001 = 5
["gone:event/old"]
state = 1
"#;
        let mut p = Profile { mod_state: ModState::parse(text.as_bytes()).unwrap(), ..Profile::default() };
        p.mod_keys.insert(ev, ModKey::Event { id: id("pkg:event/e") });
        p.mod_keys.insert(pk, ModKey::Peak { id: id("pkg:peak/p") });
        p.mod_keys.insert(rg, ModKey::Range { id: id("pkg:range/r"), visits: vec![stat] });
        let state = p.mod_state.clone();
        for (&k, m) in &p.mod_keys.clone() {
            p.adopt_place(k, m, &state);
        }
        assert_eq!(p.drop_state(ev), DropState::Completed);
        assert_eq!(p.drop_counts[&ev], DropCounts { completions: 3, failures: 1, unk_flag: 0 });
        assert_eq!((p.explore_scores[&ev].score, p.explore_scores[&ev].splits[2]), (61000, 45000));
        assert_eq!(p.medals[&ev], [0, 2, 1]);
        assert!(p.purchased.contains(&ev));
        assert_eq!(p.peak_modes[&pk], [pk, 1, 0, 0, 1]);
        assert_eq!(p.range_word(0, rg), 1);
        assert_eq!(p.stats.records[&stat].value, 5);
        let disc = p.disc_view();
        assert!(!disc.drop_states.contains_key(&ev) && !disc.explore_scores.contains_key(&ev));
        assert!(!disc.medals.contains_key(&ev) && !disc.purchased.contains(&ev) && !disc.drop_counts.contains_key(&ev));
        assert!(!disc.peak_modes.contains_key(&pk) && !disc.range_modes.contains_key(&rg));
        assert!(!disc.stats.records.contains_key(&stat));
        let st = p.state_to_write();
        for (i, fields) in &p.mod_state.entries {
            for (k, v) in fields {
                assert_eq!(st.get(i, k), Some(v), "{i} {k}");
            }
        }
        assert_eq!(st.entries.len(), p.mod_state.entries.len());
        p.medals.get_mut(&ev).unwrap()[2] += 1;
        p.stats.records.get_mut(&stat).unwrap().value += 1;
        let st = p.state_to_write();
        assert_eq!(st.int(&id("pkg:event/e"), "gold"), Some(2));
        assert_eq!(st.int(&id("pkg:range/r"), "visit_22220001"), Some(6));
    }
}
