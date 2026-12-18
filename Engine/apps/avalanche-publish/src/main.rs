use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context as _, Result, bail, ensure};
use avalanche_publish::attest::Attested;
use avalanche_publish::check::{self, Depth, Olds};
use avalanche_publish::documents::{Drafts, Saying};
use avalanche_publish::make::{self, Making};
use avalanche_publish::package::{self, Packaged};
use avalanche_publish::record::{self, Listed, Record, bytes};
use avalanche_publish::show::{self, KeyFiles};
use avalanche_publish::sign::{self, DEV_KEY, SecretKey, Signing};
use avalanche_publish::{duties, finished, receive, upkeep};
use clap::{Args, Parser, Subcommand};
use ssx_core::build;
use ssx_update::path::FilePath;
use ssx_update::pointer::Setup;
use ssx_update::signed::PublicKey;
#[cfg(not(ssx_update_test_server))]
use ssx_update::trusted::ROOT_KEYS;
use ssx_update::types::{BuildId, Channel, Hash, Line, Platform, Time, Version};

const MAX_SETUP: usize = 1 << 31;

/// Project Avalanche's publisher: a build's files for the launchers, and the signed documents that name it.
///
/// The release, candidate and root keys never come near this program. It writes what is to be signed, says in plain
/// words what that is, and takes the signatures minisign made.
#[derive(Parser)]
#[command(version = build::shown())]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct InRecord {
    /// The folder of the builds repository: everything that was ever published.
    #[arg(long)]
    record: PathBuf,
}

#[derive(Args)]
struct Packages {
    /// A finished package: `windows-x64=<folder>` and `linux-x64=<folder>`.
    #[arg(long = "package", required = true, value_parser = package_of)]
    packages: Vec<(Platform, PathBuf)>,
    /// Patches are made from these builds instead of the ones the channels have now.
    #[arg(long = "base")]
    bases: Vec<u16>,
}

#[derive(Args)]
struct Work {
    /// Folders with the earlier builds' whole files, by their objects' names (`needed` lists them).
    #[arg(long)]
    objects: Vec<PathBuf>,
    /// The memory all jobs may take together, in GB.
    #[arg(long, default_value_t = 8)]
    memory: u64,
    /// How many jobs run side by side.
    #[arg(long, default_value_t = 4)]
    jobs: usize,
}

#[derive(Subcommand)]
enum Command {
    /// Make a build's storage release in a new folder, and check it whole.
    Build {
        #[command(flatten)]
        record: InRecord,
        #[command(flatten)]
        packages: Packages,
        /// The version and the build's number (a numbered program makes its own build alone).
        #[arg(long)]
        version: Option<String>,
        #[arg(long)]
        build: Option<u16>,
        /// The public commit the programs were built from, and its time (`git log -1 --format=%ct`).
        #[arg(long)]
        commit: String,
        #[arg(long)]
        created: i64,
        /// `sha256sum` lines of the programs whose `--self-check` ended well on their own system.
        #[arg(long, required = true)]
        self_checked: Vec<PathBuf>,
        #[command(flatten)]
        work: Work,
        #[arg(long)]
        out: PathBuf,
    },
    /// The earlier builds' files that the patches of these packages are made from: a build and an object a line.
    Needed {
        #[command(flatten)]
        record: InRecord,
        #[command(flatten)]
        packages: Packages,
        #[arg(long)]
        version: Option<String>,
    },
    /// Read a storage release again whole, as the launchers read it, and beside everything that was published.
    Check {
        storage: PathBuf,
        #[command(flatten)]
        record: InRecord,
        #[command(flatten)]
        work: Work,
        /// Only the lists, the names and the hashes (a build that was checked whole before).
        #[arg(long)]
        hashes: bool,
    },
    /// The folder a player unpacks, for one system: the package's files in the new layout with the build's list. The
    /// package has to hold exactly the build's files.
    Folder {
        /// The storage release, or a folder with its two lists.
        storage: PathBuf,
        /// `windows-x64=<folder>` or `linux-x64=<folder>`.
        #[arg(long, value_parser = package_of)]
        package: (Platform, PathBuf),
        #[arg(long)]
        out: PathBuf,
    },
    /// One file of a build out of its storage release (the launcher, to ask GitHub who built it).
    Unpack {
        storage: PathBuf,
        #[arg(long, value_parser = platform)]
        platform: Platform,
        #[arg(long)]
        out: PathBuf,
    },
    /// Write the next pointers of a channel, to be signed.
    Pointer {
        #[command(flatten)]
        record: InRecord,
        #[arg(long, value_parser = channel)]
        channel: Channel,
        /// A build that was published before.
        #[arg(long, conflicts_with = "storage")]
        build: Option<u16>,
        /// The storage release of a new one.
        #[arg(long)]
        storage: Option<PathBuf>,
        /// The channel goes back to this build, and every later one of it is withdrawn.
        #[arg(long)]
        withdraw: bool,
        /// The same build once more, with a new life.
        #[arg(long, conflicts_with_all = ["build", "storage", "withdraw", "label", "notes", "page"])]
        renew: bool,
        /// The build as players read it (`0.5.0 release candidate 2`).
        #[arg(long)]
        label: Option<String>,
        /// A text file with what is new.
        #[arg(long)]
        notes: Option<PathBuf>,
        #[arg(long)]
        page: Option<String>,
        /// The build's Setup for Windows, as its candidate's release has it: its size and SHA-256 go into the Windows
        /// pointers of release and candidate (absent: what an earlier pointer of the build named, if one did).
        #[arg(long, conflicts_with = "renew")]
        setup: Option<PathBuf>,
        /// A new folder for the documents.
        #[arg(long)]
        out: PathBuf,
    },
    /// Write the next key list, to be signed with a root key.
    Keys {
        #[command(flatten)]
        record: InRecord,
        /// The public keys of each channel (the second line of `minisign.pub`).
        #[arg(long, required = true)]
        release: Vec<String>,
        #[arg(long, required = true)]
        candidate: Vec<String>,
        #[arg(long, required = true)]
        dev: Vec<String>,
        #[arg(long)]
        out: PathBuf,
    },
    /// Say in plain words what the documents in a folder are, what speaks against them, and how to sign them.
    Show {
        documents: PathBuf,
        #[command(flatten)]
        record: InRecord,
        /// What `gh attestation verify --format json` printed for each system's package.
        #[arg(long)]
        attested: Vec<PathBuf>,
        /// Where the keys are, for the line to run.
        #[arg(long, default_value_t = KeyFiles::default().release)]
        release_key: String,
        #[arg(long, default_value_t = KeyFiles::default().root)]
        root_key: String,
    },
    /// Take the signed documents of a folder into the record, where the launchers ask for them.
    Take {
        documents: PathBuf,
        #[command(flatten)]
        record: InRecord,
    },
    /// Sign the dev channel's pointers in a folder with the key in AVALANCHE_DEV_KEY.
    SignDev {
        documents: PathBuf,
        #[command(flatten)]
        record: InRecord,
    },
    /// On the first address' own server: take one signed dev pointer from the standard input.
    Receive {
        /// The folder the address serves.
        #[arg(long)]
        folder: PathBuf,
        /// A test build's root keys, made for its test (a real program believes the launchers' own and no other).
        #[cfg(ssx_update_test_server)]
        #[arg(long, required = true)]
        root_key: Vec<String>,
    },
    /// What ends when, and what is to be renewed now.
    Status {
        #[command(flatten)]
        record: InRecord,
        /// Say only whether this channel's pointers are to be renewed: `due` or `fine`.
        #[arg(long, value_parser = channel)]
        channel: Option<Channel>,
    },
    /// The numbers of the builds whose storage releases may be deleted.
    OldBuilds {
        #[command(flatten)]
        record: InRecord,
        /// What `gh release list --json tagName,publishedAt,isDraft` printed.
        #[arg(long)]
        releases: PathBuf,
    },
}

fn package_of(text: &str) -> Result<(Platform, PathBuf), String> {
    let (platform, folder) = text.split_once('=').ok_or("not <system>=<folder>")?;
    Ok((self::platform(platform)?, folder.into()))
}

fn platform(text: &str) -> Result<Platform, String> {
    Platform::parse(text).ok_or_else(|| "the system is windows-x64 or linux-x64".into())
}

fn channel(text: &str) -> Result<Channel, String> {
    Channel::parse(text).ok_or_else(|| "the channel is release, candidate or dev".into())
}

fn main() -> ExitCode {
    build::start(build::given(option_env!("PROJECT_AVALANCHE_BUILD")));
    match run(Cli::parse().command, Time::now()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(why) => {
            for (at, line) in format!("{why:#}").lines().enumerate() {
                ssx_core::eprintln!("{}{line}", if at == 0 { "refused: " } else { "  " });
            }
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command, now: Time) -> Result<bool> {
    match command {
        Command::Build { record, packages, version, build, commit, created, self_checked, work, out } => {
            let record = Record::read(&record.record)?;
            let id = own_build(version, build)?;
            let packages_read = read(&packages)?;
            let passed = self_checked.iter().map(|path| Ok(String::from_utf8(bytes(path, 1 << 20)?)?));
            package::self_checked(&packages_read, &passed.collect::<Result<Vec<_>>>()?)?;
            let bases = bases(&record, &packages, Line::of(&id.version))?;
            let making = Making {
                id,
                commit,
                created: Time(created),
                packages: packages_read,
                roots: record.settings.root_keys.to_vec(),
                bases,
                objects: &work.objects,
                out: &out,
                memory: work.memory << 30,
                jobs: work.jobs,
                say: &|line| ssx_core::println!("{line}"),
            };
            for listed in making.make()? {
                ssx_core::println!("{}: {}", listed.list.platform.name(), listed.hash);
            }
            checked(&record, &out, &work, Depth::Whole)
        }
        Command::Needed { record, packages, version } => {
            let record = Record::read(&record.record)?;
            let version = own_build(version, Some(0)).map(|id| id.version)?;
            let bases = bases(&record, &packages, Line::of(&version))?;
            for line in needed(&read(&packages)?, &bases) {
                ssx_core::println!("{line}");
            }
            Ok(true)
        }
        Command::Check { storage, record, work, hashes } => {
            let depth = if hashes { Depth::Hashes } else { Depth::Whole };
            checked(&Record::read(&record.record)?, &storage, &work, depth)
        }
        Command::Folder { storage, package: (platform, folder), out } => {
            let listed = record::list_of(&storage, platform)?;
            finished::folder(&listed, &package::read(&folder, platform)?, &folder, &out)?;
            ssx_core::println!("{}: build {}", out.display(), listed.list.id.build);
            Ok(true)
        }
        Command::Unpack { storage, platform, out } => {
            let listed = record::list_of(&storage, platform)?;
            let launcher = FilePath::launcher(platform);
            let file = listed.list.files.iter().find(|file| file.path == launcher).context("no launcher")?;
            let unpacked = make::unpacked(&[storage], &file.whole, file.size, &file.hash)?;
            std::fs::write(&out, unpacked).with_context(|| out.display().to_string())?;
            Ok(true)
        }
        Command::Pointer { record, channel, build, storage, withdraw, renew, label, notes, page, setup, out } => {
            let record = Record::read(&record.record)?;
            let drafts = if renew {
                Drafts::renewed(&record, channel, now)?
            } else {
                let lists = match (build, storage) {
                    (Some(build), None) => published(&record, build)?,
                    (None, Some(storage)) => storage_lists(&record, &storage)?,
                    _ => bail!("which build? --build <number>, or --storage <folder>"),
                };
                let notes = notes.map(|path| bytes(&path, 8192)).transpose()?.map(String::from_utf8).transpose()?;
                let setup = setup.map(|path| bytes(&path, MAX_SETUP)).transpose()?;
                let setup = setup.map(|bytes| Setup { sha256: Hash::of(&bytes), size: bytes.len() as u64 });
                Drafts::pointers(&record, channel, &lists, withdraw, &Saying { label, notes, page, setup }, now)?
            };
            for name in drafts.write(&out)? {
                ssx_core::println!("{name}");
            }
            Ok(true)
        }
        Command::Keys { record, release, candidate, dev, out } => {
            let record = Record::read(&record.record)?;
            let keys = [(Channel::Release, release), (Channel::Candidate, candidate), (Channel::Dev, dev)];
            Drafts::keys(&record, &keys, now)?.write(&out)?;
            ssx_core::println!("{}", avalanche_publish::documents::KEYS);
            Ok(true)
        }
        Command::Show { documents, record, attested, release_key, root_key } => {
            let record = Record::read(&record.record)?;
            let outputs = attested.iter().map(|path| bytes(path, 64 << 20)).collect::<Result<Vec<_>>>()?;
            let attested =
                (!outputs.is_empty()).then(|| Attested::read(&outputs, &record.settings.source)).transpose()?;
            let keys = KeyFiles { release: release_key, root: root_key };
            let (text, good) = show::signing(&record, &Signing::read(&documents)?, attested.as_ref(), &keys, now);
            for line in text.lines() {
                ssx_core::println!("{line}");
            }
            Ok(good)
        }
        Command::Take { documents, record } => {
            for name in Signing::read(&documents)?.take(&Record::read(&record.record)?, now)? {
                ssx_core::println!("{name}");
            }
            Ok(true)
        }
        Command::SignDev { documents, record } => {
            let key = SecretKey::from_environment(DEV_KEY)?;
            let record = Record::read(&record.record)?;
            sign::is_the_dev_key(&record, &key)?;
            let signing = Signing::read(&documents)?;
            let refused = signing.refused(&record, now);
            ensure!(refused.is_empty(), "{}", refused.join("\n"));
            signing.sign_dev(&key)?;
            Ok(true)
        }
        Command::Receive {
            folder,
            #[cfg(ssx_update_test_server)]
            root_key,
        } => {
            #[cfg(not(ssx_update_test_server))]
            let root_key = ROOT_KEYS.map(str::to_owned);
            let roots = root_key.iter().map(|key| PublicKey::parse(key).context("a root key does not read"));
            let mut file = Vec::new();
            std::io::stdin().lock().take(receive::MOST as u64 + 1).read_to_end(&mut file)?;
            let pointer = receive::receive(&folder, &roots.collect::<Result<Vec<_>>>()?, &file, now)?;
            let (name, build) = (pointer.platform.name(), pointer.id.build);
            ssx_core::println!("{name}: build {build}, counter {}", pointer.pair.counter);
            Ok(true)
        }
        Command::Status { record, channel } => {
            let due = upkeep::due(&Record::read(&record.record)?, now);
            if let Some(channel) = channel {
                let now = due.iter().any(|d| d.due && d.what.starts_with(channel.name()));
                ssx_core::println!("{}", if now { "due" } else { "fine" });
                return Ok(true);
            }
            for d in &due {
                let word = if d.due { "RENEW NOW" } else { "good" };
                ssx_core::println!("{}: until {}, {word}", d.what, d.until.day());
            }
            Ok(true)
        }
        Command::OldBuilds { record, releases } => {
            let releases = bytes(&releases, 16 << 20)?;
            for build in upkeep::old(&Record::read(&record.record)?, &releases, now)? {
                ssx_core::println!("{build}");
            }
            Ok(true)
        }
    }
}

fn own_build(version: Option<String>, number: Option<u16>) -> Result<BuildId> {
    let version = version.unwrap_or_else(|| build::VERSION.to_owned());
    if let Some(own) = build::this().number() {
        ensure!(version == build::VERSION, "this program is of version {}, not {version}", build::VERSION);
        let right = number.is_none_or(|number| number == own || number == 0);
        ensure!(right, "this program is of build {own}: the formats it writes into a list are that build's");
        return Ok(BuildId { version: Version::parse(&version).context("the version")?, build: own });
    }
    let version = Version::parse(&version).with_context(|| format!("{version}: no version (0.5.0, 0.5.0-dev)"))?;
    Ok(BuildId { version, build: number.context("a local program has no build number: --build")? })
}

fn read(packages: &Packages) -> Result<Vec<(Platform, Vec<Packaged>)>> {
    let mut all = Vec::new();
    for platform in Platform::ALL {
        let mut of = packages.packages.iter().filter(|(p, _)| *p == platform).map(|(_, folder)| folder);
        let (Some(folder), None) = (of.next(), of.next()) else { bail!("not one package of {}", platform.name()) };
        all.push((platform, package::read(folder, platform).with_context(|| folder.display().to_string())?));
    }
    Ok(all)
}

fn bases<'a>(record: &'a Record, packages: &Packages, line: Line) -> Result<Vec<&'a Listed>> {
    let builds = if packages.bases.is_empty() { upkeep::bases(record, line) } else { packages.bases.clone() };
    let of = |build: u16| Platform::ALL.map(|platform| (build, platform));
    let lists = builds.into_iter().flat_map(of).map(|key| {
        record.lists.get(&key).with_context(|| format!("build {} for {} was never published", key.0, key.1.name()))
    });
    lists.collect()
}

fn needed(packages: &[(Platform, Vec<Packaged>)], bases: &[&Listed]) -> Vec<String> {
    let files = packages.iter().flat_map(|(platform, files)| files.iter().map(move |file| (*platform, file)));
    let olds = files.flat_map(|(platform, file)| make::olds(platform, file, bases));
    let mut lines: Vec<String> = olds.map(|old| format!("{} {}", old.build, old.object.name())).collect();
    lines.sort();
    lines.dedup();
    lines
}

fn checked(record: &Record, storage: &Path, work: &Work, depth: Depth) -> Result<bool> {
    let published: Vec<&Listed> = record.lists.values().collect();
    let olds = Olds { lists: &published, folders: &work.objects };
    let checked = check::storage(storage, olds, depth, work.memory << 30, work.jobs)?;
    let refused: Vec<String> = checked.lists.iter().flat_map(|listed| duties::of_a_build(record, listed)).collect();
    ensure!(refused.is_empty(), "{}", refused.join("\n"));
    let id = checked.lists[0].list.id;
    let (objects, size, patches) = (checked.objects, checked.bytes, checked.patches);
    let how = if depth == Depth::Whole { "whole" } else { "by their hashes" };
    ssx_core::println!(
        "build {}, {}: {objects} objects, {size} bytes, {patches} patches: checked {how}",
        id.build,
        id.version
    );
    Ok(true)
}

fn published(record: &Record, build: u16) -> Result<Vec<Listed>> {
    let of = |platform| {
        let listed = record.lists.get(&(build, platform)).cloned();
        listed.with_context(|| format!("build {build} was never published: --storage names a new one's folder"))
    };
    Platform::ALL.into_iter().map(of).collect()
}

fn storage_lists(record: &Record, storage: &Path) -> Result<Vec<Listed>> {
    let published: Vec<&Listed> = record.lists.values().collect();
    let olds = Olds { lists: &published, folders: &[] };
    Ok(check::storage(storage, olds, Depth::Hashes, 1 << 30, 4)?.lists)
}
