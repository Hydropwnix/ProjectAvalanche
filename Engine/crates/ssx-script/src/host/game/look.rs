use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use ssx_content::ContentId;
use ssx_content::shader::look::Look;

use crate::host::events::Callback;
use crate::host::world::World;

#[derive(Clone, Debug, PartialEq)]
pub struct SlotLook {
    pub package: String,
    pub look: Look,
    pub hook: Option<(String, Arc<str>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadOrder {
    pub request: u64,
    pub package: String,
    pub texture: ContentId,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LookSync {
    pub looks: BTreeMap<u32, Arc<SlotLook>>,
    pub reads: Vec<ReadOrder>,
}

#[derive(Clone, Debug, Default)]
pub struct LookOrders {
    pub wanted: Option<Arc<LookSync>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReadDone {
    pub request: u64,
    pub package: String,
    pub result: Result<Pixels, String>,
}

#[derive(Clone, Debug, Default)]
pub struct LookFrame {
    pub reads: Vec<ReadDone>,
    pub refused: Vec<(String, String)>,
}

// PORT(choice): a package sets or clears looks at most 8 times a second (a look changes the slot's materials and
// specializes their pipelines again; a hook animates with `input.time`, not with calls); `image.fromTexture` starts at
// most 4 reads a second with at most 2 under way per package, hands over at most 32 MiB of pixels a second (two
// 2 048 × 2 048 images), and reads a texture's largest level within 2 048 a side, the side `image.new` takes (the
// pixels fit a package's image of their size). The console had no scripts.
pub const SETS_PER_SECOND: usize = 8;
pub const READS_PER_SECOND: usize = 4;
pub const READS_UNDER_WAY: usize = 2;
pub const READ_BYTES_PER_SECOND: u64 = 32 << 20;
pub const MAX_READ_SIDE: u32 = super::view::MAX_PIXELS_SIDE;
const _: () = assert!(MAX_READ_SIDE <= ssx_content::shader::look::MAX_MASK_SIDE);
const SECOND: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(crate) struct LookState {
    pub(crate) shaders: BTreeMap<String, BTreeMap<String, Result<Arc<str>, String>>>,
    pub(crate) shaders_changed: u64,
    looks: BTreeMap<u32, Arc<SlotLook>>,
    set_at: BTreeMap<String, VecDeque<Duration>>,
    pending: BTreeMap<u64, (ReadOrder, Callback)>,
    next_request: u64,
    sync: Arc<LookSync>,
    dirty: bool,
    read_at: BTreeMap<String, VecDeque<Duration>>,
    read_bytes: BTreeMap<String, VecDeque<(Duration, u64)>>,
    in_session: bool,
}

fn trim<T>(log: &mut VecDeque<T>, now: Duration, at: impl Fn(&T) -> Duration) {
    while log.front().is_some_and(|e| now.saturating_sub(at(e)) >= SECOND) {
        log.pop_front();
    }
}

impl LookState {
    pub(crate) fn started(&mut self, package: &str, shaders: BTreeMap<String, Result<Arc<str>, String>>) {
        let changed = if shaders.is_empty() {
            self.shaders.remove(package).is_some()
        } else {
            self.shaders.insert(package.to_string(), shaders);
            true
        };
        self.shaders_changed += u64::from(changed);
    }

    pub(crate) fn look(&self, slot: u32) -> Option<&Arc<SlotLook>> {
        self.looks.get(&slot)
    }

    pub(crate) fn put(&mut self, slot: u32, look: Option<Arc<SlotLook>>) {
        match look {
            Some(l) => _ = self.looks.insert(slot, l),
            None => _ = self.looks.remove(&slot),
        }
        self.dirty = true;
    }

    fn sync(&mut self) -> Arc<LookSync> {
        if std::mem::take(&mut self.dirty) {
            let reads = self.pending.values().map(|(o, _)| o.clone()).collect();
            self.sync = Arc::new(LookSync { looks: self.looks.clone(), reads });
        }
        self.sync.clone()
    }

    pub(crate) fn take_set(&mut self, package: &str, now: Duration) -> Result<(), String> {
        let log = self.set_at.entry(package.to_string()).or_default();
        trim(log, now, |t| *t);
        if log.len() >= SETS_PER_SECOND {
            return Err(format!("at most {SETS_PER_SECOND} looks set or cleared a second"));
        }
        log.push_back(now);
        Ok(())
    }

    pub(crate) fn read_allowed(&mut self, package: &str, now: Duration) -> Result<(), String> {
        if self.pending.values().filter(|(o, _)| o.package == package).count() >= READS_UNDER_WAY {
            return Err(format!("{READS_UNDER_WAY} reads are under way"));
        }
        let log = self.read_at.entry(package.to_string()).or_default();
        trim(log, now, |t| *t);
        if log.len() >= READS_PER_SECOND {
            return Err(format!("at most {READS_PER_SECOND} reads a second"));
        }
        let bytes = self.read_bytes.entry(package.to_string()).or_default();
        trim(bytes, now, |(t, _)| *t);
        if bytes.iter().map(|(_, b)| b).sum::<u64>() >= READ_BYTES_PER_SECOND {
            return Err(format!("at most {} MiB of pixels a second", READ_BYTES_PER_SECOND >> 20));
        }
        Ok(())
    }

    pub(crate) fn start_read(&mut self, package: &str, texture: ContentId, callback: Callback, now: Duration) {
        self.next_request += 1;
        let order = ReadOrder { request: self.next_request, package: package.to_string(), texture };
        self.pending.insert(self.next_request, (order, callback));
        self.read_at.entry(package.to_string()).or_default().push_back(now);
        self.dirty = true;
    }

    fn finish_read(&mut self, done: &ReadDone) -> Option<Callback> {
        match self.pending.get(&done.request) {
            Some((o, _)) if o.package == done.package => {}
            _ => return None,
        }
        self.dirty = true;
        self.pending.remove(&done.request).map(|(_, callback)| callback)
    }
}

pub(crate) fn package_stopped(w: &mut World, name: &str) {
    let l = &mut w.game.look;
    if l.shaders.remove(name).is_some() {
        l.shaders_changed += 1;
    }
    l.set_at.remove(name);
    l.read_at.remove(name);
    l.read_bytes.remove(name);
    l.pending.retain(|_, (o, _)| o.package != name);
    l.looks.retain(|_, s| s.package != name);
    l.dirty = true;
}

impl crate::host::ScriptHost {
    pub(crate) fn look_tick(&self, now: Duration) {
        use crate::host::call::{Errors, enter};
        use mlua::{MultiValue, Value};
        if self.shared.side != crate::host::Side::Client {
            return;
        }
        let (reads, refused) = {
            let mut w = self.shared.lock();
            let session = w.game.frame.shell.session;
            let joined = session && !w.game.look.in_session;
            w.game.look.in_session = session;
            if joined {
                w.game.look.looks.clear();
                w.game.look.dirty = true;
            }
            let frame = &mut w.game.frame.look;
            (std::mem::take(&mut frame.reads), std::mem::take(&mut frame.refused))
        };
        for done in reads {
            let (cb, result) = {
                let mut w = self.shared.lock();
                let Some(cb) = w.game.look.finish_read(&done) else { continue };
                let room = w
                    .packages
                    .get(&done.package)
                    .map_or(0, |p| p.vm.limits().memory.saturating_sub(p.vm.used_memory()));
                let result = match done.result {
                    Ok(px) if px.rgba.len() >= room => Err(format!(
                        "{} × {} pixels ({} bytes) do not fit the package's memory ({room} bytes free)",
                        px.width,
                        px.height,
                        px.rgba.len()
                    )),
                    r => r,
                };
                if let Ok(px) = &result {
                    let log = w.game.look.read_bytes.entry(done.package.clone()).or_default();
                    log.push_back((now, px.rgba.len() as u64));
                }
                (cb, result)
            };
            let during = format!("image.fromTexture's function ({})", cb.at);
            let _ = enter(&self.shared, &done.package, &during, Errors::Note, |vm| {
                let lua = vm.lua();
                let (f, args) = vm.guarded(|| {
                    let f: mlua::Function = lua.registry_value(&cb.key)?;
                    let args = match &result {
                        Ok(px) => vec![
                            Value::Buffer(lua.create_buffer(&px.rgba[..])?),
                            Value::Integer(i64::from(px.width)),
                            Value::Integer(i64::from(px.height)),
                        ],
                        Err(why) => vec![Value::Nil, Value::String(lua.create_string(crate::env::cap(why, 256))?)],
                    };
                    Ok((f, MultiValue::from_vec(args)))
                })?;
                vm.run::<()>(&f, args)
            });
            self.settle();
        }
        let mut w = self.shared.lock();
        for (package, why) in refused {
            if let Some(p) = w.packages.get(&package) {
                p.vm.note(format!("look: {why}"));
            }
        }
        let wanted = w.game.look.sync();
        w.game.orders.look.wanted = Some(wanted);
    }
}
