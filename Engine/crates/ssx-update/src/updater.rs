use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::time::Instant;

use ssx_files::newer::Syntax;
use url::Url;

use crate::disk::{Folder, Found, Patient, bytes, hash, look};
use crate::error::Error;
use crate::fetch::{Objects, Times, Transport, Watch, document, from_roots};
use crate::journal::{Before, Change, Keep};
use crate::judge::{self, Answer, Asked, Clock, Found as ChannelFound, Installed, Keys, News, Offer, PointerJudged};
use crate::keys::MAX_KEYS;
use crate::list::{BuildList, Data, Formats, MAX_LIST, Object, Part};
use crate::lock::Lock;
use crate::path::FilePath;
use crate::plan::{Builds, Plan, plan};
use crate::pointer::{Addresses, Base, MAX_POINTER};
use crate::record::{Install, Kept, State, of};
use crate::signed::PublicKey;
use crate::stage::{New, Supply};
use crate::swap::{LIST, Recovered, Work};
use crate::types::{BuildId, Channel, Hash, Line, Time, Version};

#[derive(Clone, Debug, Default)]
pub struct Trust {
    pub root_keys: Vec<PublicKey>,
    pub roots: Vec<Url>,
    pub keys: Option<Vec<u8>>,
    pub addresses: Addresses,
}

#[derive(Clone, Copy, Debug)]
pub struct Me {
    pub version: Version,
    pub build: Option<u16>,
    pub built: Time,
}

pub trait Host {
    fn data(&self, list: &BuildList) -> BTreeMap<Data, u64>;
    fn back_up(&self, list: &BuildList) -> Result<(), String>;
}

#[derive(Clone, Debug)]
pub struct Here {
    pub installed: Installed,
    pub list: Option<BuildList>,
    pub channel: Option<Channel>,
    pub install: Install,
    pub kept: Option<(PathBuf, Kept)>,
    pub keys: Option<Keys>,
    pub known: BTreeMap<Channel, News>,
    state: State,
}

#[derive(Debug)]
pub struct Checked {
    pub found: Option<ChannelFound>,
    pub channel: Option<Channel>,
    pub no_keys: bool,
    pub judged: Option<PointerJudged>,
    pub offer: Option<Offer>,
    pub date: bool,
    pub unwritten: Option<Error>,
    pub refused: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Target {
    pub list: BuildList,
    pub bytes: Vec<u8>,
    pub channel: Option<Channel>,
    pub bases: Vec<Base>,
}

pub type Unreadable = Vec<(Data, u64, Formats)>;

pub fn unreadable(list: &BuildList, data: &BTreeMap<Data, u64>) -> Unreadable {
    let formats = data.iter().filter_map(|(kind, here)| Some((*kind, *here, *list.data.get(kind)?)));
    formats.filter(|(_, here, reads)| !(reads.reads_from..=reads.reads_to).contains(here)).collect()
}

#[derive(Clone, Copy)]
pub struct Updater<'a> {
    pub folder: &'a Folder,
    pub disk: Patient<'a>,
    pub net: &'a dyn Transport,
    pub times: Times,
    pub trust: &'a Trust,
    pub me: Me,
    pub pc: Time,
}

impl Updater<'_> {
    pub fn work(&self) -> Work<'_> {
        Work { folder: self.folder, disk: self.disk }
    }

    fn clock(&self) -> Clock {
        Clock { pc: self.pc, built: self.me.built }
    }

    pub fn recover(&self, _: &Lock) -> Result<Recovered, Error> {
        self.work().recover()
    }

    pub fn here(&self) -> Result<Here, Error> {
        let folder = self.folder;
        if look(&folder.journal())? != Found::Nothing {
            return Err(Error::Unfinished("start the launcher again".into()));
        }
        let install = Install::load(&folder.install())?.here();
        if let Some(other) = install.as_ref().and_then(Install::platform).filter(|p| *p != folder.platform()) {
            return Err(Error::OtherSystem(other));
        }
        let list = self.stored_list()?;
        let hash = list.as_ref().map(|(_, bytes)| Hash::of(bytes));
        let list = list.map(|(list, _)| list);
        let id = match (&list, self.me.build) {
            (Some(list), _) => list.id,
            (None, Some(build)) => BuildId { version: self.me.version, build },
            (None, None) => return Err(Error::Local),
        };
        let state = State::load(&folder.state())?.here().unwrap_or_default();
        let keys = judge::keys(&self.trust.root_keys, self.clock(), &[], state.keys(), self.trust.keys.as_deref()).keys;
        let known = keys.iter().flat_map(|keys| {
            let stored = |channel| judge::pointer(self.asked(keys, channel), &[], state.pointer(channel)).news;
            Channel::ALL.into_iter().filter_map(move |channel| Some((channel, stored(channel)?)))
        });
        Ok(Here {
            installed: Installed { id, list: hash },
            channel: state.channel(&of(hash.as_ref(), &id)),
            install: install.unwrap_or_else(|| Install::new(folder.platform(), "portable")),
            kept: hash.and_then(|hash| self.work().kept(&hash)),
            known: known.collect(),
            list,
            keys,
            state,
        })
    }

    fn stored_list(&self) -> Result<Option<(BuildList, Vec<u8>)>, Error> {
        let path = self.folder.installed();
        let bytes = match bytes(&path, MAX_LIST as u64) {
            Err(e) if matches!(e.kind(), io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput) => return Ok(None),
            bytes => bytes?,
        };
        let Some(bytes) = bytes else { return Ok(None) };
        Syntax::Json.check(&bytes, 1).map_err(|newer| Error::Newer(format!("{}: {newer}", path.display())))?;
        let Ok(list) = BuildList::read(&bytes) else { return Ok(None) };
        if list.platform != self.folder.platform() {
            return Err(Error::OtherSystem(list.platform));
        }
        Ok(Some((list, bytes)))
    }

    fn asked<'k>(&self, keys: &'k Keys, channel: Channel) -> Asked<'k> {
        Asked { keys, channel, platform: self.folder.platform(), addresses: self.trust.addresses }
    }

    pub fn check(&self, channel: Option<Channel>) -> Result<Checked, Error> {
        let here = self.here()?;
        let (net, roots, within) = (self.net, &self.trust.roots, self.times.pointer);
        let wanted = channel.or(here.channel);
        let new = match Line::of(&here.installed.id.version) {
            Line::Dev => vec![Channel::Dev],
            Line::Stable => vec![Channel::Release, Channel::Candidate],
        };
        let asked = wanted.map_or(new, |channel| vec![channel]);
        let (keys, pointers) = std::thread::scope(|scope| {
            let pointers: Vec<_> = asked
                .iter()
                .map(|channel| {
                    let path = format!("v1/{}/{}.signed", channel.name(), self.folder.platform().name());
                    (*channel, scope.spawn(move || from_roots(net, roots, &path, MAX_POINTER, within)))
                })
                .collect();
            let keys = from_roots(net, roots, "v1/keys.signed", MAX_KEYS, within);
            let nothing = |_| vec![Answer::Failed("the request failed".into())];
            let pointers: Vec<_> = pointers.into_iter().map(|(c, t)| (c, t.join().unwrap_or_else(nothing))).collect();
            (keys, pointers)
        });
        let lock = Lock::take(self.folder);
        let here = self.here()?;
        let mut state = here.state.clone();
        let before = state.clone();
        let mut refused = Vec::new();
        let mut log = |what: &str, why: judge::Refusals| {
            refused.extend(why.into_iter().map(|(root, why)| format!("{what}, address {}: {why}", root + 1)));
        };
        let brought = self.trust.keys.as_deref();
        let judged = judge::keys(&self.trust.root_keys, self.clock(), &keys, state.keys(), brought);
        log("the key list", judged.refused);
        let mut date = judged.date;
        let mut answers = BTreeMap::new();
        if let Some(keys) = &judged.keys {
            state.set_keys(&keys.file);
            for (channel, fetched) in &pointers {
                let judged = judge::pointer(self.asked(keys, *channel), fetched, state.pointer(*channel));
                log(channel.name(), judged.refused.clone());
                date |= judged.date;
                if let Some(news) = &judged.news {
                    state.set_pointer(*channel, &news.file);
                }
                answers.insert(*channel, judged);
            }
        }
        let no_keys = judged.keys.is_none_or(|keys| keys.expired);
        let none = PointerJudged::default();
        let said = |channel| answers.get(&channel).filter(|_| !no_keys).unwrap_or(&none);
        let of_new = || judge::channel_of_new(here.installed, said(Channel::Release), said(Channel::Candidate));
        let found = wanted.is_none().then(of_new);
        let channel = wanted.or(match found {
            Some(ChannelFound::Channel(channel)) => Some(channel),
            _ => None,
        });
        if let (Some(channel), None) = (channel, here.channel)
            && found.is_some()
        {
            state.set_channel(Some((channel, &of(here.installed.list.as_ref(), &here.installed.id))));
        }
        let unwritten = match &lock {
            _ if state == before => None,
            Ok(_) => self.disk.run(|f| state.save(f, &self.folder.state())).err().map(Error::Disk),
            Err(_) => lock.err(),
        };
        let judged = channel.and_then(|channel| answers.remove(&channel));
        let news = judged.as_ref().and_then(|judged| judged.news.as_ref()).filter(|_| !no_keys);
        let offer = news.map(|news| judge::offer(here.installed, &news.pointer));
        Ok(Checked { found, channel, no_keys, judged, offer, date, unwritten, refused })
    }

    pub fn set_channel(&self, _: &Lock, channel: Channel) -> Result<(), Error> {
        let here = self.here()?;
        let mut state = here.state;
        state.set_channel(Some((channel, &of(here.installed.list.as_ref(), &here.installed.id))));
        Ok(self.disk.run(|f| state.save(f, &self.folder.state()))?)
    }

    pub fn pointed(&self, here: &Here, news: &News) -> Result<Target, Error> {
        let pointer = &news.pointer;
        if here.keys.as_ref().is_none_or(|keys| keys.expired) {
            return Err(Error::Unconfirmed);
        }
        if news.expired && here.channel != Some(pointer.channel) {
            return Err(Error::Old);
        }
        let of_kept = here.kept.iter().map(|(folder, _)| folder.join(LIST));
        let mut found = None;
        for place in [self.folder.installed()].into_iter().chain(of_kept) {
            if hash(&place)? == Some(pointer.list) {
                found = bytes(&place, MAX_LIST as u64)?;
            }
        }
        let bytes = match found {
            Some(bytes) => bytes,
            None => self.fetched_list(news)?,
        };
        let list = BuildList::read(&bytes)?;
        let refused = |why: &str| Err(Error::Refused(format!("the build list is not the pointer's: {why}")));
        if list.platform != pointer.platform || list.id != pointer.id {
            return refused("another build");
        }
        if list.line != pointer.channel.line() {
            return refused("another line");
        }
        Ok(Target { list, bytes, channel: Some(pointer.channel), bases: pointer.bases.clone() })
    }

    fn fetched_list(&self, news: &News) -> Result<Vec<u8>, Error> {
        let pointer = &news.pointer;
        let size = usize::try_from(pointer.list_size).unwrap_or(MAX_LIST).min(MAX_LIST);
        let mut tries = Vec::new();
        for base in &pointer.bases {
            let name = format!("{}.json", pointer.list);
            let Some(url) = base.object(pointer.id.build, &name) else { continue };
            let why = match document(self.net, &url, size, self.times.list) {
                Answer::File(bytes) if bytes.len() == size && Hash::of(&bytes) == pointer.list => return Ok(bytes),
                Answer::File(_) => "another file than the pointer's".into(),
                Answer::Missing => "no such file (404)".into(),
                Answer::Date(why) | Answer::Failed(why) => why,
            };
            tries.push(format!("{}: {why}", url.host_str().unwrap_or_default()));
        }
        Err(Error::Download { object: "the build list".into(), tries })
    }

    pub fn itself(&self, here: &Here) -> Result<Target, Error> {
        let stored = self.stored_list()?;
        let Some((list, bytes)) = stored else {
            return Err(Error::Refused("the folder has no list of its files".into()));
        };
        Ok(Target { list, bytes, channel: here.channel, bases: self.known_bases(here, here.channel) })
    }

    fn known_bases(&self, here: &Here, channel: Option<Channel>) -> Vec<Base> {
        let known = channel.into_iter().chain(Channel::ALL).find_map(|channel| here.known.get(&channel));
        known.map(|news| news.pointer.bases.clone()).unwrap_or_default()
    }

    pub fn back(&self, here: &Here) -> Result<Target, Error> {
        let Some((folder, kept)) = &here.kept else {
            return Err(Error::Refused("there is no build to go back to".into()));
        };
        let bytes = bytes(&folder.join(LIST), MAX_LIST as u64)?.filter(|bytes| Hash::of(bytes) == kept.list);
        let bytes = bytes.ok_or_else(|| Error::Changed("the kept build's list".into()))?;
        let list = BuildList::read(&bytes)?;
        Ok(Target { list, bytes, channel: kept.channel, bases: self.known_bases(here, kept.channel) })
    }

    pub fn withdrawn(here: &Here, build: &BuildId) -> bool {
        here.known.values().any(|news| news.pointer.withdrawn.contains(&build.build))
    }

    pub fn wants(&self, here: &Here, list: &BuildList, part: &Part) -> bool {
        let flat = |path: &FilePath| {
            let name = path.as_str().strip_prefix("app/").unwrap_or_default();
            let flat = FilePath::parse_flat(name, self.folder.platform());
            flat.is_some_and(|flat| matches!(look(&self.folder.at(&flat)), Ok(Found::File(_))))
        };
        part.required
            || here.install.part(&part.id).unwrap_or_else(|| {
                part.default || here.list.is_none() && list.files.iter().any(|f| f.part == part.id && flat(&f.path))
            })
    }

    pub fn lacks(&self, here: &Here) -> Result<Vec<FilePath>, Error> {
        let Some(list) = &here.list else { return Ok(Vec::new()) };
        let mut lacks = Vec::new();
        for file in &list.files {
            let wanted = list.part(&file.part).is_some_and(|part| self.wants(here, list, part));
            if wanted && look(&self.folder.at(&file.path))? != Found::File(file.size) {
                lacks.push(file.path.clone());
            }
        }
        Ok(lacks)
    }

    pub fn discard(&self, _: &Lock) -> Result<(), Error> {
        Ok(self.disk.remove_tree(&self.folder.stage())?)
    }

    pub fn plan(&self, here: &Here, target: &Target) -> Result<Plan, Error> {
        self.plan_with(here, target, None)
    }

    pub fn plan_from(&self, here: &Here, target: &Target, other: &Folder) -> Result<Plan, Error> {
        if other.platform() != self.folder.platform() {
            return Err(Error::OtherSystem(other.platform()));
        }
        self.plan_with(here, target, Some(other))
    }

    fn plan_with(&self, here: &Here, target: &Target, other: Option<&Folder>) -> Result<Plan, Error> {
        let kept = match &here.kept {
            Some((folder, record)) => {
                let list = bytes(&folder.join(LIST), MAX_LIST as u64)?.filter(|bytes| Hash::of(bytes) == record.list);
                list.and_then(|list| BuildList::read(&list).ok()).map(|list| (list, folder))
            }
            None => None,
        };
        plan(Builds {
            folder: self.folder,
            new: &target.list,
            old: here.list.as_ref(),
            kept: kept.as_ref().map(|(list, folder)| (list, folder.as_path())),
            other,
            wanted: &|part| self.wants(here, &target.list, part),
        })
    }

    pub fn prepare(
        &self,
        _: &Lock,
        here: &Here,
        target: &Target,
        plan: &Plan,
        watch: &dyn Progress,
    ) -> Result<Change, Error> {
        let folder = self.folder;
        let state = self.here()?;
        if state.installed != here.installed {
            return Err(Error::Changed("the installed build".into()));
        }
        let state = state.state;
        self.disk.run(|f| state.save(f, &folder.state()))?;
        let mut install = here.install.clone();
        if here.list.is_none() {
            let parts = target.list.parts.iter().filter(|part| !part.required);
            install.set_parts(&parts.map(|part| (part.id.clone(), self.wants(here, &target.list, part))).collect());
        }
        self.disk.run(|f| install.save(f, &folder.install()))?;
        let free = ssx_files::free_space(&folder.update()).map_err(io::Error::from)?;
        let need = plan.space(folder);
        if free < need {
            return Err(Error::Space { need, free });
        }
        let whose = state.whose().map(|(channel, of)| (channel, of.to_owned()));
        let before = Before {
            list: here.installed.list,
            channel: whose.as_ref().map(|(channel, _)| *channel),
            of: whose.map(|(_, of)| of),
        };
        let comes = plan.objects().into_iter().map(|object| (object.hash, object.size)).collect();
        let supply = Supplying { updater: self, target, watch, comes: RefCell::new(comes), here: RefCell::default() };
        let new = New { list: &target.list, bytes: &target.bytes, channel: target.channel };
        self.work().stage(plan, new, before, &supply)
    }

    pub fn staged_list(&self, change: &Change) -> Result<BuildList, Error> {
        let bytes = bytes(&self.folder.stage().join(LIST), MAX_LIST as u64)?;
        let bytes = bytes.filter(|bytes| Hash::of(bytes) == change.after.list);
        Ok(BuildList::read(&bytes.ok_or_else(|| Error::Changed("the new build's list".into()))?)?)
    }

    pub fn back_up(&self, change: &Change, host: &dyn Host) -> Result<(), Error> {
        let list = self.staged_list(change)?;
        if change.keep == Keep::Repair {
            return Ok(());
        }
        host.back_up(&list).map_err(Error::BackUp)
    }

    pub fn perform(&self, _: &Lock, change: &Change) -> Result<Option<String>, Error> {
        self.work().perform(change)
    }

    pub fn set_parts(&self, _: &Lock, here: &mut Here, parts: &BTreeMap<String, bool>) -> Result<(), Error> {
        here.install.set_parts(parts);
        Ok(self.disk.run(|f| here.install.save(f, &self.folder.install()))?)
    }
}

pub trait Progress: Watch {
    fn written(&self, bytes: u64);
    fn download(&self, bytes: u64);
}

struct Supplying<'a> {
    updater: &'a Updater<'a>,
    target: &'a Target,
    watch: &'a dyn Progress,
    comes: RefCell<BTreeMap<Hash, u64>>,
    here: RefCell<BTreeMap<Hash, PathBuf>>,
}

struct Watching<'a>(&'a dyn Progress);

impl Watch for Watching<'_> {
    fn stopped(&self) -> bool {
        self.0.stopped()
    }

    fn received(&self, bytes: u64) {
        self.0.received(bytes);
    }

    fn lost(&self, bytes: u64) {
        self.0.lost(bytes);
    }
}

impl Supply for Supplying<'_> {
    fn object(&self, object: &Object) -> Result<PathBuf, Error> {
        if let Some(here) = self.here.borrow().get(&object.hash) {
            return Ok(here.clone());
        }
        let Updater { folder, disk, net, times, .. } = *self.updater;
        let here = Objects {
            net,
            bases: &self.target.bases,
            build: self.target.list.id.build,
            folder: &folder.objects(),
            disk,
            watch: &Watching(self.watch),
            pace: times.pace,
            clock: &Instant::now,
        }
        .fetch(object)?;
        self.here.borrow_mut().insert(object.hash, here.clone());
        Ok(here)
    }

    fn stopped(&self) -> bool {
        self.watch.stopped()
    }

    fn written(&self, bytes: u64) {
        self.watch.written(bytes);
    }

    fn instead(&self, patch: &Object, whole: &Object) {
        let mut comes = self.comes.borrow_mut();
        if comes.remove(&patch.hash).is_some() {
            let objects = self.updater.folder.objects();
            let of = |name: String| match look(&objects.join(name)) {
                Ok(Found::File(size)) => size.min(patch.size),
                _ => 0,
            };
            self.watch.lost(of(patch.name()).max(of(format!("{}.part", patch.name()))));
        }
        self.here.borrow_mut().remove(&patch.hash);
        comes.insert(whole.hash, whole.size);
        self.watch.download(comes.values().sum());
    }
}

#[cfg(test)]
mod tests;
