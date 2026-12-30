use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Instant;

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use qbsdiff::{Bsdiff, ParallelScheme};
use ssx_update::json::{self, Object, Value};
use ssx_update::list::{Data, Method};
use ssx_update::types::{BuildId, Hash, Line, Platform, Time};

use crate::package::{PARTS, Packaged, whole};
use crate::record::Listed;

pub const MOST_PERCENT: u64 = 80;

// PORT(choice): level 19 with the 64 MB window the launcher allows and long matches searched, one thread a file (more
// would make the bytes depend on their number); the console has no updates of this kind.
const LEVEL: i32 = 19;
const WINDOW_LOG: u32 = 26;
const ZSTD_MEMORY: u64 = 700 << 20;

// PORT(choice): pieces of 16 MB searched side by side (a fixed size, so the bytes do not depend on the PC), bzip2's
// level 9; the console has no patches.
const PIECE: usize = 16 << 20;
const BZIP2_LEVEL: u32 = 9;

pub struct Making<'a> {
    pub id: BuildId,
    pub commit: String,
    pub created: Time,
    pub packages: Vec<(Platform, Vec<Packaged>)>,
    pub roots: Vec<String>,
    pub bases: Vec<&'a Listed>,
    pub objects: &'a [PathBuf],
    pub out: &'a Path,
    pub memory: u64,
    pub jobs: usize,
    pub say: &'a (dyn Fn(&str) + Sync),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Old {
    pub build: u16,
    pub hash: Hash,
    pub size: u64,
    pub object: ssx_update::list::Object,
}

pub fn olds<'a>(platform: Platform, file: &'a Packaged, bases: &'a [&Listed]) -> impl Iterator<Item = Old> + 'a {
    let mut seen = BTreeSet::from([file.hash]);
    let of = bases.iter().filter(move |base| base.list.platform == platform);
    of.filter_map(move |base| {
        let old = base.list.files.iter().find(|old| old.path.key() == file.path.key())?;
        seen.insert(old.hash).then(|| Old {
            build: base.list.id.build,
            hash: old.hash,
            size: old.size,
            object: old.whole.clone(),
        })
    })
}

#[derive(Clone, Copy, Debug)]
struct Made {
    hash: Hash,
    size: u64,
}

impl Making<'_> {
    pub fn make(&self) -> Result<Vec<Listed>> {
        ensure!(is_commit(&self.commit), "the commit is not 40 hex digits");
        std::fs::create_dir(self.out).with_context(|| format!("{}: not a new folder", self.out.display()))?;
        let files: BTreeMap<Hash, &Packaged> =
            self.packages.iter().flat_map(|(_, files)| files).map(|file| (file.hash, file)).collect();
        let mut patches: BTreeMap<(Hash, Hash), (Old, &Packaged)> = BTreeMap::new();
        for (platform, files) in &self.packages {
            for file in files {
                patches.extend(olds(*platform, file, &self.bases).map(|old| ((old.hash, file.hash), (old, file))));
            }
        }
        let (wholes, made) = (Mutex::new(BTreeMap::new()), Mutex::new(BTreeMap::new()));
        let frames = files.values().map(|file| {
            let (wholes, file) = (&wholes, *file);
            Job::new(file.size * 2 + ZSTD_MEMORY.min(file.size * 8 + (8 << 20)), move || {
                let object = self.frame(file)?;
                wholes.lock().unwrap_or_else(PoisonError::into_inner).insert(file.hash, object);
                Ok(())
            })
        });
        let differences = patches.values().map(|(old, new)| {
            let made = &made;
            Job::new(old.size * 5 + new.size * 2, move || {
                let object = self.difference(old, new)?;
                made.lock().unwrap_or_else(PoisonError::into_inner).insert((old.hash, new.hash), object);
                Ok(())
            })
        });
        run(frames.chain(differences).collect(), self.memory, self.jobs)?;
        let wholes = wholes.into_inner().unwrap_or_else(PoisonError::into_inner);
        let mut made = made.into_inner().unwrap_or_else(PoisonError::into_inner);
        made.retain(|(_, new), patch| patch.size * 100 <= wholes[new].size * MOST_PERCENT);
        let kept: BTreeSet<Hash> = made.values().map(|patch| patch.hash).collect();
        for entry in std::fs::read_dir(self.out)? {
            let path = entry?.path();
            let dropped =
                path.file_name().and_then(|name| name.to_str()?.strip_suffix(".bsdiff").and_then(Hash::parse));
            if dropped.is_some_and(|hash| !kept.contains(&hash)) {
                std::fs::remove_file(&path).with_context(|| path.display().to_string())?;
            }
        }
        self.packages.iter().map(|(platform, files)| self.list(*platform, files, &wholes, &made)).collect()
    }

    fn frame(&self, file: &Packaged) -> Result<Made> {
        let began = Instant::now();
        let bytes = whole(&file.at)?;
        ensure!(Hash::of(&bytes) == file.hash, "{}: changed while it was read", file.at.display());
        let made = self.keep(&frame(&bytes)?, Method::Zst)?;
        let name = file.path.as_str();
        (self.say)(&format!("{name}: {} of {} bytes, {:.1} s", made.size, file.size, began.elapsed().as_secs_f64()));
        Ok(made)
    }

    fn difference(&self, old: &Old, new: &Packaged) -> Result<Made> {
        let began = Instant::now();
        let before = unpacked(self.objects, &old.object, old.size, &old.hash)?;
        let after = whole(&new.at)?;
        let mut patch = Vec::new();
        Bsdiff::new(&before, &after)
            .parallel_scheme(ParallelScheme::ChunkSize(PIECE))
            .compression_level(BZIP2_LEVEL)
            .compare(Cursor::new(&mut patch))
            .with_context(|| format!("the patch of {}", new.path))?;
        let made = self.keep(&patch, Method::Bsdiff)?;
        let (name, seconds) = (new.path.as_str(), began.elapsed().as_secs_f64());
        (self.say)(&format!("{name} from build {}: {} bytes, {seconds:.1} s", old.build, made.size));
        Ok(made)
    }

    fn keep(&self, object: &[u8], method: Method) -> Result<Made> {
        let hash = Hash::of(object);
        let path = self.out.join(format!("{hash}.{}", method.ending()));
        let mut file = std::fs::File::create(&path).with_context(|| path.display().to_string())?;
        file.write_all(object).and_then(|()| file.sync_all()).with_context(|| path.display().to_string())?;
        Ok(Made { hash, size: object.len() as u64 })
    }

    fn list(
        &self,
        platform: Platform,
        files: &[Packaged],
        wholes: &BTreeMap<Hash, Made>,
        patches: &BTreeMap<(Hash, Hash), Made>,
    ) -> Result<Listed> {
        let object_of = |method: Method, made: &Made| {
            object([
                ("method", method.ending().into()),
                ("sha256", made.hash.to_string().into()),
                ("size", Value::Number(made.size)),
            ])
        };
        let file = |file: &Packaged| {
            let mut entry = object([
                ("path", file.path.as_str().into()),
                ("part", file.kind.part.into()),
                ("size", Value::Number(file.size)),
                ("sha256", file.hash.to_string().into()),
                ("whole", Value::Object(object_of(Method::Zst, &wholes[&file.hash]))),
            ]);
            for (name, set) in [("program", file.kind.program), ("check", file.kind.check)] {
                if set {
                    entry.insert(name.into(), Value::Flag(true));
                }
            }
            let of = olds(platform, file, &self.bases).filter_map(|old| {
                let patch = patches.get(&(old.hash, file.hash))?;
                let mut entry = object_of(Method::Bsdiff, patch);
                entry.insert("from".into(), old.hash.to_string().into());
                Some(Value::Object(entry))
            });
            let of: Vec<Value> = of.collect();
            if !of.is_empty() {
                entry.insert("patches".into(), Value::List(of));
            }
            Value::Object(entry)
        };
        let part = |(id, required): &(&str, bool)| {
            Value::Object(object([("id", (*id).into()), ("required", Value::Flag(*required))]))
        };
        let document = object([
            ("format", Value::Number(1)),
            ("type", "build".into()),
            ("product", "project-avalanche".into()),
            ("platform", platform.name().into()),
            ("line", Line::of(&self.id.version).name().into()),
            ("version", self.id.version.to_string().into()),
            ("build", Value::Number(self.id.build.into())),
            ("commit", self.commit.as_str().into()),
            ("created", self.created.to_string().into()),
            ("protocol", Value::Number(ssx_net_proto::PROTOCOL_VERSION.into())),
            ("data", Value::Object(data()?)),
            ("roots", Value::List(self.roots.iter().map(|key| key.as_str().into()).collect())),
            ("parts", Value::List(PARTS.iter().map(part).collect())),
            ("files", Value::List(files.iter().map(file).collect())),
        ]);
        let listed = Listed::read(json::write(&document))?;
        let path = self.out.join(format!("{}.json", listed.hash));
        std::fs::write(&path, &listed.bytes).with_context(|| path.display().to_string())?;
        Ok(listed)
    }
}

pub fn is_commit(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(crate) fn object<const N: usize>(members: [(&str, Value); N]) -> Object {
    members.into_iter().map(|(name, value)| (name.to_owned(), value)).collect()
}

pub fn data() -> Result<Object> {
    use ssx_assets::{career::save::packages, content::mods, profiles, setup};
    use ssx_config::settings_file;
    let signed = |format: i64| u64::try_from(format).context("a format below zero");
    let formats = [
        (Data::Profiles.name(), signed(profiles::FORMAT.max(packages::FORMAT))?),
        (Data::Settings.name(), signed(settings_file::FORMAT)?),
        (Data::Mods.name(), mods::ENABLED_FORMAT.into()),
        (Data::GameData.name(), setup::MARKER_FORMAT),
        ("update", ssx_update::record::FORMAT),
    ];
    let of = |format: u64| {
        let numbers = [("reads_from", 1), ("reads_to", format), ("writes", format)];
        Value::Object(numbers.into_iter().map(|(name, n)| (name.to_owned(), Value::Number(n))).collect())
    };
    Ok(formats.into_iter().map(|(name, format)| (name.to_owned(), of(format))).collect())
}

fn frame(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut encoder = zstd::stream::Encoder::new(Vec::new(), LEVEL)?;
    encoder.set_pledged_src_size(Some(bytes.len() as u64))?;
    encoder.include_contentsize(true)?;
    encoder.include_checksum(false)?;
    encoder.window_log(WINDOW_LOG)?;
    encoder.long_distance_matching(true)?;
    encoder.write_all(bytes)?;
    Ok(encoder.finish()?)
}

pub fn unpacked(folders: &[PathBuf], object: &ssx_update::list::Object, size: u64, hash: &Hash) -> Result<Vec<u8>> {
    let name = object.name();
    let path = folders.iter().map(|folder| folder.join(&name)).find(|path| path.is_file());
    let path = path.with_context(|| format!("{name}: in none of the folders with the earlier builds' files"))?;
    let file = ssx_files::open_plain(&path).map_err(std::io::Error::from)?.context("not a plain file")?;
    let mut bytes = Vec::with_capacity(usize::try_from(size)?);
    ssx_update::zstd::unpack(std::io::BufReader::new(file), &mut bytes, size, hash, || false)
        .with_context(|| path.display().to_string())?;
    Ok(bytes)
}

pub struct Job<'a> {
    memory: u64,
    work: Box<dyn FnOnce() -> Result<()> + Send + 'a>,
}

impl<'a> Job<'a> {
    pub fn new(memory: u64, work: impl FnOnce() -> Result<()> + Send + 'a) -> Self {
        Self { memory, work: Box::new(work) }
    }
}

pub fn run(mut jobs: Vec<Job<'_>>, memory: u64, threads: usize) -> Result<()> {
    jobs.sort_by_key(|job| job.memory);
    if let Some(largest) = jobs.last().filter(|job| job.memory > memory) {
        bail!("a job needs {} MB of memory, and {} MB are allowed (--memory)", largest.memory >> 20, memory >> 20);
    }
    struct State<'a> {
        waiting: Vec<Job<'a>>,
        free: u64,
        failed: Option<anyhow::Error>,
    }
    let state = Mutex::new(State { waiting: jobs, free: memory, failed: None });
    let ended = Condvar::new();
    let work = || {
        let mut now = state.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if now.failed.is_some() || now.waiting.is_empty() {
                return;
            }
            let free = now.free;
            let Some(next) = now.waiting.iter().rposition(|job| job.memory <= free) else {
                now = ended.wait(now).unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            let job = now.waiting.remove(next);
            now.free -= job.memory;
            drop(now);
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job.work));
            now = state.lock().unwrap_or_else(PoisonError::into_inner);
            now.free += job.memory;
            match done {
                Ok(Ok(())) => {}
                Ok(Err(why)) => now.failed = now.failed.take().or(Some(why)),
                Err(_) => now.failed = now.failed.take().or(Some(anyhow!("a job panicked"))),
            }
            ended.notify_all();
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..threads.max(1) {
            scope.spawn(work);
        }
    });
    state.into_inner().unwrap_or_else(PoisonError::into_inner).failed.map_or(Ok(()), Err)
}
