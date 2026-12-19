use std::collections::{BTreeMap, BTreeSet};

use ssx_update::json::{self, Value};
use ssx_update::keys::{KeyList, MAX_KEYS};
use ssx_update::list::{BuildList, Data};
use ssx_update::pointer::{Pointer, Setup};
use ssx_update::signed::{PublicKey, open};
use ssx_update::types::{BuildId, Channel, Line, Platform, Time};

use crate::MAX_OBJECTS;
use crate::package::kind;
use crate::record::{Listed, Record};

pub fn life(channel: Channel) -> i64 {
    match channel {
        Channel::Release | Channel::Candidate => 184,
        Channel::Dev => 30,
    }
}

pub const KEYS_LIFE: i64 = 430;

pub fn of_a_list(listed: &Listed) -> Vec<String> {
    let list = &listed.list;
    let mut refused = Vec::new();
    let of = format!("build {} for {}", list.id.build, list.platform.name());
    let mut no = |why: String| refused.push(format!("{of}: {why}"));
    if list.commit.as_deref().is_none_or(|commit| !crate::make::is_commit(commit)) {
        no("no commit".into());
    }
    if list.protocol.is_none() {
        no("no protocol".into());
    }
    for name in Data::ALL.map(Data::name).into_iter().chain(["update"]) {
        if !listed.data.iter().any(|known| known == name) {
            no(format!("data: no {name}"));
        }
    }
    for (data, formats) in &list.data {
        if !(formats.reads_from..=formats.reads_to).contains(&formats.writes) {
            no(format!("data: it could not read the {} it writes", data.name()));
        }
    }
    for file in &list.files {
        let Some(kind) = kind(&file.path, list.platform) else {
            no(format!("{}: of no part", file.path));
            continue;
        };
        if (file.program, file.check) != (kind.program, kind.check) {
            let check = if kind.check { "with check" } else { "without check" };
            let program = if kind.program { "a program" } else { "no program" };
            no(format!("{}: is {program}, {check}", file.path));
        }
    }
    for program in ["avalanche-game", "avalanche-movie"] {
        let there = list.files.iter().any(|f| {
            let name = f.path.as_str().strip_prefix("app/").unwrap_or_default();
            name.strip_suffix(".exe").unwrap_or(name) == program
        });
        if !there {
            no(format!("no {program}"));
        }
    }
    if crate::check::objects(std::slice::from_ref(listed)).count() > MAX_OBJECTS {
        no(format!("more than {MAX_OBJECTS} objects"));
    }
    refused
}

pub fn of_a_build(record: &Record, listed: &Listed) -> Vec<String> {
    let mut refused = of_a_list(listed);
    let list = &listed.list;
    let (build, platform) = listed.key();
    let name = platform.name();
    match record.lists.get(&(build, platform)) {
        Some(known) if known.hash == listed.hash => return refused,
        Some(_) => refused.push(format!("build {build} for {name} was published with another list: take a new number")),
        None => {}
    }
    if let Some(known) = record.lists.values().find(|known| known.hash == listed.hash) {
        refused.push(format!("this list was published as build {}", known.list.id.build));
    }
    if record.all_pointers().any(|pointer| pointer.withdrawn.contains(&build)) {
        refused.push(format!("build {build} was withdrawn: the same files come back as a new build"));
    }
    let other = record.lists.get(&(build, other(platform)));
    if other.is_some_and(|other| (other.list.id, &other.list.commit) != (list.id, &list.commit)) {
        refused.push(format!("build {build} was published for the other system from another commit or version"));
    }
    let earlier: Vec<&BuildList> = record.lists.values().map(|l| &l.list).filter(|l| l.platform == platform).collect();
    let folders: BTreeMap<String, u16> = earlier
        .iter()
        .flat_map(|l| l.files.iter().flat_map(|f| f.path.folders()).map(|folder| (folder.to_lowercase(), l.id.build)))
        .collect();
    for file in &list.files {
        if let Some(build) = folders.get(&file.path.key()) {
            refused.push(format!("{}: was a folder in build {build}, and never becomes a file", file.path));
        }
        let Some(part) = list.part(&file.part) else { continue };
        let before = earlier.iter().find_map(|l| {
            let other = l.files.iter().find(|f| f.path.key() == file.path.key() && f.part != file.part)?;
            Some((l.id.build, &other.part))
        });
        if let Some((build, from)) = before.filter(|_| !part.required && !part.default) {
            let (path, part) = (&file.path, &part.id);
            refused.push(format!("{path}: was of the part {from} in build {build}; {part} needs default: true"));
        }
    }
    for key in &record.settings.stolen_root_keys {
        if listed.roots.contains(key) {
            refused.push(format!("build {build} for {name} trusts the stolen root key {key}"));
        }
    }
    for key in &record.settings.root_keys {
        if !record.settings.stolen_root_keys.contains(key) && !listed.roots.contains(key) {
            refused.push(format!("build {build} for {name} does not trust the root key {key}"));
        }
    }
    refused
}

fn other(platform: Platform) -> Platform {
    match platform {
        Platform::WindowsX64 => Platform::LinuxX64,
        Platform::LinuxX64 => Platform::WindowsX64,
    }
}

pub fn withdrawn(record: &Record, channel: Channel, platform: Platform, id: BuildId) -> BTreeSet<u16> {
    let ever = withdrawn_ever(record);
    let mut numbers: BTreeSet<u16> =
        record.current(channel, platform).into_iter().flat_map(|pointer| pointer.withdrawn.iter().copied()).collect();
    for named in record.pointers_of(channel, platform) {
        let stolen = record
            .lists
            .get(&(named.id.build, platform))
            .is_some_and(|listed| listed.roots.iter().any(|key| record.settings.stolen_root_keys.contains(key)));
        if named.id > id || stolen || ever.contains(&named.id.build) {
            numbers.insert(named.id.build);
        }
    }
    numbers
}

pub fn withdrawn_ever(record: &Record) -> BTreeSet<u16> {
    record.all_pointers().flat_map(|pointer| pointer.withdrawn.iter().copied()).collect()
}

pub fn of_pointers(record: &Record, new: &[Pointer], lists: &[Listed], now: Time) -> Vec<String> {
    let mut refused = Vec::new();
    let Some((keys, file)) = record.key_lists.last() else { return vec!["there is no key list yet".into()] };
    if open(file, &record.settings.roots(), MAX_KEYS).is_err() {
        refused.push("the key list is signed with a stolen root key: sign a new one with the other first".into());
    }
    if now > keys.expires {
        refused.push(format!("the key list ended on {}: sign a new one first", keys.expires.day()));
    }
    let listed = |pointer: &Pointer| {
        let all = lists.iter().chain(record.lists.values());
        all.into_iter().find(|listed| listed.hash == pointer.list && listed.list.platform == pointer.platform)
    };
    let after: Vec<&Pointer> = new.iter().collect();
    let current = |channel: Channel, platform: Platform| {
        let mut new = after.iter().copied().filter(|p| (p.channel, p.platform) == (channel, platform));
        new.next().or_else(|| record.current(channel, platform))
    };
    let withdrawn_now: BTreeSet<u16> = new.iter().flat_map(|p| p.withdrawn.iter().copied()).collect();
    let never: BTreeSet<u16> = withdrawn_ever(record).union(&withdrawn_now).copied().collect();
    for (at, pointer) in new.iter().enumerate() {
        let (channel, platform, build) = (pointer.channel, pointer.platform, pointer.id.build);
        let of = format!("{} for {}", channel.name(), platform.name());
        let mut no = |why: String| refused.push(format!("{of}: {why}"));
        if new[..at].iter().any(|p| (p.channel, p.platform) == (channel, platform)) {
            no("two pointers at once".into());
        }
        match keys.channel(channel) {
            None => no("the key list has no key for this channel".into()),
            Some(of) if of.epoch != pointer.pair.epoch => no(format!("the epoch is {} in the key list", of.epoch)),
            Some(_) => {}
        }
        let last = record.current(channel, platform);
        if let Some(last) = last {
            if pointer.pair <= last.pair {
                no(format!("the counter {} is not above the last one", pointer.pair.counter));
            }
            if pointer.created < last.created {
                no(format!("made before the last one ({})", last.created));
            }
        }
        if pointer.created > now {
            no("made in the future".into());
        }
        if pointer.expires <= now || pointer.expires > pointer.created.plus_days(life(channel)) {
            no(format!("it ends on {}: it lives up to {} days", pointer.expires.day(), life(channel)));
        }
        if never.contains(&build) {
            no(format!("build {build} is withdrawn: the same files come back as a new build"));
        }
        let have: BTreeSet<u16> = pointer.withdrawn.iter().copied().collect();
        let missing: Vec<u16> = withdrawn(record, channel, platform, pointer.id).difference(&have).copied().collect();
        if !missing.is_empty() {
            no(format!("it names build {build}, so withdrawn has to name {missing:?}"));
        }
        match listed(pointer) {
            None => no(format!("the list of build {build} is not there")),
            Some(listed) => {
                let list = &listed.list;
                if (list.id, list.platform, listed.bytes.len() as u64) != (pointer.id, platform, pointer.list_size) {
                    no("its list is of another build or size".into());
                }
                if list.line != channel.line() {
                    no(format!("build {build} is of the line {}", list.line.name()));
                }
                of_a_build(record, listed).into_iter().for_each(&mut no);
            }
        }
        if channel == Channel::Release {
            let follows = current(Channel::Candidate, platform).is_some_and(|candidate| {
                (candidate.id.build, candidate.list) == (build, pointer.list)
                    || candidate.id.version > pointer.id.version
            });
            if !follows {
                no(format!("the candidate channel has to name build {build} too"));
            }
        }
        let both = current(channel, other(platform)).map(|pointer| pointer.id);
        if both != Some(pointer.id) {
            no("the two systems' pointers name different builds".into());
        }
        if let Some(setup) = pointer.setup {
            if channel == Channel::Dev {
                no("Setup is named in release and candidate pointers alone: the dev channel's key is CI's".into());
            }
            let before = new[..at].iter().chain(record.all_pointers()).filter(|p| p.id == pointer.id);
            if before.filter_map(|p| p.setup).any(|other| other != setup) {
                no(format!("build {build} has another Setup already: one build, one Setup"));
            }
        }
    }
    for (channel, platform) in crate::record::channels() {
        let Some(pointer) = current(channel, platform).filter(|pointer| never.contains(&pointer.id.build)) else {
            continue;
        };
        if !new.iter().any(|p| (p.channel, p.platform) == (channel, platform)) {
            let (channel, platform) = (channel.name(), platform.name());
            refused.push(format!("{channel} for {platform}: still names the withdrawn build {}", pointer.id.build));
        }
    }
    refused
}

pub fn setup_of(record: &Record, id: BuildId) -> Option<Setup> {
    record.all_pointers().filter(|p| p.id == id && p.channel != Channel::Dev).find_map(|p| p.setup)
}

pub fn of_keys(record: &Record, document: &[u8], now: Time) -> Vec<String> {
    let list = match KeyList::read(document) {
        Ok(list) => list,
        Err(why) => return vec![format!("the key list: {why}")],
    };
    let mut refused = Vec::new();
    let mut no = |why: String| refused.push(format!("the key list: {why}"));
    if let Some((last, _)) = record.key_lists.last() {
        if list.counter <= last.counter {
            no(format!("the counter {} is not above the last one", list.counter));
        }
        if list.created < last.created {
            no(format!("made before the last one ({})", last.created));
        }
    }
    if list.created > now || list.expires <= now {
        no("it is not valid today".into());
    }
    let roots = record.settings.roots();
    let mut seen: Vec<(Channel, &PublicKey)> = Vec::new();
    for channel in Channel::ALL {
        let Some(new) = list.channel(channel) else {
            no(format!("no key for {}", channel.name()));
            continue;
        };
        if new.keys.len() != entries(document, channel) {
            no(format!("{}: a key no launcher reads", channel.name()));
        }
        for key in &new.keys {
            if roots.contains(key) {
                no(format!("{}: a root key signs key lists alone", channel.name()));
            }
            let dev = |other: Channel| (other == Channel::Dev) != (channel == Channel::Dev);
            if let Some((other, _)) = seen.iter().find(|(other, known)| *known == key && dev(*other)) {
                no(format!("{} and {} have the same key", other.name(), channel.name()));
            }
        }
        seen.extend(new.keys.iter().map(|key| (channel, key)));
        let Some(last) = record.keys().and_then(|last| last.channel(channel)) else { continue };
        let gone = last.keys.iter().any(|key| !new.keys.contains(key));
        let epoch = last.epoch + u64::from(gone);
        if new.epoch != epoch {
            let why = if gone { "a key was replaced" } else { "no key was replaced" };
            no(format!("{}: {why}, so the epoch is {epoch}", channel.name()));
        }
    }
    refused
}

fn entries(document: &[u8], channel: Channel) -> usize {
    let object = json::read(document).unwrap_or_default();
    let Some(Value::Object(channels)) = object.get("channels") else { return 0 };
    let Some(Value::Object(of)) = channels.get(channel.name()) else { return 0 };
    let Some(Value::List(keys)) = of.get("keys") else { return 0 };
    keys.len()
}

pub fn channels_of(line: Line) -> &'static [Channel] {
    match line {
        Line::Stable => &[Channel::Release, Channel::Candidate],
        Line::Dev => &[Channel::Dev],
    }
}
