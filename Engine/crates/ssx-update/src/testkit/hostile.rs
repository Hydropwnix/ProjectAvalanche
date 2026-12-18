use super::disk::{Scratch, Unsynced};
use super::docs;
use super::patches::{self, Raw, header};
use super::publisher::{Publisher, ROOTS, STORE};
use super::site::Serve;
use super::tree::{Build, picture, quick};
use super::{Key, NOW, sign_as};
use crate::disk::Folder;
use crate::error::Error;
use crate::fetch::{Times, Transport, Watch};
use crate::json::{self, LARGEST, Object, Value};
use crate::list::MAX_LIST;
use crate::lock::Lock;
use crate::pointer::MAX_POINTER;
use crate::signed::MAX_BLOCK;
use crate::types::{Channel, Hash, Platform, Time};
use crate::updater::{Me, Progress, Updater};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    Installed,
    NoNews,
    NotInstalled,
}

#[derive(Clone, Copy)]
pub struct Case {
    pub name: &'static str,
    pub then: Then,
    set: fn(&Scene),
}

pub struct Scene {
    pub publisher: Publisher,
    pub folder: Folder,
    pub old: Build,
    pub new: Build,
    _scratch: Scratch,
}

const RELEASE: Channel = Channel::Release;

impl Scene {
    pub fn new(publisher: Publisher) -> Self {
        let script = |n: u16| format!("#!/bin/sh\n# {n}\n[ \"$1\" = --self-check ]\n").into_bytes();
        let build = |version: &str, n: u16| {
            let (launcher, game) = (script(n), script(n + 1000));
            let mut data: Vec<u8> = (0..6250u32).flat_map(|i| Hash::of(&i.to_le_bytes()).0).collect();
            data.iter_mut().step_by(9973).for_each(|byte| *byte ^= n as u8);
            let files = [
                ("project-avalanche", &launcher[..], "core"),
                ("app/game", &game, "core"),
                ("app/data.bin", &data, "core"),
            ];
            Build::new(version, n, &files)
        };
        let scratch = Scratch::new("hostile");
        let folder = Folder::new(scratch.path(), Platform::LinuxX64);
        let old = build("0.5.0", 217);
        let new = build("0.5.1", 221).patched_from(&old);
        old.install(&folder, RELEASE);
        Self { publisher, folder, old, new, _scratch: scratch }
    }

    fn pointer(&self, serve: Serve) {
        for root in ROOTS {
            self.publisher.site.put(self.publisher.path(root, RELEASE), serve.clone());
        }
    }

    fn pointer_file(&self, file: Vec<u8>) {
        self.pointer(Serve::File(file));
    }

    fn changed(&self, change: impl FnOnce(&mut Object)) -> Vec<u8> {
        let mut pointer = docs::pointer(&self.publisher.pointer_to(RELEASE, &self.new));
        change(&mut pointer);
        self.publisher.keys[&RELEASE].sign(&json::write(&pointer))
    }

    fn spoiled(&self, spoil: impl FnOnce(&mut Vec<u8>)) {
        let mut file = self.changed(|_| {});
        spoil(&mut file);
        self.pointer_file(file);
    }

    fn objects(&self, list: bool, serve: impl Fn(Vec<u8>) -> Serve) {
        let folder = format!("{STORE}/build-221");
        if list {
            self.publisher.site.put(format!("{folder}/{}.json", self.new.hash()), serve(self.new.bytes.clone()));
            return;
        }
        for (name, object) in &self.new.objects {
            self.publisher.site.put(format!("{folder}/{name}"), serve(object.clone()));
        }
    }

    fn list(&self, change: impl FnOnce(&mut Object)) {
        let mut list = json::read(&self.new.bytes).expect("a list");
        change(&mut list);
        self.list_file(json::write(&list));
    }

    fn list_file(&self, bytes: Vec<u8>) {
        let of = docs::PointerOf { list: bytes.clone(), ..self.publisher.pointer_to(RELEASE, &self.new) };
        self.publisher.site.put(format!("{STORE}/build-221/{}.json", Hash::of(&bytes)), Serve::File(bytes));
        self.publisher.point(&of);
    }

    fn patch(&self, make: impl Fn(&[u8], &[u8]) -> Vec<u8>) {
        let new = self.new.clone().with_patches(&self.old, |path, old, new| match path {
            "app/data.bin" => make(old, new),
            _ => patches::made(old, new),
        });
        assert!(new.objects.len() > 3, "the patch is there");
        self.publisher.publish(RELEASE, &new, &[]);
    }

    fn raw(&self, change: impl Fn(&mut Raw)) {
        self.patch(|old, new| {
            let mut raw = patches::raw(old, new);
            change(&mut raw);
            raw.patch()
        });
    }

    fn patches(&self, serve: impl Fn(Vec<u8>) -> Serve) {
        for (name, object) in self.new.objects.iter().filter(|(name, _)| name.ends_with(".bsdiff")) {
            self.publisher.site.put(format!("{STORE}/build-221/{name}"), serve(object.clone()));
        }
    }

    fn path(&self, path: &str) {
        self.list(|list| entry(list, 1, |file| drop(file.insert("path".into(), path.into()))));
    }
}

fn entry(list: &mut Object, n: usize, change: impl FnOnce(&mut Object)) {
    if let Some(Value::List(files)) = list.get_mut("files")
        && let Some(Value::Object(file)) = files.get_mut(n)
    {
        change(file);
    }
}

fn other_bytes(mut bytes: Vec<u8>) -> Vec<u8> {
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0x20;
    bytes
}

macro_rules! cases {
    ($($then:ident $name:literal $set:expr;)*) => { vec![$(Case { name: $name, then: Then::$then, set: $set }),*] };
}

pub fn cases() -> Vec<Case> {
    cases! {
        Installed "nothing hostile" |_| {};

        NoNews "an old pointer replayed" |s| {
            let old = s.publisher.signed(&docs::PointerOf { counter: 1, ..s.publisher.pointer_to(RELEASE, &s.new) });
            s.pointer_file(old);
        };
        NoNews "a pointer signed with an unknown key" |s| {
            let file = Key::new().sign(&json::write(&docs::pointer(&s.publisher.pointer_to(RELEASE, &s.new))));
            s.pointer_file(file);
        };
        NoNews "a pointer signed with another channel's key" |s| {
            let pointer = docs::pointer(&s.publisher.pointer_to(RELEASE, &s.new));
            s.pointer_file(s.publisher.keys[&Channel::Dev].sign(&json::write(&pointer)));
        };
        NoNews "another channel's genuine pointer" |s| {
            s.pointer_file(s.publisher.signed(&s.publisher.pointer_to(Channel::Candidate, &s.new)));
        };
        NoNews "another channel named, this channel's key" |s| {
            s.pointer_file(s.changed(|p| drop(p.insert("channel".into(), "dev".into()))));
        };
        NoNews "another system's pointer" |s| {
            s.pointer_file(s.changed(|p| drop(p.insert("platform".into(), "windows-x64".into()))));
        };
        NoNews "another product's pointer" |s| {
            s.pointer_file(s.changed(|p| drop(p.insert("product".into(), "project-other".into()))));
        };
        NoNews "a key list in the pointer's place" |s| s.pointer_file(s.publisher.key_list(9, 1, NOW));
        NoNews "an epoch the key list does not have" |s| {
            s.pointer_file(s.changed(|p| drop(p.insert("epoch".into(), Value::Number(2)))));
        };
        Installed "a counter that jumps to the largest number" |s| {
            s.pointer_file(s.changed(|p| drop(p.insert("counter".into(), Value::Number(LARGEST)))));
        };
        NoNews "a counter beyond the largest number" |s| {
            s.pointer_file(s.changed(|p| drop(p.insert("counter".into(), Value::Number(LARGEST + 1)))));
        };
        NoNews "a pointer from the year 2099" |s| {
            let created = NOW.plus_days(26_000);
            s.pointer_file(s.publisher.signed(&docs::PointerOf { created, ..s.publisher.pointer_to(RELEASE, &s.new) }));
        };
        NoNews "a pointer that lives for ten years" |s| {
            s.pointer_file(s.publisher.signed(&docs::PointerOf { days: 3650, ..s.publisher.pointer_to(RELEASE, &s.new) }));
        };
        Installed "a pointer whose time is over" |s| {
            let created = NOW.plus_days(-200);
            s.pointer_file(s.publisher.signed(&docs::PointerOf { created, ..s.publisher.pointer_to(RELEASE, &s.new) }));
        };
        NoNews "a pointer that withdraws its own build" |s| {
            s.pointer_file(s.changed(|p| drop(p.insert("withdrawn".into(), Value::List(vec![Value::Number(221)])))));
        };
        NoNews "a base without https" |s| {
            s.pointer_file(s.changed(|p| {
                p.insert("bases".into(), Value::List(vec!["http://files.example.org/{build}/".into()]));
            }));
        };
        NoNews "a base with a user and another host" |s| {
            s.pointer_file(s.changed(|p| {
                p.insert("bases".into(), Value::List(vec!["https://files.test@other.example.org/{build}/".into()]));
            }));
        };
        NoNews "a base whose host is the build's number" |s| {
            s.pointer_file(s.changed(|p| {
                p.insert("bases".into(), Value::List(vec!["https://{build}.example.org/".into()]));
            }));
        };
        NoNews "a format of the future" |s| {
            s.pointer_file(s.changed(|p| drop(p.insert("format".into(), Value::Number(2)))));
        };
        NoNews "a missing member" |s| s.pointer_file(s.changed(|p| drop(p.remove("expires"))));
        Installed "members nobody knows yet" |s| {
            s.pointer_file(s.changed(|p| drop(p.insert("later".into(), Value::List(vec![Value::Number(7)])))));
        };

        NoNews "a pointer changed after it was signed" |s| s.spoiled(|f| {
            let at = f.len() - 20;
            f[at] ^= 1;
        });
        NoNews "a pointer cut in the middle" |s| s.spoiled(|f| f.truncate(f.len() / 2));
        NoNews "a pointer cut by one byte" |s| s.spoiled(|f| f.truncate(f.len() - 1));
        NoNews "a pointer with a byte more" |s| s.spoiled(|f| f.push(b'\n'));
        NoNews "an empty file" |s| s.spoiled(Vec::clear);
        NoNews "a web page instead of the pointer" |s| {
            s.pointer_file(b"<!doctype html><title>Sign in to this network</title>\n\n\n\n".to_vec());
        };
        NoNews "minisign's older kind of signature" |s| {
            let pointer = docs::pointer(&s.publisher.pointer_to(RELEASE, &s.new));
            s.pointer_file(sign_as(&s.publisher.keys[&RELEASE], b"Ed", &json::write(&pointer)));
        };
        NoNews "a signature block without an end" |s| s.pointer_file([&b"untrusted comment: "[..], &[b'x'; 8000]].concat());
        NoNews "a member twice" |s| {
            let document = json::write(&docs::pointer(&s.publisher.pointer_to(RELEASE, &s.new)));
            let twice = String::from_utf8(document).expect("text").replacen('{', "{\"counter\":1,", 1);
            s.pointer_file(s.publisher.keys[&RELEASE].sign(twice.as_bytes()));
        };
        NoNews "ten thousand brackets" |s| {
            s.pointer_file(s.publisher.keys[&RELEASE].sign("[".repeat(10_000).as_bytes()));
        };

        NoNews "a pointer larger than any" |s| s.pointer_file(vec![b' '; MAX_POINTER + MAX_BLOCK + 1]);
        NoNews "a pointer without an end" |s| s.pointer(Serve::Endless);
        NoNews "a pointer that comes a byte at a time" |s| s.pointer(Serve::Trickle);
        NoNews "a server that says nothing" |s| s.pointer(Serve::Silent);
        NoNews "a server in trouble" |s| s.pointer(Serve::Status(500));
        NoNews "a pointer shorter than the server says" |s| {
            let file = s.changed(|_| {});
            let cut = file.len() - 1;
            s.pointer(Serve::Cut(file, cut));
        };
        NoNews "a redirect to an address without https" |s| {
            s.pointer(Serve::Redirect("http://files.example.org/release.signed".into()));
        };
        NoNews "a redirect to a file of this PC" |s| s.pointer(Serve::Redirect("file:///etc/passwd".into()));
        NoNews "a redirect in a circle" |s| {
            s.pointer(Serve::Redirect(s.publisher.url(&s.publisher.path(ROOTS[0], RELEASE))));
        };
        Installed "a redirect to the same file elsewhere" |s| {
            s.publisher.site.put("elsewhere.test/pointer", Serve::File(s.changed(|_| {})));
            s.pointer(Serve::Redirect(s.publisher.url("elsewhere.test/pointer")));
        };

        Installed "the first root blocked" |s| s.publisher.site.block(ROOTS[0], true);
        Installed "the second root blocked" |s| s.publisher.site.block(ROOTS[1], true);
        NoNews "both roots blocked" |s| ROOTS.iter().for_each(|root| s.publisher.site.block(root, true));
        Installed "the first root lies" |s| {
            let thief = Key::new().sign(&json::write(&docs::pointer(&s.publisher.pointer_to(RELEASE, &s.new))));
            s.publisher.site.put(s.publisher.path(ROOTS[0], RELEASE), Serve::File(thief));
        };
        Installed "the first root says nothing" |s| {
            s.publisher.site.put(s.publisher.path(ROOTS[0], RELEASE), Serve::Silent);
            s.publisher.site.put(format!("{}/v1/keys.signed", ROOTS[0]), Serve::Silent);
        };

        NoNews "a thief's key list and his pointer" |s| {
            let thief = Publisher::new();
            for root in ROOTS {
                s.publisher.site.put(format!("{root}/v1/keys.signed"), Serve::File(thief.key_list(LARGEST, 1, NOW)));
            }
            s.pointer_file(thief.signed(&s.publisher.pointer_to(RELEASE, &s.new)));
        };
        NoNews "an expired key list with a higher counter" |s| {
            for root in ROOTS {
                let file = s.publisher.key_list(9, 1, NOW.plus_days(-431));
                s.publisher.site.put(format!("{root}/v1/keys.signed"), Serve::File(file));
            }
        };
        Installed "a key list of the future, the known one still good" |s| {
            for root in ROOTS {
                let file = s.publisher.key_list(9, 1, NOW.plus_days(26_000));
                s.publisher.site.put(format!("{root}/v1/keys.signed"), Serve::File(file));
            }
        };

        NotInstalled "the build list gone" |s| s.objects(true, |_| Serve::Status(404));
        NotInstalled "another build list of the same size" |s| s.objects(true, |b| Serve::File(other_bytes(b)));
        NotInstalled "a build list without an end" |s| s.objects(true, |_| Serve::Endless);
        NotInstalled "a build list that says nothing" |s| s.objects(true, |_| Serve::Silent);
        NoNews "a build list larger than any" |s| {
            s.pointer_file(s.changed(|p| {
                let list = [("sha256", Hash::of(b"").to_string().into()), ("size", Value::Number(MAX_LIST as u64 + 1))];
                p.insert("list".into(), Value::Object(list.map(|(n, v)| (n.to_owned(), v)).into_iter().collect()));
            }));
        };
        NotInstalled "the list of another build" |s| {
            s.list(|l| drop(l.insert("build".into(), Value::Number(222))));
        };
        NoNews "this build's list under a later number" |s| s.list_file(s.old.bytes.clone());
        NotInstalled "a dev build's list in the release channel" |s| {
            s.list(|l| drop(l.insert("line".into(), "dev".into())));
        };
        NotInstalled "another system's list" |s| s.list(|l| drop(l.insert("platform".into(), "windows-x64".into())));
        NotInstalled "a path out of the folder" |s| s.path("app/../../.bashrc");
        NotInstalled "a path beside app" |s| s.path("autostart/game");
        NotInstalled "a path from the root" |s| s.path("/app/game");
        NotInstalled "a path with a drive letter" |s| s.path("C:/app/game");
        NotInstalled "a path with a drive letter inside" |s| s.path("app/C:game");
        NotInstalled "a path with backslashes" |s| s.path("app\\..\\game");
        NotInstalled "a device's name" |s| s.path("app/nul.txt");
        NotInstalled "a name that ends with a dot" |s| s.path("app/game.");
        NotInstalled "another stream of a file" |s| s.path("app/game:hidden");
        NotInstalled "two names that differ by case" |s| s.path("app/DATA.BIN");
        NotInstalled "a folder that is also a file" |s| s.path("app/data.bin/game");
        NotInstalled "the launcher under another name" |s| {
            s.list(|l| entry(l, 0, |file| drop(file.insert("path".into(), "app/project-avalanche".into()))));
        };
        NotInstalled "a file of 2 GiB" |s| {
            s.list(|l| entry(l, 2, |file| drop(file.insert("size".into(), Value::Number(2 << 30)))));
        };

        NotInstalled "objects with other bytes" |s| s.objects(false, |b| Serve::File(other_bytes(b)));
        NotInstalled "objects cut short" |s| s.objects(false, |b| {
            let half = b.len() / 2;
            Serve::Cut(b, half)
        });
        NotInstalled "objects without an end" |s| s.objects(false, |_| Serve::Endless);
        NotInstalled "objects that come a byte at a time" |s| s.objects(false, |_| Serve::Trickle);
        NotInstalled "objects gone" |s| s.objects(false, |_| Serve::Status(404));
        NotInstalled "objects behind an encoding" |s| s.objects(false, Serve::Gzip);
        NotInstalled "the storage blocked" |s| s.publisher.site.block(STORE, true);
        Installed "the first storage lies, the second is good" |s| {
            s.publisher.site.put("other.test/221/nothing", Serve::Status(404));
            for (name, object) in &s.new.objects {
                s.publisher.site.put(format!("other.test/221/{name}"), Serve::File(other_bytes(object.clone())));
            }
            let mut of = s.publisher.pointer_to(RELEASE, &s.new);
            of.bases.insert(0, s.publisher.url("other.test/{build}/"));
            s.publisher.point(&of);
        };
        Installed "patches gone" |s| s.patches(|_| Serve::Status(404));
        Installed "patches with other bytes" |s| s.patches(|b| Serve::File(other_bytes(b)));
        Installed "patches cut short" |s| s.patches(|b| {
            let half = b.len() / 2;
            Serve::Cut(b, half)
        });
        Installed "patches that come a byte at a time" |s| s.patches(|_| Serve::Trickle);
        Installed "patches without an end" |s| s.patches(|_| Serve::Endless);
        Installed "a patch that is no patch" |s| s.patch(|_, _| b"#!/bin/sh\nrm -rf /\n".repeat(4));
        Installed "a patch with a negative length of its steps" |s| {
            s.patch(|_, new| header([-40, 40, new.len() as i64]));
        };
        Installed "a patch with a negative length of its differences" |s| {
            s.patch(|_, new| header([40, -40, new.len() as i64]));
        };
        Installed "a patch for a file of negative size" |s| s.patch(|_, _| header([0, 0, i64::MIN + 1]));
        Installed "a patch whose lengths overflow" |s| {
            s.patch(|_, new| header([i64::MAX, i64::MAX, new.len() as i64]));
        };
        Installed "a patch that promises a larger file" |s| s.raw(|raw| raw.size = i64::MAX);
        Installed "a patch with a step of negative length" |s| s.raw(|raw| raw.steps.insert(0, [-1, 1, 0]));
        Installed "a patch with a step of negative new bytes" |s| s.raw(|raw| raw.steps.insert(0, [1, -1, 0]));
        Installed "a patch whose steps overflow" |s| s.raw(|raw| raw.steps = vec![[i64::MAX, i64::MAX, 0]]);
        Installed "a patch that writes more than the file has" |s| {
            s.raw(|raw| {
                raw.steps.push([0, 1 << 30, 0]);
                raw.steps.insert(0, [0, 1, 0]);
            });
        };
        Installed "a patch that jumps before the old file" |s| s.raw(|raw| raw.steps.insert(0, [0, 0, -1]));
        Installed "a patch that jumps behind the old file" |s| s.raw(|raw| raw.steps.insert(0, [0, 0, 200_001]));
        Installed "a patch that jumps as far as a number goes" |s| {
            s.raw(|raw| drop(raw.steps.splice(0..0, [[0, 0, i64::MAX], [0, 0, i64::MAX]])));
        };
        Installed "a patch that reads behind the old file's end" |s| {
            s.raw(|raw| raw.steps.insert(0, [0, 0, 100_000]));
        };
        Installed "a patch of a million steps that bring nothing" |s| {
            s.raw(|raw| drop(raw.steps.splice(0..0, std::iter::repeat_n([0, 0, 0], 1_000_000))));
        };
        Installed "a patch whose steps end too early" |s| s.raw(|raw| raw.steps[0][0] -= 1);
        Installed "a patch whose differences end too early" |s| {
            s.raw(|raw| raw.differences.truncate(raw.differences.len() / 2));
        };
        Installed "a patch cut off in its last block" |s| s.patch(|old, new| {
            let mut patch = patches::raw(&old[..100], new);
            patch.news.clear();
            patch.patch()
        });
        Installed "a patch without bzip2 in it" |s| s.patch(|_, new| {
            [header([64, 64, new.len() as i64]), vec![0x55; 200]].concat()
        });
        Installed "a patch that makes another file" |s| s.patch(|old, new| {
            let mut other = new.to_vec();
            other[4711] ^= 1;
            patches::made(old, &other)
        });
        Installed "a patch larger than the list says" |s| {
            s.patches(|b| Serve::File([&b[..], &[0; 4096]].concat()));
        };

        NotInstalled "an object that unpacks to something else" |s| {
            s.list(|l| {
                let whole = |l: &mut Object, n| {
                    let mut whole = None;
                    entry(l, n, |file| whole = file.get("whole").cloned());
                    whole
                };
                if let Some(other) = whole(l, 1) {
                    entry(l, 2, |file| drop(file.insert("whole".into(), other)));
                }
            });
        };
    }
}

struct Waits;

impl Watch for Waits {
    fn stopped(&self) -> bool {
        false
    }

    fn received(&self, _: u64) {}

    fn lost(&self, _: u64) {}
}

impl Progress for Waits {
    fn written(&self, _: u64) {}

    fn download(&self, _: u64) {}
}

impl Case {
    pub fn run(&self, scene: &Scene, net: &dyn Transport, times: Times) -> (Then, String) {
        let Scene { publisher, folder, old, new, .. } = scene;
        let trust = publisher.trust();
        let me = Me { version: old.list.id.version, build: Some(217), built: Time(0) };
        let updater = Updater { folder, disk: quick(&Unsynced), net, times, trust: &trust, me, pc: NOW };
        publisher.publish(RELEASE, old, &[]);
        publisher.publish(RELEASE, old, &[]);
        let first = updater.check(None).expect("a check");
        assert!(first.refused.is_empty(), "{:?}", first.refused);
        let before = picture(folder);
        publisher.publish(RELEASE, new, &[]);
        (self.set)(scene);
        let installed = std::cell::Cell::new(None);
        let update = || -> Result<Option<String>, Error> {
            let checked = updater.check(None)?;
            let news = checked.judged.as_ref().and_then(|judged| judged.news.clone());
            let (Some(news), Some(crate::judge::Offer::Update)) = (news, checked.offer) else {
                return Ok(Some(format!("{:?} {:?}", checked.offer, checked.refused)));
            };
            let here = updater.here()?;
            let target = updater.pointed(&here, &news)?;
            let lock = Lock::take(folder)?;
            let plan = updater.plan(&here, &target)?;
            let change = updater.prepare(&lock, &here, &target, &plan, &Waits)?;
            updater.perform(&lock, &change)?;
            installed.set(Some(Hash::of(&target.bytes)));
            Ok(None)
        };
        let (then, why) = match update() {
            Ok(None) => (Then::Installed, "build 221 is installed".to_owned()),
            Ok(Some(why)) => (Then::NoNews, why),
            Err(why) => (Then::NotInstalled, why.to_string()),
        };
        let here = updater.here().expect("a folder that reads");
        let (is, list) = installed.get().map_or((old, old.hash()), |list| (new, list));
        assert_eq!((here.installed.list, here.channel), (Some(list), Some(RELEASE)), "{}", self.name);
        let whole = is.plan_from(folder, Some(is), &|_| true).expect("a plan");
        assert!(whole.nothing(), "{}: {whole:?}", self.name);
        let mut after = picture(folder);
        after.remove("install.json");
        if then != Then::Installed {
            assert_eq!(after, before, "{}", self.name);
        }
        assert_eq!(after.len(), before.len(), "{}: nothing beside the build", self.name);
        (then, why)
    }
}
