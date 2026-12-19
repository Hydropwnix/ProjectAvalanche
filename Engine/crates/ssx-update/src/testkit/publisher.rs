use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use url::Url;

use super::docs::{self, PointerOf};
use super::site::{Serve, Site};
use super::tree::Build;
use super::{Key, NOW};
use crate::json;
use crate::pointer::Addresses;
use crate::types::{Channel, Platform, Time};
use crate::updater::Trust;

pub const ROOTS: [&str; 2] = ["one.test", "two.test"];
pub const STORE: &str = "files.test";

pub struct Publisher {
    pub site: Site,
    pub root: [Key; 2],
    pub keys: BTreeMap<Channel, Key>,
    pub platform: Platform,
    pub now: Time,
    address: Box<dyn Fn(&str) -> String>,
    counter: Cell<u64>,
    lists: RefCell<u64>,
}

impl Publisher {
    pub fn new() -> Self {
        Self::at(Site::default(), |host| format!("https://{host}"))
    }

    pub fn at(site: Site, address: impl Fn(&str) -> String + 'static) -> Self {
        let publisher = Self {
            site,
            root: [Key::new(), Key::new()],
            keys: Channel::ALL.into_iter().map(|channel| (channel, Key::new())).collect(),
            platform: Platform::LinuxX64,
            now: NOW,
            address: Box::new(address),
            counter: Cell::new(0),
            lists: RefCell::new(0),
        };
        publisher.publish_keys(1, NOW);
        publisher
    }

    pub fn url(&self, at: &str) -> String {
        let (host, path) = at.split_once('/').expect("a host and a path");
        format!("{}/{path}", (self.address)(host))
    }

    pub fn trust(&self) -> Trust {
        Trust {
            root_keys: self.root.iter().map(Key::public).collect(),
            roots: ROOTS.iter().map(|root| Url::parse(&(self.address)(root)).expect("an address")).collect(),
            keys: None,
            addresses: Addresses::HttpsOrThisPc,
        }
    }

    pub fn publish_keys(&self, epoch: u64, created: Time) {
        let counter = self.lists.replace_with(|n| *n + 1) + 1;
        let file = self.key_list(counter, epoch, created);
        for root in ROOTS {
            self.site.put(format!("{root}/v1/keys.signed"), Serve::File(file.clone()));
        }
    }

    pub fn key_list(&self, counter: u64, epoch: u64, created: Time) -> Vec<u8> {
        let channels: Vec<(Channel, u64, [&Key; 1])> = self.keys.iter().map(|(c, key)| (*c, epoch, [key])).collect();
        let channels: Vec<_> = channels.iter().map(|(c, epoch, keys)| (*c, *epoch, &keys[..])).collect();
        self.root[0].sign(&json::write(&docs::keys(counter, created, &channels)))
    }

    pub fn pointer_to(&self, channel: Channel, build: &Build) -> PointerOf {
        self.counter.set(self.counter.get() + 1);
        PointerOf {
            platform: self.platform,
            channel,
            counter: self.counter.get(),
            created: self.now,
            version: build.list.id.version.to_string(),
            build: build.list.id.build,
            list: build.bytes.clone(),
            bases: vec![format!("{}/build-{{build}}/", (self.address)(STORE))],
            ..PointerOf::default()
        }
    }

    pub fn signed(&self, of: &PointerOf) -> Vec<u8> {
        self.keys[&of.channel].sign(&json::write(&docs::pointer(of)))
    }

    pub fn path(&self, root: &str, channel: Channel) -> String {
        format!("{root}/v1/{}/{}.signed", channel.name(), self.platform.name())
    }

    pub fn point(&self, of: &PointerOf) {
        for root in ROOTS {
            self.site.put(self.path(root, of.channel), Serve::File(self.signed(of)));
        }
    }

    pub fn store(&self, build: &Build) {
        let folder = format!("{STORE}/build-{}", build.list.id.build);
        self.site.put(format!("{folder}/{}.json", build.hash()), Serve::File(build.bytes.clone()));
        for (name, object) in &build.objects {
            self.site.put(format!("{folder}/{name}"), Serve::File(object.clone()));
        }
    }

    pub fn publish(&self, channel: Channel, build: &Build, withdrawn: &[u16]) {
        self.store(build);
        self.point(&PointerOf { withdrawn: withdrawn.to_vec(), ..self.pointer_to(channel, build) });
    }
}

impl Default for Publisher {
    fn default() -> Self {
        Self::new()
    }
}
