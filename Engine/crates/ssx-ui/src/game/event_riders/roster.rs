use std::collections::BTreeMap;

use super::said::{Said, What};

// PORT(choice): one in 10 s after a burst of 3, the service's own for its rooms (`chat.riders_rate`): what happens in
// between is one line. The console had no text chat.
const EVERY_S: f64 = 10.0;
const BURST: f64 = 3.0;
// PORT(choice): 60, as `chat.riders_again_secs`: a player whose connection fails again and again is a line a minute.
const AGAIN_S: f64 = 60.0;
// PORT(choice): 15, as `chat.riders_left_secs`: a player who comes back at once is no line at all.
const LEFT_S: f64 = 15.0;

#[derive(Clone, Debug)]
struct Told {
    name: String,
    there: bool,
    at: f64,
    away: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct Roster {
    began: bool,
    told: BTreeMap<[u8; 8], Told>,
    paid: f64,
}

impl Roster {
    pub fn step(&mut self, now: f64, others: &[([u8; 8], String)]) -> Vec<Said> {
        let mut said = Vec::new();
        if !std::mem::replace(&mut self.began, true) {
            for (key, name) in others {
                self.tell(*key, name, true, now);
            }
            said.push(Said::new(What::Here, others.iter().map(|(k, n)| (n.clone(), *k)).collect(), 0));
            return said;
        }
        let there: BTreeMap<&[u8; 8], &String> = others.iter().map(|(k, n)| (k, n)).collect();
        let mut left = Vec::new();
        for (key, told) in &mut self.told {
            if there.contains_key(key) {
                told.away = None;
            } else {
                let away = *told.away.get_or_insert(now);
                if told.there && now - away >= LEFT_S && now - told.at >= AGAIN_S {
                    left.push((told.name.clone(), *key));
                }
            }
        }
        self.told.retain(|key, t| t.there || there.contains_key(key) || now - t.at < AGAIN_S);
        let comes = |key: &[u8; 8]| self.told.get(key).is_none_or(|t| !t.there && now - t.at >= AGAIN_S);
        let joined: Vec<_> = others.iter().filter(|(k, _)| comes(k)).map(|(k, n)| (n.clone(), *k)).collect();
        if joined.is_empty() && left.is_empty() || self.paid - now > (BURST - 1.0) * EVERY_S {
            return said;
        }
        self.paid = self.paid.max(now) + EVERY_S;
        for (what, players) in [(What::Joined, joined), (What::Left, left)] {
            for (name, key) in &players {
                self.tell(*key, name, what == What::Joined, now);
            }
            if !players.is_empty() {
                said.push(Said::new(what, players, 0));
            }
        }
        said
    }

    fn tell(&mut self, key: [u8; 8], name: &str, there: bool, at: f64) {
        self.told.insert(key, Told { name: name.to_string(), there, at, away: None });
    }
}

#[cfg(test)]
mod tests;
