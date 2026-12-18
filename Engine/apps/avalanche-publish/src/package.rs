use std::fs::File;
use std::io::{BufReader, Read as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use sha2::{Digest as _, Sha256};
use ssx_update::disk::may_run;
use ssx_update::list::MAX_FILE;
use ssx_update::path::FilePath;
use ssx_update::types::{Hash, Platform};

pub const CORE: &str = "core";
pub const SERVER: &str = "server";
pub const TOOLS: &str = "tools";

const PROGRAMS: [(&str, &str, bool); 7] = [
    ("avalanche-game", CORE, true),
    ("avalanche-movie", CORE, true),
    ("avalanche-server", SERVER, true),
    ("ssx-assets", TOOLS, false),
    ("ssx-map-check", TOOLS, false),
    ("ssx-script-check", TOOLS, false),
    ("ssx-shader-check", TOOLS, false),
];

const TEXTS: [(&str, &str); 2] = [("THIRD_PARTY_NOTICES-server.txt", SERVER), ("THIRD_PARTY_NOTICES-tools.txt", TOOLS)];

pub const NOT_LISTED: [&str; 1] = ["recomplauncher.json"];

pub const PARTS: [(&str, bool); 3] = [(CORE, true), (SERVER, false), (TOOLS, false)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kind {
    pub part: &'static str,
    pub program: bool,
    pub check: bool,
}

pub fn kind(path: &FilePath, platform: Platform) -> Option<Kind> {
    if *path == FilePath::launcher(platform) {
        return Some(Kind { part: CORE, program: true, check: true });
    }
    let name = path.as_str().strip_prefix("app/")?;
    let bare = match platform {
        Platform::WindowsX64 => name.strip_suffix(".exe"),
        Platform::LinuxX64 => Some(name),
    };
    if let Some((_, part, check)) = PROGRAMS.iter().find(|(program, _, _)| bare == Some(program)) {
        return Some(Kind { part, program: true, check: *check });
    }
    let part = TEXTS.iter().find(|(text, _)| *text == name).map_or(CORE, |(_, part)| part);
    Some(Kind { part, program: false, check: false })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packaged {
    pub path: FilePath,
    pub kind: Kind,
    pub size: u64,
    pub hash: Hash,
    pub at: PathBuf,
}

pub fn read(folder: &Path, platform: Platform) -> Result<Vec<Packaged>> {
    let mut found = Vec::new();
    walk(folder, "", 0, &mut found)?;
    let flat = !found.iter().any(|name| name.starts_with("app/"));
    let mut files = Vec::new();
    for name in found {
        if NOT_LISTED.contains(&&*name) {
            continue;
        }
        let path = if name == platform.launcher() || !flat { name.clone() } else { format!("app/{name}") };
        let path = FilePath::parse(&path, platform).map_err(|why| anyhow::anyhow!("{name}: {why}"))?;
        files.push(packaged(path, folder.join(&name), platform)?);
    }
    let launcher = FilePath::launcher(platform);
    files.sort_by(|a, b| (a.path != launcher, &a.path).cmp(&(b.path != launcher, &b.path)));
    let ending = if platform == Platform::WindowsX64 { ".exe" } else { "" };
    let programs = PROGRAMS.iter().map(|(name, _, _)| format!("app/{name}{ending}"));
    for program in programs.chain([launcher.as_str().to_owned()]) {
        ensure!(files.iter().any(|f| f.path.as_str() == program), "{}: {program} is missing", folder.display());
    }
    Ok(files)
}

fn walk(folder: &Path, at: &str, depth: u32, found: &mut Vec<String>) -> Result<()> {
    ensure!(depth < 4, "{}: too deep", folder.display());
    for entry in std::fs::read_dir(folder).with_context(|| folder.display().to_string())? {
        let entry = entry.with_context(|| folder.display().to_string())?;
        let place = entry.path();
        let Ok(name) = entry.file_name().into_string() else { bail!("{}: a name that is not UTF-8", place.display()) };
        let name = format!("{at}{name}");
        let kind = entry.file_type().with_context(|| place.display().to_string())?;
        match () {
            () if kind.is_file() => found.push(name),
            () if kind.is_dir() => walk(&place, &format!("{name}/"), depth + 1, found)?,
            () => bail!("{}: neither a file nor a folder", place.display()),
        }
    }
    Ok(())
}

fn packaged(path: FilePath, at: PathBuf, platform: Platform) -> Result<Packaged> {
    let named = || at.display().to_string();
    let file = ssx_files::open_plain(&at).map_err(std::io::Error::from).with_context(named)?;
    let mut file = BufReader::new(file.with_context(|| format!("{}: not a plain file", at.display()))?);
    let (mut digest, mut size, mut begins) = (Sha256::new(), 0u64, Vec::new());
    let mut piece = vec![0; 1 << 20];
    loop {
        let read = file.read(&mut piece).with_context(named)?;
        if read == 0 {
            break;
        }
        if begins.len() < 4096 {
            begins.extend_from_slice(&piece[..read.min(4096 - begins.len())]);
        }
        digest.update(&piece[..read]);
        size += read as u64;
        ensure!(size <= MAX_FILE, "{}: larger than a launcher takes", at.display());
    }
    let kind = kind(&path, platform).with_context(|| format!("{path}: of no part"))?;
    match (kind.program, system(&begins)) {
        (true, Some(Some(on))) if on == platform => {}
        (false, None) => {}
        (true, _) => bail!("{}: no program of {}", at.display(), platform.name()),
        (false, Some(_)) => bail!("{}: a program the publisher does not know (package.rs names them)", at.display()),
    }
    ensure!(!kind.program || platform != Platform::LinuxX64 || may_run(&at), "{}: may not be executed", at.display());
    Ok(Packaged { path, kind, size, hash: Hash(digest.finalize().into()), at })
}

fn system(bytes: &[u8]) -> Option<Option<Platform>> {
    let platform = if bytes.starts_with(b"\x7fELF") {
        (bytes.get(4..6) == Some(&[2, 1]) && bytes.get(18..20) == Some(&[62, 0])).then_some(Platform::LinuxX64)
    } else if bytes.starts_with(b"MZ") {
        let at = bytes.get(0x3c..0x40).and_then(|at| usize::try_from(u32::from_le_bytes(at.try_into().ok()?)).ok());
        let head = at.and_then(|at| bytes.get(at..at.checked_add(6)?));
        (head == Some(b"PE\0\0\x64\x86")).then_some(Platform::WindowsX64)
    } else {
        return None;
    };
    Some(platform)
}

pub fn self_checked(packages: &[(Platform, Vec<Packaged>)], passed: &[String]) -> Result<()> {
    let mut hashes = Vec::new();
    for line in passed.iter().flat_map(|text| text.lines()) {
        let hash = line.split_whitespace().next().and_then(Hash::parse);
        hashes.push(hash.with_context(|| format!("{line}: no line of sha256sum"))?);
    }
    for (platform, file) in packages.iter().flat_map(|(p, files)| files.iter().map(move |file| (p, file))) {
        let right = !file.kind.check || hashes.contains(&file.hash);
        ensure!(right, "{} for {}: its self-check was not seen to end well", file.path, platform.name());
    }
    Ok(())
}

pub fn whole(path: &Path) -> Result<Vec<u8>> {
    let file = File::open(path).with_context(|| path.display().to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes).with_context(|| path.display().to_string())?;
    ensure!(bytes.len() as u64 <= MAX_FILE, "{}: larger than a launcher takes", path.display());
    Ok(bytes)
}
