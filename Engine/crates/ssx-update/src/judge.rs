use crate::json::Refused;
use crate::keys::{KeyList, MAX_KEYS};
use crate::pointer::{Addresses, MAX_POINTER, Pointer};
use crate::signed::{PublicKey, open};
use crate::types::{BuildId, Channel, Hash, Line, Platform, Time};

const AHEAD_DAYS: i64 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    File(Vec<u8>),
    Missing,
    Date(String),
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    pub pc: Time,
    pub built: Time,
}

pub type Refusals = Vec<(usize, String)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
    pub file: Vec<u8>,
    pub list: KeyList,
    pub expired: bool,
    pub now: Time,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeysJudged {
    pub keys: Option<Keys>,
    pub date: bool,
    pub refused: Refusals,
}

pub fn keys(
    roots: &[PublicKey],
    clock: Clock,
    fetched: &[Answer],
    stored: Option<&[u8]>,
    brought: Option<&[u8]>,
) -> KeysJudged {
    let read = |file: &[u8]| open(file, roots, MAX_KEYS).and_then(KeyList::read);
    let held = [stored, brought].into_iter().flatten().filter_map(|file| Some((file.to_vec(), read(file).ok()?)));
    let mut lists: Vec<(Vec<u8>, KeyList)> = held.collect();
    let now = lists.iter().map(|(_, list)| list.created).fold(clock.pc.max(clock.built), Time::max);
    let news = news(fetched, |file| {
        let list = read(file).map_err(Problem::from)?;
        ahead(list.created, now)?;
        Ok(list)
    });
    let answered = !news.valid.is_empty();
    lists.extend(news.valid);
    let best = lists.into_iter().rev().max_by_key(|(_, list)| list.counter);
    let keys = best.map(|(file, list)| {
        let now = now.max(list.created);
        Keys { file, expired: list.expires < now, list, now }
    });
    let date = !answered && news.date || keys.as_ref().is_some_and(|k| k.expired);
    KeysJudged { keys, date, refused: news.refused }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct News {
    pub file: Vec<u8>,
    pub pointer: Pointer,
    pub expired: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PointerJudged {
    pub news: Option<News>,
    pub confirmed: bool,
    pub empty: bool,
    pub date: bool,
    pub refused: Refusals,
}

#[derive(Clone, Copy, Debug)]
pub struct Asked<'a> {
    pub keys: &'a Keys,
    pub channel: Channel,
    pub platform: Platform,
    pub addresses: Addresses,
}

pub fn pointer(asked: Asked<'_>, fetched: &[Answer], stored: Option<&[u8]>) -> PointerJudged {
    let Asked { keys, channel, platform, addresses } = asked;
    let Some(allowed) = keys.list.channel(channel) else {
        return PointerJudged::default();
    };
    let read = |file: &[u8]| -> Result<Pointer, Refused> {
        let pointer = Pointer::read(open(file, &allowed.keys, MAX_POINTER)?, addresses)?;
        let fits = pointer.platform == platform && pointer.channel == channel;
        if !fits {
            return Err(Refused::new("platform, channel", "not the ones asked for"));
        }
        if pointer.pair.epoch != allowed.epoch {
            return Err(Refused::new("epoch", "not the key list's"));
        }
        Ok(pointer)
    };
    let stored = stored.and_then(|file| Some((file.to_vec(), read(file).ok()?)));
    let seen = stored.as_ref().map(|(_, pointer)| pointer.pair);
    let news = news(fetched, |file| {
        let pointer = read(file).map_err(Problem::from)?;
        ahead(pointer.created, keys.now)?;
        if seen.is_some_and(|seen| pointer.pair < seen) {
            return Err(Problem { why: "older than the one seen before".into(), date: false });
        }
        Ok(pointer)
    });
    let confirmed = !news.valid.is_empty();
    let empty = stored.is_none() && !fetched.is_empty() && fetched.iter().all(|a| *a == Answer::Missing);
    let best = stored.into_iter().chain(news.valid).rev().max_by_key(|(_, pointer)| pointer.pair);
    let best = best.map(|(file, pointer)| News { file, expired: pointer.expires < keys.now, pointer });
    PointerJudged { news: best, confirmed, empty, date: !confirmed && news.date, refused: news.refused }
}

struct Problem {
    why: String,
    date: bool,
}

impl From<Refused> for Problem {
    fn from(refused: Refused) -> Self {
        Self { why: refused.to_string(), date: false }
    }
}

fn ahead(created: Time, now: Time) -> Result<(), Problem> {
    let good = created <= now.plus_days(AHEAD_DAYS);
    let why = || Problem { why: format!("made on {}, and this PC says {}", created.day(), now.day()), date: true };
    good.then_some(()).ok_or_else(why)
}

struct Sorted<T> {
    valid: Vec<(Vec<u8>, T)>,
    refused: Refusals,
    date: bool,
}

fn news<T>(fetched: &[Answer], read: impl Fn(&[u8]) -> Result<T, Problem>) -> Sorted<T> {
    let mut sorted = Sorted { valid: Vec::new(), refused: Vec::new(), date: false };
    for (root, answer) in fetched.iter().enumerate() {
        let problem = match answer {
            Answer::File(file) => match read(file) {
                Ok(value) => {
                    sorted.valid.push((file.clone(), value));
                    continue;
                }
                Err(problem) => problem,
            },
            Answer::Missing => Problem { why: "no such file (404)".into(), date: false },
            Answer::Date(why) => Problem { why: why.clone(), date: true },
            Answer::Failed(why) => Problem { why: why.clone(), date: false },
        };
        sorted.date |= problem.date;
        sorted.refused.push((root, problem.why));
    }
    sorted
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Installed {
    pub id: BuildId,
    pub list: Option<Hash>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    Nothing,
    Complete,
    Update,
    GoBack,
    Newer,
}

pub fn offer(installed: Installed, pointer: &Pointer) -> Offer {
    if installed.list == Some(pointer.list) {
        Offer::Nothing
    } else if installed.id == pointer.id {
        Offer::Complete
    } else if pointer.id > installed.id {
        Offer::Update
    } else if pointer.withdrawn.contains(&installed.id.build) {
        Offer::GoBack
    } else {
        Offer::Newer
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    Channel(Channel),
    Ask,
    Later,
}

pub fn channel_of_new(installed: Installed, release: &PointerJudged, candidate: &PointerJudged) -> Found {
    if Line::of(&installed.id.version) == Line::Dev {
        return Found::Channel(Channel::Dev);
    }
    for (channel, judged) in [(Channel::Release, release), (Channel::Candidate, candidate)] {
        match &judged.news {
            Some(news) => {
                let names = match installed.list {
                    Some(list) => news.pointer.list == list,
                    None => news.pointer.id == installed.id,
                };
                if names {
                    return Found::Channel(channel);
                }
                if !judged.confirmed {
                    return Found::Later;
                }
            }
            None if judged.empty => {}
            None => return Found::Later,
        }
    }
    Found::Ask
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;
    use crate::testkit::docs::{self, PointerOf};
    use crate::testkit::{Key, NOW};

    const CLOCK: Clock = Clock { pc: NOW, built: Time(0) };

    fn key_list(counter: u64, root: &Key, created: Time, release: &Key, epoch: u64) -> Vec<u8> {
        root.sign(&json::write(&docs::keys(counter, created, &[(Channel::Release, epoch, &[release])])))
    }

    fn file(answer: &[u8]) -> Answer {
        Answer::File(answer.to_vec())
    }

    #[test]
    fn the_highest_key_list_of_an_own_root_key_counts() {
        let (root, second, thief, release) = (Key::new(), Key::new(), Key::new(), Key::new());
        let roots = [root.public(), second.public()];
        let list = |counter, by: &Key| key_list(counter, by, NOW, &release, 1);
        let (two, three, four) = (list(2, &root), list(3, &second), list(4, &root));
        let counter = |fetched: &[Answer], stored: Option<&[u8]>, brought: Option<&[u8]>| {
            keys(&roots, CLOCK, fetched, stored, brought).keys.map(|k| k.list.counter)
        };
        assert_eq!(counter(&[file(&two), file(&three)], None, None), Some(3));
        assert_eq!(counter(&[file(&two), file(&three)], Some(&four), None), Some(4), "an older one is no news");
        assert_eq!(counter(&[Answer::Missing, Answer::Failed("gone".into())], Some(&two), Some(&three)), Some(3));
        assert_eq!(counter(&[], None, None), None);
        let stolen = list(1 << 50, &thief);
        assert_eq!(counter(&[file(&stolen), file(&two)], Some(&stolen), None), Some(2));
        let other = key_list(2, &root, NOW, &Key::new(), 1);
        assert_eq!(keys(&roots, CLOCK, &[file(&other)], Some(&two), None).keys.unwrap().file, two);
        assert_eq!(keys(&roots, CLOCK, &[file(&other), file(&two)], None, None).keys.unwrap().file, other);
    }

    #[test]
    fn a_key_lists_life_is_compared_with_the_latest_time_known() {
        let (root, release) = (Key::new(), Key::new());
        let roots = [root.public()];
        let made = |counter, created| key_list(counter, &root, created, &release, 1);
        let old = made(5, NOW.plus_days(-431));
        let judged = keys(&roots, CLOCK, &[file(&old)], Some(&made(4, NOW)), None);
        assert!(judged.keys.as_ref().unwrap().expired, "no lower list stands in for an expired one");
        assert!(judged.date);
        let stopped = Clock { pc: Time(0), built: NOW };
        assert!(keys(&roots, stopped, &[file(&old)], None, None).keys.unwrap().expired);
        let ahead = |days| keys(&roots, CLOCK, &[file(&made(6, NOW.plus_days(days)))], None, None);
        assert!(ahead(2).keys.is_some() && !ahead(2).date);
        assert!(ahead(3).keys.is_none() && ahead(3).date);
        assert!(ahead(26_000).keys.is_none(), "2099");
        let known = made(5, NOW.plus_days(10));
        assert_eq!(
            keys(&roots, CLOCK, &[file(&made(6, NOW.plus_days(12)))], Some(&known), None).keys.unwrap().list.counter,
            6
        );
        let refused = keys(&roots, CLOCK, &[Answer::Date("the certificate ended".into()), Answer::Missing], None, None);
        assert!(refused.date && refused.refused.len() == 2);
    }

    fn trusted(release: &Key, epoch: u64) -> Keys {
        let root = Key::new();
        keys(&[root.public()], CLOCK, &[file(&key_list(1, &root, NOW, release, epoch))], None, None).keys.unwrap()
    }

    fn judged(keys: &Keys, fetched: &[Answer], stored: Option<&[u8]>) -> PointerJudged {
        let asked =
            Asked { keys, channel: Channel::Release, platform: Platform::LinuxX64, addresses: Addresses::Https };
        pointer(asked, fetched, stored)
    }

    fn signed(by: &Key, of: PointerOf) -> Vec<u8> {
        by.sign(&json::write(&docs::pointer(&of)))
    }

    #[test]
    fn no_pointer_leads_back() {
        let (key, other) = (Key::new(), Key::new());
        let keys = trusted(&key, 2);
        let at = |epoch, counter| signed(&key, PointerOf { epoch, counter, ..PointerOf::default() });
        let counter = |fetched: &[Answer], stored: Option<&[u8]>| {
            judged(&keys, fetched, stored).news.map(|n| n.pointer.pair.counter)
        };
        assert_eq!(counter(&[file(&at(2, 7)), file(&at(2, 9))], None), Some(9));
        let replayed = judged(&keys, &[file(&at(2, 7)), file(&at(2, 8))], Some(&at(2, 9)));
        assert_eq!(replayed.news.unwrap().pointer.pair.counter, 9);
        assert!(!replayed.confirmed && replayed.refused.len() == 2);
        assert_eq!(counter(&[file(&at(1, 1 << 50)), file(&at(2, 1))], Some(&at(1, 1 << 50))), Some(1));
        assert_eq!(counter(&[file(&at(3, 1))], None), None, "an epoch the key list does not know");
        assert_eq!(counter(&[file(&signed(&other, PointerOf { epoch: 2, ..PointerOf::default() }))], None), None);
        for of in [
            PointerOf { epoch: 2, channel: Channel::Dev, ..PointerOf::default() },
            PointerOf { epoch: 2, platform: Platform::WindowsX64, ..PointerOf::default() },
        ] {
            assert_eq!(counter(&[file(&signed(&key, of))], None), None);
        }
        let same = signed(&key, PointerOf { epoch: 2, counter: 9, build: 300, ..PointerOf::default() });
        let kept = judged(&keys, &[file(&same)], Some(&at(2, 9)));
        assert_eq!(kept.news.unwrap().pointer.id.build, 217, "the same pair with other bytes is no news");
    }

    #[test]
    fn an_expired_pointer_says_so() {
        let key = Key::new();
        let keys = trusted(&key, 1);
        let made = |created, days| signed(&key, PointerOf { created, days, ..PointerOf::default() });
        let old = judged(&keys, &[file(&made(NOW.plus_days(-100), 99))], None);
        assert!(old.news.unwrap().expired && old.confirmed);
        assert!(!judged(&keys, &[file(&made(NOW, 0))], None).news.unwrap().expired, "its last second counts");
        let future = judged(&keys, &[file(&made(NOW.plus_days(3), 30)), Answer::Missing], None);
        assert!(future.news.is_none() && future.date && !future.empty);
        assert!(judged(&keys, &[Answer::Missing, Answer::Missing], None).empty);
        assert!(!judged(&keys, &[Answer::Missing, Answer::Failed(String::new())], None).empty);
        let asked =
            Asked { keys: &keys, channel: Channel::Dev, platform: Platform::LinuxX64, addresses: Addresses::Https };
        assert_eq!(pointer(asked, &[file(&made(NOW, 9))], None).news, None);
    }

    #[test]
    fn the_first_row_that_fits_counts() {
        let of = |version: &str, build, withdrawn: &[u16]| {
            let of =
                PointerOf { version: version.into(), build, withdrawn: withdrawn.to_vec(), ..PointerOf::default() };
            Pointer::read(&json::write(&docs::pointer(&of)), Addresses::Https).unwrap()
        };
        let installed = |version: &str, build, list| Installed {
            id: BuildId { version: crate::types::Version::parse(version).unwrap(), build },
            list,
        };
        let pointer = of("0.5.0", 217, &[221]);
        let list = Some(pointer.list);
        let other = Some(Hash::of(b"another"));
        for (here, says) in [
            (installed("0.5.0", 217, list), Offer::Nothing),
            (installed("0.5.0", 217, other), Offer::Complete),
            (installed("0.5.0", 217, None), Offer::Complete),
            (installed("0.4.9", 300, other), Offer::Update),
            (installed("0.5.0-dev", 300, other), Offer::Update),
            (installed("0.5.0", 221, other), Offer::GoBack),
            (installed("0.5.1", 221, None), Offer::GoBack),
            (installed("0.5.0", 222, other), Offer::Newer),
            (installed("0.6.0-dev", 100, other), Offer::Newer),
        ] {
            assert_eq!(offer(here, &pointer), says, "{here:?}");
        }
    }

    #[test]
    fn a_new_folder_finds_its_channel() {
        let key = Key::new();
        let keys = trusted(&key, 1);
        let at = |build| judged(&keys, &[file(&signed(&key, PointerOf { build, ..PointerOf::default() }))], None);
        let nothing = judged(&keys, &[Answer::Missing, Answer::Missing], None);
        let silent = judged(&keys, &[Answer::Failed(String::new())], None);
        let here = |version: &str| Installed {
            id: BuildId { version: crate::types::Version::parse(version).unwrap(), build: 217 },
            list: None,
        };
        let found =
            |release: &PointerJudged, candidate: &PointerJudged| channel_of_new(here("0.5.0"), release, candidate);
        assert_eq!(found(&at(217), &silent), Found::Channel(Channel::Release));
        assert_eq!(found(&at(210), &at(217)), Found::Channel(Channel::Candidate));
        assert_eq!(found(&nothing, &at(217)), Found::Channel(Channel::Candidate));
        assert_eq!(found(&at(210), &at(216)), Found::Ask);
        assert_eq!(found(&nothing, &nothing), Found::Ask);
        assert_eq!(found(&silent, &at(217)), Found::Later, "the release may name it too");
        assert_eq!(found(&at(210), &silent), Found::Later);
        assert_eq!(channel_of_new(here("0.5.0-dev"), &silent, &silent), Found::Channel(Channel::Dev));
        let listed = Installed { list: Some(Hash::of(b"another")), ..here("0.5.0") };
        assert_eq!(channel_of_new(listed, &at(217), &at(217)), Found::Ask, "the same number is not the same list");
    }
}
