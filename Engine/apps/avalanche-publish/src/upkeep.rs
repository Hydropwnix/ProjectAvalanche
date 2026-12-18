use std::collections::BTreeSet;

use anyhow::{Context as _, Result};
use serde_json::Value;
use ssx_update::types::{Channel, Line, Platform, Time};

use crate::record::Record;

fn early(channel: Option<Channel>) -> i64 {
    if channel == Some(Channel::Dev) { 20 } else { 60 }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Due {
    pub what: String,
    pub until: Time,
    pub due: bool,
}

pub fn due(record: &Record, now: Time) -> Vec<Due> {
    let of = |what: String, until: Time, channel: Option<Channel>| Due {
        what,
        until,
        due: now.plus_days(early(channel)) >= until,
    };
    let keys = record.keys().map(|keys| of("the key list".into(), keys.expires, None));
    let pointers = crate::record::channels().filter_map(|(channel, platform)| {
        let pointer = record.current(channel, platform)?;
        let mut due = of(format!("{} for {}", channel.name(), platform.name()), pointer.expires, Some(channel));
        let epoch = record.keys()?.channel(channel).map(|keys| keys.epoch);
        if epoch != Some(pointer.pair.epoch) {
            (due.until, due.due) = (now, true);
        }
        Some(due)
    });
    keys.into_iter().chain(pointers).collect()
}

const STAYS: i64 = 14;
const AFTER: i64 = 1;

pub fn old(record: &Record, releases: &[u8], now: Time) -> Result<Vec<u16>> {
    let all: Value = serde_json::from_slice(releases).context("no JSON of gh release list")?;
    let all = all.as_array().context("no list of releases")?;
    let mut old = Vec::new();
    let stay: BTreeSet<u16> = bases(record, Line::Dev).into_iter().chain(bases(record, Line::Stable)).collect();
    for release in all {
        let tag = release["tagName"].as_str().context("a release without a tag")?;
        let Some(build) = tag.strip_prefix("build-").and_then(|n| n.parse::<u16>().ok()) else { continue };
        let published = release["publishedAt"].as_str().and_then(Time::parse);
        let Some(published) = published.filter(|_| release["isDraft"].as_bool() == Some(false)) else { continue };
        let lists: Vec<_> = Platform::ALL.iter().filter_map(|p| record.lists.get(&(build, *p))).collect();
        let dev = !lists.is_empty() && lists.iter().all(|listed| listed.list.line == Line::Dev);
        let named = crate::record::channels().any(|(channel, platform)| {
            let mut pointers = record.pointers_of(channel, platform).peekable();
            while let Some(pointer) = pointers.next() {
                let until = pointers.peek().map(|next| next.created);
                if pointer.id.build == build && until.is_none_or(|until| until.plus_days(AFTER) > now) {
                    return true;
                }
            }
            false
        });
        if dev && !named && !stay.contains(&build) && published.plus_days(STAYS) <= now {
            old.push(build);
        }
    }
    old.sort_unstable();
    Ok(old)
}

pub fn bases(record: &Record, line: Line) -> Vec<u16> {
    let last = |channel: Channel, count: usize| {
        let mut builds = Vec::new();
        for pointer in Platform::ALL.iter().flat_map(|p| record.pointers_of(channel, *p).rev()) {
            let build = pointer.id.build;
            if !builds.contains(&build) && builds.len() < count {
                builds.push(build);
            }
        }
        builds
    };
    let wanted = match line {
        Line::Stable => [last(Channel::Release, 3), last(Channel::Candidate, 1), last(Channel::Dev, 1)],
        Line::Dev => [last(Channel::Dev, 2), last(Channel::Release, 1), Vec::new()],
    };
    let mut bases = Vec::new();
    for build in wanted.concat() {
        if !bases.contains(&build) {
            bases.push(build);
        }
    }
    bases
}
