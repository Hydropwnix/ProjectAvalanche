use std::sync::Arc;
use std::time::Duration;

use super::Held;
use super::{
    HintReport, MAKES_PER_SECOND, MAX_EFFECTS, MAX_HINT_BYTES, MAX_LIGHTS, MAX_LOOKS, MAX_MODELS, MAX_MOVIES,
    MOVIE_STARTS_PER_SECOND, MOVIES_PER_PACKAGE, MovieReport, PlaceReport, PlaceSpec, PlaceSync, PlacedFrame, Places,
    SCRIPT_EFFECTS, SCRIPT_LIGHTS, SCRIPT_MODELS, Switch, WantedHint, WantedMovie, WantedPlace, fits,
};

pub type StateOf = (&'static str, Option<String>);

impl Places {
    pub fn level(&mut self, level: Option<u64>) -> Vec<(String, u64)> {
        if self.level == level {
            return Vec::new();
        }
        self.level = level;
        self.places.clear();
        let gone: Vec<(String, u64)> = std::mem::take(&mut self.hints).into_keys().collect();
        self.closed = gone.iter().map(|k| (k.clone(), ())).collect();
        self.dirty = true;
        gone
    }

    fn count(&self, package: &str, kind: usize) -> usize {
        self.places.values().filter(|h| h.want.package == package && h.want.spec.index() == kind).count()
    }

    pub fn make(&mut self, package: &str, spec: PlaceSpec, switch: Switch, now: Duration) -> Result<u32, String> {
        if self.level.is_none() {
            return Err("no level runs: a placement lives in a level".into());
        }
        let kind = spec.index();
        let (cap, what) = match spec {
            PlaceSpec::Effect(_) => (MAX_EFFECTS, "effects"),
            PlaceSpec::Light(_) => (MAX_LIGHTS, "lights"),
            PlaceSpec::Model(_) => (MAX_MODELS, "models"),
            PlaceSpec::Look(_) => (MAX_LOOKS, "objects' looks"),
        };
        if self.count(package, kind) >= cap {
            return Err(format!("the package places at most {cap} {what}"));
        }
        let all = self.places.values().filter(|h| h.want.spec.index() == kind).count();
        match spec {
            PlaceSpec::Light(_) if all >= SCRIPT_LIGHTS => {
                return Err(format!("the level's {SCRIPT_LIGHTS} light records for the scripts are in use"));
            }
            PlaceSpec::Model(_) if all >= SCRIPT_MODELS => {
                return Err(format!("the level's {SCRIPT_MODELS} model slots for the scripts are in use"));
            }
            PlaceSpec::Effect(_) if all >= SCRIPT_EFFECTS => {
                return Err(format!("the level's {SCRIPT_EFFECTS} effects for the scripts are in use"));
            }
            _ => {}
        }
        let p = self.packages.entry(package.to_string()).or_default();
        if !fits(&mut p.makes, now, MAKES_PER_SECOND) {
            return Err(format!("the package makes at most {MAKES_PER_SECOND} placements a second"));
        }
        p.makes.push_back(now);
        p.last = p.last.checked_add(1).ok_or("the package's placement numbers are used up")?;
        let n = p.last;
        self.version += 1;
        let want = WantedPlace { package: package.to_string(), n, version: self.version, serial: 0, spec, switch };
        self.places.insert((package.to_string(), n), Held { want, since: self.version });
        self.dirty = true;
        Ok(n)
    }

    pub fn get(&self, package: &str, n: u32) -> Option<&WantedPlace> {
        self.places.get(&(package.to_string(), n)).map(|h| &h.want)
    }

    pub fn set(&mut self, package: &str, n: u32, spec: PlaceSpec) -> Result<(), String> {
        let h = self.places.get_mut(&(package.to_string(), n)).ok_or("the placement is removed")?;
        if h.want.spec.index() != spec.index() {
            return Err(format!("a {} stays a {}: make a new one", h.want.spec.kind(), h.want.spec.kind()));
        }
        if h.want.spec != spec {
            self.version += 1;
            if h.want.spec.outcome() != spec.outcome() {
                h.since = self.version;
            }
            h.want.version = self.version;
            h.want.spec = spec;
            self.dirty = true;
        }
        Ok(())
    }

    pub fn switch(&mut self, package: &str, n: u32, switch: Switch) -> Result<(), String> {
        let h = self.places.get_mut(&(package.to_string(), n)).ok_or("the placement is removed")?;
        if switch == Switch::Finish && !matches!(h.want.spec, PlaceSpec::Effect(_)) {
            return Err(format!("only an effect finishes (this is a {}): stop it", h.want.spec.kind()));
        }
        self.version += 1;
        (h.want.version, h.since) = (self.version, self.version);
        if switch == Switch::On {
            h.want.serial += 1;
        }
        h.want.switch = switch;
        self.dirty = true;
        Ok(())
    }

    pub fn remove(&mut self, package: &str, n: u32) -> bool {
        let gone = self.places.remove(&(package.to_string(), n)).is_some();
        self.dirty |= gone;
        gone
    }

    pub fn state(&self, package: &str, n: u32, frame: &PlacedFrame) -> StateOf {
        let key = (package.to_string(), n);
        let Some(h) = self.places.get(&key) else { return ("removed", None) };
        let report = frame.places.get(&key).filter(|(v, _)| (h.since..=h.want.version).contains(v)).map(|(_, r)| r);
        match (report, h.want.switch) {
            (Some(PlaceReport::Failed(why)), _) => ("failed", Some(why.clone())),
            (_, Switch::Off) => ("stopped", None),
            (Some(PlaceReport::Finished), Switch::Finish) => ("finished", None),
            (_, Switch::Finish) => ("finishing", None),
            (Some(PlaceReport::Shown | PlaceReport::Finished), Switch::On) => ("shown", None),
            (Some(PlaceReport::Loading) | None, Switch::On) => ("loading", None),
        }
    }

    pub fn hint(&mut self, package: &str, text: &str, riding: bool, session: bool) -> Result<u64, String> {
        if !riding || self.level.is_none() {
            return Err("a hint pops up in a ride".into());
        }
        if session {
            return Err(
                "a network session shows no popup: it would pause the ride (the game's own are held back too)".into()
            );
        }
        if text.is_empty() || text.len() > MAX_HINT_BYTES {
            return Err(format!("a hint's text is 1 to {MAX_HINT_BYTES} bytes"));
        }
        if self.hints.keys().any(|(p, _)| p == package) {
            return Err("the package's last hint is still queued or up".into());
        }
        let id = self.next_id();
        self.hints
            .insert((package.to_string(), id), WantedHint { package: package.to_string(), id, text: text.into() });
        self.dirty = true;
        Ok(id)
    }

    fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    pub fn hint_state(&self, package: &str, id: u64, frame: &PlacedFrame) -> &'static str {
        let key = (package.to_string(), id);
        if self.hints.contains_key(&key) {
            return match frame.hints.get(&key) {
                Some(HintReport::Shown) => "shown",
                Some(HintReport::Closed) => "closed",
                Some(HintReport::Queued) | None => "queued",
            };
        }
        if self.closed.contains_key(&key) { "closed" } else { "none" }
    }

    pub fn hints_closed(&mut self, frame: &PlacedFrame) -> Vec<(String, u64)> {
        let done: Vec<(String, u64)> =
            self.hints.keys().filter(|k| frame.hints.get(*k) == Some(&HintReport::Closed)).cloned().collect();
        for k in &done {
            self.hints.remove(k);
            self.closed.insert(k.clone(), ());
        }
        self.dirty |= !done.is_empty();
        done
    }

    pub fn play(&mut self, mut m: WantedMovie, now: Duration) -> Result<u64, String> {
        let package = m.package.clone();
        if self.movies.values().filter(|o| o.package == package).count() >= MOVIES_PER_PACKAGE {
            return Err(format!("a package plays {MOVIES_PER_PACKAGE} movie at a time: stop its last one"));
        }
        if self.movies.len() >= MAX_MOVIES {
            return Err(format!("{MAX_MOVIES} movies play on anchors already"));
        }
        if let Some(o) = self.movies.values().find(|o| o.screen == m.screen && o.anchor == m.anchor) {
            return Err(format!("{}'s movie plays on {} {}", o.package, m.screen, m.anchor));
        }
        let p = self.packages.entry(package.clone()).or_default();
        if !fits(&mut p.movie_starts, now, MOVIE_STARTS_PER_SECOND) {
            return Err(format!("the package starts at most {MOVIE_STARTS_PER_SECOND} movies a second"));
        }
        p.movie_starts.push_back(now);
        m.id = self.next_id();
        let id = m.id;
        self.movies.insert((package, id), m);
        self.dirty = true;
        Ok(id)
    }

    pub fn movie_pause(&mut self, package: &str, id: u64, paused: bool) -> bool {
        let Some(m) = self.movies.get_mut(&(package.to_string(), id)) else { return false };
        if m.paused != paused {
            m.paused = paused;
            self.dirty = true;
        }
        true
    }

    pub fn movie_stop(&mut self, package: &str, id: u64) -> bool {
        let key = (package.to_string(), id);
        let gone = self.movies.remove(&key).is_some();
        if gone {
            self.over.insert(key, None);
            self.dirty = true;
        }
        gone
    }

    pub fn movie_state(&self, package: &str, id: u64, frame: &PlacedFrame) -> StateOf {
        let key = (package.to_string(), id);
        if let Some(m) = self.movies.get(&key) {
            return match frame.movies.get(&key) {
                Some(MovieReport::Failed(why)) => ("failed", Some(why.clone())),
                Some(MovieReport::Ended) => ("ended", None),
                Some(MovieReport::Playing | MovieReport::Paused) if m.paused => ("paused", None),
                Some(MovieReport::Playing | MovieReport::Paused) => ("playing", None),
                Some(MovieReport::Loading) | None => ("loading", None),
            };
        }
        match self.over.get(&key) {
            Some(None) => ("stopped", None),
            Some(Some(MovieReport::Failed(why))) => ("failed", Some(why.clone())),
            Some(Some(_)) => ("ended", None),
            None => ("none", None),
        }
    }

    pub fn movies_over(&mut self, frame: &PlacedFrame) -> Vec<(String, u64, Option<String>)> {
        let mut done = Vec::new();
        for (k, r) in &frame.movies {
            let why = match r {
                MovieReport::Ended => None,
                MovieReport::Failed(why) => Some(why.clone()),
                _ => continue,
            };
            if self.movies.remove(k).is_some() {
                self.over.insert(k.clone(), Some(r.clone()));
                done.push((k.0.clone(), k.1, why));
            }
        }
        self.dirty |= !done.is_empty();
        done
    }

    pub fn package_stopped(&mut self, name: &str) {
        let before = (self.places.len(), self.hints.len(), self.movies.len());
        self.places.retain(|(p, _), _| p != name);
        self.hints.retain(|(p, _), _| p != name);
        self.movies.retain(|(p, _), _| p != name);
        self.closed.retain(|(p, _), _| p != name);
        self.over.retain(|(p, _), _| p != name);
        self.packages.remove(name);
        self.dirty |= before != (self.places.len(), self.hints.len(), self.movies.len());
    }

    pub fn sync(&mut self) -> Arc<PlaceSync> {
        if std::mem::take(&mut self.dirty) {
            self.sync = Arc::new(PlaceSync {
                level: self.level,
                places: self.places.values().map(|h| h.want.clone()).collect(),
                hints: self.hints.values().cloned().collect(),
                movies: self.movies.values().cloned().collect(),
            });
        }
        self.sync.clone()
    }
}
