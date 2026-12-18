use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::disk::{Found, hash, look, may_run, named, plain_folders};
use crate::error::Error;
use crate::journal::{After, Before, Change, Launcher, MAX_JOURNAL, Moves};
use crate::list::{BuildList, Object};
use crate::patch::{self, Patching};
use crate::path::below;
use crate::plan::{Comes, From, Patched, Plan};
use crate::record::{Stored, load};
use crate::swap::{LIST, Work};
use crate::types::{Channel, Hash};
use crate::zstd;

const CHANGE: &str = "change.json";
const SELF_CHECK: Duration = Duration::from_secs(120);

pub trait Supply {
    fn object(&self, object: &Object) -> Result<PathBuf, Error>;
    fn stopped(&self) -> bool;
    fn written(&self, bytes: u64);
    fn instead(&self, patch: &Object, whole: &Object);
}

#[derive(Clone, Copy)]
pub struct New<'a> {
    pub list: &'a BuildList,
    pub bytes: &'a [u8],
    pub channel: Option<Channel>,
}

impl Work<'_> {
    pub fn stage(&self, plan: &Plan, new: New<'_>, before: Before, supply: &dyn Supply) -> Result<Change, Error> {
        let folder = self.folder;
        let stage = folder.stage();
        for own in [folder.update(), stage.clone(), folder.objects(), folder.kept()] {
            match look(&own)? {
                Found::Folder => {}
                Found::Nothing => self.disk.run(|f| f.make_folder(&own))?,
                Found::File(_) | Found::Other => return Err(Error::Blocked(own)),
            }
        }
        self.disk.run(|f| f.remove(&stage.join(CHANGE)))?;
        let wanted: BTreeSet<&str> = plan.all().map(|comes| comes.file.path.as_str()).collect();
        self.clear(&stage, "", &wanted)?;
        let mut uses: BTreeMap<Hash, usize> = BTreeMap::new();
        for object in plan.all().flat_map(may_need) {
            *uses.entry(object.hash).or_default() += 1;
        }
        for comes in plan.all() {
            if supply.stopped() {
                return Err(Error::Stopped);
            }
            self.write_staged(comes, supply)?;
            supply.written(comes.file.size);
            for object in may_need(comes) {
                let left = uses.get_mut(&object.hash).map_or(0, |left| {
                    *left -= 1;
                    *left
                });
                if left == 0 {
                    self.disk.run(|f| f.remove(&folder.objects().join(object.name())))?;
                }
            }
            let place = comes.file.path.under(&stage);
            if hash(&place)? != Some(comes.file.hash) {
                return Err(Error::Changed(format!("the prepared {}", comes.file.path)));
            }
            if comes.file.check {
                self_check(&place, SELF_CHECK, &|| supply.stopped()).map_err(|why| match why.kind() {
                    io::ErrorKind::Interrupted => Error::Stopped,
                    _ => Error::SelfCheck { program: comes.file.path.to_string(), why: why.to_string() },
                })?;
            }
        }
        self.disk.run(|f| f.write(&stage.join(LIST), new.bytes))?;
        let after = After { list: Hash::of(new.bytes), channel: new.channel, id: new.list.id };
        let launcher = plan.launcher.as_ref().map(|(comes, old)| Launcher { old: *old, new: comes.file.hash });
        let comes = plan.comes.iter().map(|c| &c.file);
        let comes = comes.map(|f| Moves { path: f.path.clone(), hash: f.hash, program: f.program }).collect();
        let (keep, leaves) = (plan.keep, plan.leaves.clone());
        let change = Change { platform: folder.platform(), keep, before, after, launcher, leaves, comes, done: false };
        self.disk.run(|f| f.write(&stage.join(CHANGE), &change.bytes()))?;
        Ok(change)
    }

    pub fn staged_change(&self) -> Option<Change> {
        let path = self.folder.stage().join(CHANGE);
        let Stored::Here(_) = load(&path, MAX_JOURNAL).ok()? else { return None };
        let change = Change::read(&crate::disk::bytes(&path, MAX_JOURNAL).ok()??).ok()?;
        let fits = change.platform == self.folder.platform() && !change.done;
        (fits && hash(&self.folder.installed()).ok()? == change.before.list).then_some(change)
    }

    fn write_staged(&self, comes: &Comes, supply: &dyn Supply) -> Result<(), Error> {
        let (file, stage) = (&comes.file, self.folder.stage());
        let place = file.path.under(&stage);
        if let Err(link) = plain_folders(&stage, &file.path)? {
            return Err(Error::Blocked(link));
        }
        match look(&place)? {
            Found::File(size) => {
                if size == file.size && hash(&place)? == Some(file.hash) && (!file.program || may_run(&place)) {
                    return Ok(());
                }
                self.disk.run(|f| f.remove(&place))?;
            }
            Found::Nothing => {}
            Found::Folder | Found::Other => self.disk.remove_tree(&place)?,
        }
        if let Some(last) = file.path.folders().last() {
            self.disk.run(|f| f.make_folder(&below(&stage, last)))?;
        }
        if let Some(patch) = &comes.patch {
            if self.by_patch(file, patch, &place, supply)? {
                return Ok(());
            }
            supply.instead(&patch.object, &file.whole);
            self.disk.run(|f| f.remove(&self.folder.objects().join(patch.object.name())))?;
        }
        let from = match &comes.from {
            From::Here(path) => path.clone(),
            From::Get(object) => supply.object(object)?,
        };
        let source = ssx_files::open_plain(&from).map_err(io::Error::from)?;
        let source = BufReader::new(source.ok_or_else(|| Error::Changed(from.display().to_string()))?);
        self.create(file, &place, |to| match &comes.from {
            From::Here(_) => copy(source, to, file.size, &|| supply.stopped()),
            From::Get(_) => zstd::unpack(source, to, file.size, &file.hash, || supply.stopped()),
        })
        .map_err(|e| match e.kind() {
            io::ErrorKind::Interrupted => Error::Stopped,
            io::ErrorKind::InvalidData => Error::Refused(format!("{}: {e}", file.path)),
            _ => Error::Disk(e),
        })
    }

    fn create(
        &self,
        file: &crate::list::File,
        place: &Path,
        write: impl FnOnce(&mut BufWriter<&mut File>) -> io::Result<()>,
    ) -> io::Result<()> {
        let mode = if file.program { 0o755 } else { 0o644 };
        ssx_files::create_with(place, &ssx_files::Options::new().mode(mode), |to: &mut File| {
            let mut to = BufWriter::with_capacity(1 << 20, to);
            write(&mut to)?;
            to.flush()
        })
    }

    fn by_patch(
        &self,
        file: &crate::list::File,
        patch: &Patched,
        place: &Path,
        supply: &dyn Supply,
    ) -> Result<bool, Error> {
        let failed = self.folder.failed(&patch.object);
        if look(&failed)? != Found::Nothing {
            return Ok(false);
        }
        let object = match supply.object(&patch.object) {
            Ok(object) => object,
            Err(Error::Download { .. }) => return Ok(false),
            Err(why) => return Err(why),
        };
        if hash(&patch.old)? != Some(patch.from) {
            return Ok(false);
        }
        let (old, old_size) = match (ssx_files::open_plain(&patch.old), look(&patch.old)) {
            (Ok(Some(old)), Ok(Found::File(size))) => (old, size),
            _ => return Ok(false),
        };
        let open = || ssx_files::open_plain(&object)?.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound));
        let patching = Patching {
            old,
            old_size,
            patch: &open,
            patch_size: patch.object.size,
            size: file.size,
            hash: &file.hash,
            limit: patch::LIMIT,
            stop: &|| supply.stopped(),
        };
        match self.create(file, place, |to| patch::apply(patching, to)) {
            Ok(()) => Ok(true),
            Err(why) if why.kind() == io::ErrorKind::InvalidData => {
                self.disk.run(|f| f.write(&failed, format!("{}: {why}\n", file.path).as_bytes()))?;
                Ok(false)
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => Err(Error::Stopped),
            Err(e) => Err(Error::Disk(e)),
        }
    }

    fn clear(&self, folder: &Path, at: &str, wanted: &BTreeSet<&str>) -> io::Result<()> {
        for entry in std::fs::read_dir(folder).map_err(|e| named(folder, e))? {
            let entry = entry.map_err(|e| named(folder, e))?;
            let name = entry.file_name().to_str().map(|name| format!("{at}{name}"));
            match (look(&entry.path())?, name) {
                (Found::File(_), Some(name)) if wanted.contains(name.as_str()) => {}
                (Found::Folder, Some(name))
                    if wanted.iter().any(|w| w.strip_prefix(&*name).is_some_and(|r| r.starts_with('/'))) =>
                {
                    self.clear(&entry.path(), &format!("{name}/"), wanted)?;
                }
                _ => self.disk.remove_tree(&entry.path())?,
            }
        }
        Ok(())
    }
}

fn may_need(comes: &Comes) -> impl Iterator<Item = &Object> {
    let whole = match &comes.from {
        From::Get(whole) => Some(whole),
        From::Here(_) => None,
    };
    whole.into_iter().chain(comes.patch.iter().map(|patch| &patch.object))
}

fn copy(mut from: impl io::Read, to: &mut impl io::Write, size: u64, stop: &dyn Fn() -> bool) -> io::Result<()> {
    let (mut buffer, mut left) = (vec![0; 1 << 20], size);
    loop {
        if stop() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let read = from.read(&mut buffer)?;
        if read == 0 {
            return Ok(());
        }
        left = left
            .checked_sub(read as u64)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "longer than listed"))?;
        to.write_all(&buffer[..read])?;
    }
}

pub fn self_check(path: &Path, limit: Duration, stop: &dyn Fn() -> bool) -> io::Result<()> {
    let mut command = Command::new(path);
    command.arg(ssx_core::self_check::OPTION).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    let began = Instant::now();
    let mut child = loop {
        match command.spawn() {
            Err(e) if e.kind() == io::ErrorKind::ExecutableFileBusy && began.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            started => break started?,
        }
    };
    let why = loop {
        if let Some(status) = child.try_wait()? {
            return match status.success() {
                true => Ok(()),
                false => Err(io::Error::other(format!("it ended with {status}"))),
            };
        }
        if stop() {
            break io::ErrorKind::Interrupted.into();
        }
        if began.elapsed() > limit {
            break io::Error::other(format!("it did not end within {} seconds", limit.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let _ = child.kill();
    let _ = child.wait();
    Err(why)
}
