use std::collections::BTreeSet;
use std::sync::Mutex;

use ssx_content::audio::opener::{Day, Marks, Opener as Rule};
use ssx_content::{BASE_NAMESPACE, ContentId};

use super::{MusicBox, RaceType};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opener {
    pub song: u32,
    pub key: ContentId,
    pub rule: Rule,
    pub day: Day,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapSong {
    pub map: ContentId,
    pub rule: Rule,
    pub music: ContentId,
}

#[derive(Clone, Debug)]
pub struct OpenerChoice {
    pub marks: Marks,
    pub map: Option<MapSong>,
}

// PORT(choice): an opener is marked when its song starts (the post that opens it), not when it is chosen: `once` and
// `day` in the profile's state of mod content (the game takes them each frame, the next save keeps them), `session` in
// this process's memory only; at most 64 started openers wait for the game (one plays per ride). The console had no
// opener and no mod state.
const MAX_STARTED: usize = 64;

static SESSION: Mutex<BTreeSet<ContentId>> = Mutex::new(BTreeSet::new());
static STARTED: Mutex<Vec<Opener>> = Mutex::new(Vec::new());

pub fn session_openers() -> BTreeSet<ContentId> {
    SESSION.lock().map(|s| s.clone()).unwrap_or_default()
}

pub fn take_started() -> Vec<Opener> {
    STARTED.lock().map(|mut s| std::mem::take(&mut *s)).unwrap_or_default()
}

pub(super) fn note_started(o: &Opener) {
    if let Ok(mut s) = SESSION.lock() {
        s.insert(o.key.clone());
    }
    if let Ok(mut s) = STARTED.lock() {
        if s.len() >= MAX_STARTED {
            s.remove(0);
        }
        s.push(o.clone());
    }
}

impl MusicBox {
    pub fn songs_of_entry(&self, id: &ContentId) -> Result<Vec<u32>, String> {
        if id.namespace() == BASE_NAMESPACE {
            let Some(sample) = id.path().strip_prefix("licensed/") else {
                return Err("a Pathfinder track plays only in a Deadly Descent".into());
            };
            let sample: u32 = sample.parse().map_err(|_| format!("{sample:?} is not a song's MBSI id"))?;
            return match self.song(sample) {
                Some(_) => Ok(vec![sample]),
                None => Err("no such song on the disc".into()),
            };
        }
        let ids: Vec<u32> =
            self.package.added.iter().copied().filter(|s| self.package.from.get(s) == Some(id)).collect();
        if ids.is_empty() {
            return Err("no song of it is taken for a level (its drops, or a stronger package's playlist)".into());
        }
        Ok(ids)
    }

    fn switched_on(&self, id: u32) -> bool {
        self.song(id).is_some_and(|s| s.level() >= 1)
    }

    pub fn opener(&self, choice: &OpenerChoice, race: Option<RaceType>) -> (Option<Opener>, Vec<String>) {
        let mut passed = Vec::new();
        let day = choice.marks.today;
        if let Some(m) = &choice.map {
            match self.songs_of_entry(&m.music) {
                Ok(_) if !choice.marks.due(&m.map, m.rule) => {
                    passed.push(format!("{} ({}): played", m.map, m.rule.name()));
                }
                Ok(ids) => match ids.into_iter().find(|&id| self.switched_on(id)) {
                    Some(song) => {
                        return (Some(Opener { song, key: m.map.clone(), rule: m.rule, day }), passed);
                    }
                    None => passed.push(format!("{} ({}): its music is switched off", m.map, m.rule.name())),
                },
                Err(why) => passed.push(format!("{} ({}): {why}", m.map, m.rule.name())),
            }
        }
        for &(song, rule) in &self.package.openers {
            let Some(key) = self.package.keys.get(&song) else { continue };
            let flag = race.and_then(RaceType::flag);
            if !choice.marks.due(key, rule) {
                passed.push(format!("{key} ({}): played", rule.name()));
            } else if !self.switched_on(song) {
                passed.push(format!("{key} ({}): switched off", rule.name()));
            } else if !flag.is_some_and(|f| self.song(song).is_some_and(|s| s.flag(f))) {
                passed.push(format!("{key} ({}): not for this event type ({race:?})", rule.name()));
            } else {
                return (Some(Opener { song, key: key.clone(), rule, day }), passed);
            }
        }
        (None, passed)
    }
}
