use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Context as _, Result, bail, ensure};
use ssx_update::json::{self, Value};
use ssx_update::pointer::{Pointer, Setup};
use ssx_update::types::{BuildId, Channel, Platform, Time};

use crate::make::object;
use crate::record::{Listed, Record, channels, list_name};
use crate::{ADDRESSES, duties};

pub const KEYS: &str = "keys.json";

pub fn pointer_document(channel: Channel, platform: Platform) -> String {
    format!("{}-{}.json", channel.name(), platform.name())
}

#[derive(Clone, Debug, Default)]
pub struct Saying {
    pub label: Option<String>,
    pub notes: Option<String>,
    pub page: Option<String>,
    pub setup: Option<Setup>,
}

#[derive(Clone, Debug, Default)]
pub struct Drafts {
    pub pointers: Vec<(Pointer, Vec<u8>)>,
    pub lists: Vec<Listed>,
    pub keys: Option<Vec<u8>>,
}

impl Drafts {
    pub fn pointers(
        record: &Record,
        channel: Channel,
        lists: &[Listed],
        withdraw: bool,
        saying: &Saying,
        now: Time,
    ) -> Result<Self> {
        ensure!(lists.iter().map(|l| l.list.platform).eq(Platform::ALL), "not one list for each of the two systems");
        let id = lists[0].list.id;
        ensure!(lists.iter().all(|listed| listed.list.id == id), "the two lists are of different builds");
        let never = duties::withdrawn_ever(record).contains(&id.build);
        ensure!(!never, "build {} is withdrawn: the same files come back as a new build", id.build);
        ensure!(
            saying.setup.is_none() || channel != Channel::Dev,
            "Setup is named in release and candidate pointers alone: the dev channel's key is CI's"
        );
        let mut drafts = Self::default();
        let mut all: BTreeSet<u16> = BTreeSet::new();
        for listed in lists {
            all.extend(duties::withdrawn(record, channel, listed.list.platform, id));
        }
        for of in std::iter::once(channel).chain(followers(record, channel, id, &all)) {
            for listed in lists {
                let platform = listed.list.platform;
                let mut withdrawn = duties::withdrawn(record, of, platform, id);
                let known = record.current(of, platform).map_or(&[][..], |pointer| &pointer.withdrawn);
                let new: Vec<&u16> = withdrawn.iter().filter(|build| !known.contains(build)).collect();
                if !withdraw && !new.is_empty() {
                    let of = of.name();
                    bail!("{of} goes back to build {}: that withdraws {new:?} (say so with --withdraw)", id.build);
                }
                withdrawn
                    .extend(record.pointers_of(of, platform).map(|p| p.id.build).filter(|build| all.contains(build)));
                let setup = saying.setup.or_else(|| duties::setup_of(record, id));
                let setup = setup.filter(|_| of != Channel::Dev && platform == Platform::WindowsX64);
                let saying = if of == channel { saying } else { &Saying::default() };
                drafts.pointers.push(draft(record, of, listed, &withdrawn, &Saying { setup, ..saying.clone() }, now)?);
            }
        }
        drafts.lists = lists.iter().filter(|listed| !record.lists.contains_key(&listed.key())).cloned().collect();
        drafts.judged(record, lists, now)
    }

    pub fn renewed(record: &Record, channel: Channel, now: Time) -> Result<Self> {
        let mut drafts = Self::default();
        for platform in Platform::ALL {
            let last = record.current(channel, platform);
            let last = last.with_context(|| format!("{} has no pointer yet", channel.name()))?;
            let listed = &record.lists[&(last.id.build, platform)];
            let withdrawn = duties::withdrawn(record, channel, platform, last.id);
            let saying = Saying {
                label: Some(last.label.clone()),
                notes: last.notes.clone(),
                page: last.page.as_ref().map(ToString::to_string),
                setup: last.setup,
            };
            drafts.pointers.push(draft(record, channel, listed, &withdrawn, &saying, now)?);
        }
        drafts.judged(record, &[], now)
    }

    pub fn keys(record: &Record, keys: &[(Channel, Vec<String>)], now: Time) -> Result<Self> {
        let last = record.keys();
        let mut named = json::Object::new();
        for (channel, texts) in keys {
            let before = last.and_then(|last| last.channel(*channel));
            let read = |text: &String| {
                ssx_update::signed::PublicKey::parse(text).with_context(|| format!("{text}: no public key of minisign"))
            };
            let new = texts.iter().map(read).collect::<Result<Vec<_>>>()?;
            let gone = before.is_some_and(|before| before.keys.iter().any(|key| !new.contains(key)));
            let epoch = before.map_or(1, |before| before.epoch + u64::from(gone));
            let texts = texts.iter().map(|text| text.as_str().into()).collect();
            named.insert(
                channel.name().into(),
                Value::Object(object([("epoch", epoch.into()), ("keys", Value::List(texts))])),
            );
        }
        let document = object([
            ("format", Value::Number(1)),
            ("type", "keys".into()),
            ("product", "project-avalanche".into()),
            ("counter", last.map_or(1, |last| last.counter + 1).into()),
            ("created", now.to_string().into()),
            ("expires", now.plus_days(duties::KEYS_LIFE).to_string().into()),
            ("channels", Value::Object(named)),
        ]);
        let document = json::write(&document);
        let refused = duties::of_keys(record, &document, now);
        ensure!(refused.is_empty(), "{}", refused.join("\n"));
        Ok(Self { keys: Some(document), ..Self::default() })
    }

    fn judged(self, record: &Record, lists: &[Listed], now: Time) -> Result<Self> {
        let pointers: Vec<Pointer> = self.pointers.iter().map(|(pointer, _)| pointer.clone()).collect();
        let refused = duties::of_pointers(record, &pointers, lists, now);
        ensure!(refused.is_empty(), "{}", refused.join("\n"));
        Ok(self)
    }

    pub fn write(&self, folder: &Path) -> Result<Vec<String>> {
        std::fs::create_dir(folder).with_context(|| format!("{}: not a new folder", folder.display()))?;
        let keys = self.keys.iter().map(|document| (KEYS.to_owned(), document));
        let pointers = self.pointers.iter().map(|(p, document)| (pointer_document(p.channel, p.platform), document));
        let mut names = Vec::new();
        for (name, document) in keys.chain(pointers) {
            std::fs::write(folder.join(&name), document).with_context(|| name.clone())?;
            names.push(name);
        }
        if !self.lists.is_empty() {
            std::fs::create_dir(folder.join("lists"))?;
        }
        for listed in &self.lists {
            let name = list_name(listed.key());
            std::fs::write(folder.join("lists").join(&name), &listed.bytes).context(name)?;
        }
        Ok(names)
    }
}

fn followers(record: &Record, channel: Channel, id: BuildId, withdrawn: &BTreeSet<u16>) -> Vec<Channel> {
    let line = duties::channels_of(channel.line());
    let follows = |of: &Channel| {
        channels().filter(|(c, _)| c == of).any(|(of, platform)| match record.current(of, platform) {
            Some(now) if withdrawn.contains(&now.id.build) => true,
            Some(now) => of == Channel::Candidate && now.id.version <= id.version && now.id != id,
            None => of == Channel::Candidate,
        })
    };
    line.iter().copied().filter(|of| *of != channel && follows(of)).collect()
}

fn draft(
    record: &Record,
    channel: Channel,
    listed: &Listed,
    withdrawn: &BTreeSet<u16>,
    saying: &Saying,
    now: Time,
) -> Result<(Pointer, Vec<u8>)> {
    let (list, platform) = (&listed.list, listed.list.platform);
    let keys = record.keys().context("there is no key list yet")?;
    let keys = keys.channel(channel).with_context(|| format!("the key list has no key for {}", channel.name()))?;
    let named =
        object([("sha256", listed.hash.to_string().into()), ("size", Value::Number(listed.bytes.len() as u64))]);
    let mut document = object([
        ("format", Value::Number(1)),
        ("type", "pointer".into()),
        ("product", "project-avalanche".into()),
        ("platform", platform.name().into()),
        ("channel", channel.name().into()),
        ("epoch", keys.epoch.into()),
        ("counter", record.next_counter(channel, platform, keys.epoch).into()),
        ("created", now.to_string().into()),
        ("expires", now.plus_days(duties::life(channel)).to_string().into()),
        ("version", list.id.version.to_string().into()),
        ("build", Value::Number(list.id.build.into())),
        ("list", Value::Object(named)),
        ("withdrawn", Value::List(withdrawn.iter().map(|n| Value::Number((*n).into())).collect())),
        ("bases", Value::List(record.settings.bases.iter().map(|base| base.as_str().into()).collect())),
    ]);
    if let Some(setup) = saying.setup {
        let named = [("sha256", setup.sha256.to_string().into()), ("size", Value::Number(setup.size))];
        document.insert("setup".into(), Value::Object(object(named)));
    }
    for (name, said) in [("label", &saying.label), ("notes", &saying.notes), ("page", &saying.page)] {
        if let Some(said) = said {
            let shown = match name {
                "notes" => ssx_core::text::shown_lines(said, usize::MAX).to_string(),
                _ => ssx_core::text::shown_max(said, usize::MAX).to_string(),
            };
            ensure!(shown == *said, "{name}: a character the launcher does not show as it is: {shown}");
            document.insert(name.into(), said.as_str().into());
        }
    }
    let document = json::write(&document);
    Ok((Pointer::read(&document, ADDRESSES)?, document))
}
