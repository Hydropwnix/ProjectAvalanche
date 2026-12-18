use std::path::Path;

use ssx_update::judge::{Installed, Offer, offer};
use ssx_update::pointer::Pointer;
use ssx_update::types::{Channel, Platform, Time};

use crate::attest::Attested;
use crate::documents::{KEYS, pointer_document};
use crate::record::{Listed, Record};
use crate::sign::Signing;

#[derive(Clone, Debug)]
pub struct KeyFiles {
    pub release: String,
    pub root: String,
}

impl Default for KeyFiles {
    fn default() -> Self {
        Self { release: "~/.minisign/avalanche-release.key".into(), root: "avalanche-root-a.key".into() }
    }
}

pub fn signing(
    record: &Record,
    signing: &Signing,
    attested: Option<&Attested>,
    keys: &KeyFiles,
    now: Time,
) -> (String, bool) {
    let mut out: Vec<String> = Vec::new();
    let mut against = signing.refused(record, now);
    let mut say = |line: &str| out.push(line.to_owned());
    if let Some(document) = &signing.keys {
        say(&format!("{KEYS}: which keys may sign which channel"));
        key_list(record, document, &mut say);
    }
    for (pointer, _) in &signing.pointers {
        let (channel, platform) = (pointer.channel, pointer.platform);
        say(&format!("{}: {}, {}", pointer_document(channel, platform), of(channel), system(platform)));
        say(&format!("  version {}, build {}", pointer.id.version, pointer.id.build));
        say(&format!("  players read: {}", ssx_core::text::shown_max(&pointer.label, 100)));
        meaning(record, pointer, &mut say);
        if !pointer.withdrawn.is_empty() {
            let numbers: Vec<String> = pointer.withdrawn.iter().map(ToString::to_string).collect();
            say(&format!("  withdrawn builds: {}", numbers.join(", ")));
        }
        match pointer.setup {
            Some(setup) => say(&format!(
                "  Setup: {} bytes, SHA-256 {}: the one-time question of this build runs these bytes alone",
                setup.size, setup.sha256
            )),
            None if platform == Platform::WindowsX64 => {
                say("  no Setup: the one-time question of this build fetches none")
            }
            None => {}
        }
        for (name, text) in [("notes", pointer.notes.as_deref()), ("page", pointer.page.as_ref().map(|p| p.as_str()))] {
            if let Some(text) = text {
                say(&format!("  {name}: {}", ssx_core::text::shown_max(text, 8192)));
            }
        }
        let (epoch, counter) = (pointer.pair.epoch, pointer.pair.counter);
        say(&format!(
            "  from {} to {}, epoch {epoch}, counter {counter}",
            pointer.created.day(),
            pointer.expires.day()
        ));
        let key = (pointer.id.build, platform);
        match (record.lists.get(&key), signing.lists.iter().find(|listed| listed.key() == key)) {
            (Some(listed), _) if listed.hash == pointer.list => {
                say(&format!("  commit {}", listed.list.commit.as_deref().unwrap_or("unknown")));
                say("  the same files as when this build was published before");
            }
            (_, Some(listed)) => against.extend(files(listed, attested, &mut say)),
            _ => against.push(format!("{}: its build list is not there", pointer_document(channel, platform))),
        }
    }
    if !against.is_empty() {
        say("");
        say("DO NOT SIGN. Against it:");
        against.iter().for_each(|why| say(&format!("  - {why}")));
        return (out.join("\n"), false);
    }
    say("");
    say("Nothing stands against it. To sign, run:");
    for name in signing.names() {
        let key = if name == KEYS { &keys.root } else { &keys.release };
        say(&format!("  minisign -S -s {} -m {}", quoted(key), quoted(&shown(&signing.folder, &name))));
    }
    (out.join("\n"), true)
}

fn shown(folder: &Path, name: &str) -> String {
    folder.join(name).display().to_string()
}

fn quoted(word: &str) -> String {
    let plain = |text: &str| text.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+".contains(c));
    let (home, rest) = word.strip_prefix("~/").map_or(("", word), |rest| ("~/", rest));
    if plain(rest) { word.to_owned() } else { format!("{home}'{}'", rest.replace('\'', r"'\''")) }
}

fn of(channel: Channel) -> &'static str {
    match channel {
        Channel::Release => "what every player gets (release)",
        Channel::Candidate => "what testers get (candidate)",
        Channel::Dev => "what players of the dev channel get (dev)",
    }
}

fn system(platform: Platform) -> &'static str {
    match platform {
        Platform::WindowsX64 => "Windows",
        Platform::LinuxX64 => "Linux",
    }
}

fn meaning(record: &Record, pointer: &Pointer, say: &mut impl FnMut(&str)) {
    let Some(last) = record.current(pointer.channel, pointer.platform) else {
        return say("  the first one of this channel");
    };
    let before = format!("version {}, build {}", last.id.version, last.id.build);
    say(&match offer(Installed { id: last.id, list: Some(last.list) }, pointer) {
        Offer::Nothing => format!("  the same build as before ({before}): players get nothing new"),
        Offer::Complete => format!("  the same build as before ({before}), with other files"),
        Offer::Update => format!("  players with {before} are offered this update"),
        Offer::GoBack => format!("  GOES BACK: players with {before} are told that it was withdrawn"),
        Offer::Newer => format!("  players with {before} stay on it"),
    });
}

fn files(listed: &Listed, attested: Option<&Attested>, say: &mut impl FnMut(&str)) -> Vec<String> {
    say(&format!("  commit {}", listed.list.commit.as_deref().unwrap_or("unknown")));
    let (count, platform) = (listed.list.files.len(), listed.list.platform.name());
    let Some(attested) = attested else {
        return vec![format!("{platform}: the files were not compared with GitHub's attestation (--attested)")];
    };
    let differs = attested.differs(listed);
    if differs.is_empty() {
        say(&format!("  {count} files, every one exactly as GitHub's machines attested it for this commit"));
    } else {
        say(&format!("  {count} files, and {} differences from the build GitHub's machines attested", differs.len()));
    }
    differs.into_iter().map(|why| format!("{platform}: {why}")).collect()
}

fn key_list(record: &Record, document: &[u8], say: &mut impl FnMut(&str)) {
    let (Ok(list), Ok(object)) = (ssx_update::keys::KeyList::read(document), ssx_update::json::read(document)) else {
        return say("  it does not read");
    };
    say(&format!("  from {} to {}, counter {}", list.created.day(), list.expires.day(), list.counter));
    for channel in Channel::ALL {
        let Some(new) = list.channel(channel) else { continue };
        let before = record.keys().and_then(|last| last.channel(channel));
        let change = match before {
            None => "new",
            Some(before) if before.epoch != new.epoch => "REPLACED",
            Some(before) if before.keys != new.keys => "changed",
            Some(_) => "as before",
        };
        say(&format!("  {} (epoch {}, {change}):", channel.name(), new.epoch));
        for key in texts(&object, channel) {
            say(&format!("    {key}"));
        }
    }
}

fn texts(object: &ssx_update::json::Object, channel: Channel) -> Vec<String> {
    use ssx_update::json::Value::{List, Object, Text};
    let Some(Object(channels)) = object.get("channels") else { return Vec::new() };
    let Some(Object(of)) = channels.get(channel.name()) else { return Vec::new() };
    let Some(List(keys)) = of.get("keys") else { return Vec::new() };
    keys.iter().filter_map(|key| if let Text(key) = key { Some(key.clone()) } else { None }).collect()
}
