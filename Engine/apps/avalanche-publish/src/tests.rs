use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ssx_update::json::{self, Value};
use ssx_update::testkit::disk::Scratch;
use ssx_update::testkit::{Key, NOW};
use ssx_update::types::{BuildId, Channel, Hash, Platform, Time, Version};

use crate::check::{Depth, Olds};
use crate::documents::{Drafts, Saying};
use crate::make::Making;
use crate::record::{Listed, Record, RootKeys};
use crate::sign::Signing;
use crate::{check, documents, package};

pub struct World {
    pub scratch: Scratch,
    pub root: [Key; 2],
    pub stable: Key,
    pub dev: Key,
    pub now: Time,
}

type Keys = [(Channel, Vec<String>); 3];

pub const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
pub const SOURCE: &str = "https://github.com/example/game";

fn program(platform: Platform, text: &str) -> Vec<u8> {
    let mut bytes = vec![0; 256];
    match platform {
        Platform::LinuxX64 => {
            bytes[..6].copy_from_slice(b"\x7fELF\x02\x01");
            bytes[18] = 62;
        }
        Platform::WindowsX64 => {
            bytes[..2].copy_from_slice(b"MZ");
            bytes[0x3c] = 0x80;
            bytes[0x80..0x86].copy_from_slice(b"PE\0\0\x64\x86");
        }
    }
    bytes.extend_from_slice(text.as_bytes());
    bytes
}

impl World {
    pub fn new() -> Self {
        let world = Self {
            scratch: Scratch::new("publisher"),
            root: [Key::new(), Key::new()],
            stable: Key::new(),
            dev: Key::new(),
            now: NOW,
        };
        std::fs::create_dir(world.path("record")).unwrap();
        world.settings(&[]);
        let keys = Drafts::keys(&world.record(), &world.keys(), world.now).unwrap();
        world.sign_and_take(&keys, &world.root[0]).unwrap();
        world
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.scratch.path().join(name)
    }

    pub fn settings(&self, stolen: &[String]) {
        let roots = self.root.each_ref().map(Key::public_text);
        let text = serde_json::json!({
            "format": 1, "root_keys": roots, "stolen_root_keys": stolen, "source": SOURCE,
            "bases": ["https://example.org/build-{build}/"],
        });
        std::fs::write(self.path("record/publisher.json"), text.to_string()).unwrap();
    }

    pub fn keys(&self) -> Keys {
        let (stable, dev) = (self.stable.public_text(), self.dev.public_text());
        [(Channel::Release, vec![stable.clone()]), (Channel::Candidate, vec![stable]), (Channel::Dev, vec![dev])]
    }

    pub fn record(&self) -> Record {
        Record::read_as(&self.path("record"), &self.root_keys()).unwrap()
    }

    pub fn root_keys(&self) -> RootKeys {
        RootKeys::Pair(self.root.each_ref().map(Key::public_text))
    }

    pub fn package(&self, platform: Platform, n: u16, more: &[(&str, &[u8])]) -> PathBuf {
        let folder = self.path(&format!("package-{n}-{}", platform.name()));
        let ending = if platform == Platform::WindowsX64 { ".exe" } else { "" };
        let write = |name: &str, bytes: &[u8]| {
            let path = folder.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            ssx_update::testkit::tree::write(&path, bytes, true);
        };
        for name in ["avalanche-game", "avalanche-movie", "avalanche-server", "ssx-assets", "ssx-map-check"]
            .into_iter()
            .chain(["ssx-script-check", "ssx-shader-check"])
        {
            let same: Vec<u8> = (0..2000u32).flat_map(|i| Hash::of(format!("{name}{i}").as_bytes()).0).collect();
            let mut bytes = program(platform, &format!("{name} {n}"));
            bytes.extend(same);
            write(&format!("{name}{ending}"), &bytes);
        }
        write(platform.launcher(), &program(platform, &format!("launcher {n}")));
        write("README.txt", b"read me");
        write("THIRD_PARTY_NOTICES-server.txt", b"the server's licences");
        write("fonts/OFL.txt", b"a licence");
        write("recomplauncher.json", b"{}");
        for (name, bytes) in more {
            write(name, bytes);
        }
        folder
    }

    pub fn storage(&self, n: u16) -> PathBuf {
        self.path(&format!("storage-{n}"))
    }

    pub fn build(&self, version: &str, n: u16, bases: &[u16]) -> PathBuf {
        self.build_with(version, n, bases, &[], 4).unwrap()
    }

    pub fn build_with(
        &self,
        version: &str,
        n: u16,
        bases: &[u16],
        more: &[(&str, &[u8])],
        jobs: usize,
    ) -> anyhow::Result<PathBuf> {
        let record = self.record();
        let out = self.storage(n);
        let packages = Platform::ALL.map(|p| (p, package::read(&self.package(p, n, more), p).unwrap())).to_vec();
        let lists: Vec<&Listed> = record.lists.values().collect();
        let objects: Vec<PathBuf> = bases.iter().map(|n| self.storage(*n)).collect();
        let making = Making {
            id: BuildId { version: Version::parse(version).unwrap(), build: n },
            commit: COMMIT.into(),
            created: NOW,
            packages,
            roots: record.settings.root_keys.to_vec(),
            bases: lists.iter().copied().filter(|l| bases.contains(&l.list.id.build)).collect(),
            objects: &objects,
            out: &out,
            memory: 1 << 30,
            jobs,
            say: &|_| (),
        };
        making.make()?;
        let olds = Olds { lists: &lists, folders: &objects };
        check::storage(&out, olds, Depth::Whole, 1 << 30, jobs)?;
        Ok(out)
    }

    pub fn lists(&self, n: u16) -> Vec<Listed> {
        let lists: Vec<Listed> = self.record().lists.values().cloned().collect();
        let lists: Vec<&Listed> = lists.iter().collect();
        check::storage(&self.storage(n), Olds { lists: &lists, folders: &[] }, Depth::Hashes, 1 << 30, 4).unwrap().lists
    }

    pub fn sign_and_take(&self, drafts: &Drafts, root: &Key) -> anyhow::Result<Vec<String>> {
        let folder = self.sign(drafts, root);
        let taken = Signing::read(&folder).and_then(|signing| signing.take(&self.record(), self.now));
        std::fs::remove_dir_all(folder).unwrap();
        taken
    }

    pub fn sign(&self, drafts: &Drafts, root: &Key) -> PathBuf {
        let folder = self.path("to-sign");
        for name in drafts.write(&folder).unwrap() {
            let document = std::fs::read(folder.join(&name)).unwrap();
            let key = match name.split('-').next() {
                Some("dev") => &self.dev,
                Some(documents::KEYS) => root,
                _ => &self.stable,
            };
            let mut file = key.sign(&document);
            file.truncate(file.len() - document.len());
            std::fs::write(folder.join(format!("{name}.minisig")), file).unwrap();
        }
        folder
    }

    pub fn publish(&self, channel: Channel, n: u16) {
        self.point(channel, n, false).unwrap();
    }

    pub fn point(&self, channel: Channel, n: u16, withdraw: bool) -> anyhow::Result<Vec<String>> {
        let drafts = self.drafts(channel, n, withdraw)?;
        self.sign_and_take(&drafts, &self.root[0])
    }

    pub fn drafts(&self, channel: Channel, n: u16, withdraw: bool) -> anyhow::Result<Drafts> {
        Drafts::pointers(&self.record(), channel, &self.lists(n), withdraw, &Saying::default(), self.now)
    }

    pub fn now_at(&self, channel: Channel) -> (u16, Vec<u16>) {
        let record = self.record();
        let of = Platform::ALL.map(|platform| {
            let pointer = record.current(channel, platform).unwrap();
            (pointer.id.build, pointer.withdrawn.clone())
        });
        assert_eq!(of[0], of[1]);
        of[0].clone()
    }

    pub fn change_list(&self, n: u16, change: impl Fn(&mut json::Object)) {
        for listed in self.lists(n) {
            let mut object = json::read(&listed.bytes).unwrap();
            change(&mut object);
            let bytes = json::write(&object);
            std::fs::remove_file(self.storage(n).join(format!("{}.json", listed.hash))).unwrap();
            std::fs::write(self.storage(n).join(format!("{}.json", Hash::of(&bytes))), bytes).unwrap();
        }
    }
}

fn names(folder: &Path) -> BTreeSet<String> {
    std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect()
}

fn refused<T>(of: anyhow::Result<T>, why: &str) {
    let said = format!("{:#}", of.err().expect("a refusal"));
    assert!(said.contains(why), "{said}");
}

mod builds;
mod channels;
mod signing;
