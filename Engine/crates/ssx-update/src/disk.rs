use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest as _, Sha256};

use crate::list::Object;
use crate::path::{FilePath, below};
use crate::types::{Hash, Platform};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    root: PathBuf,
    platform: Platform,
}

impl Folder {
    pub fn new(root: impl Into<PathBuf>, platform: Platform) -> Self {
        Self { root: root.into(), platform }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn platform(&self) -> Platform {
        self.platform
    }

    pub fn at(&self, path: &FilePath) -> PathBuf {
        path.under(&self.root)
    }

    pub fn launcher(&self) -> PathBuf {
        self.root.join(self.platform.launcher())
    }

    pub fn install(&self) -> PathBuf {
        self.root.join("install.json")
    }

    pub fn update(&self) -> PathBuf {
        self.root.join("update")
    }

    pub fn lock(&self) -> PathBuf {
        self.update().join("lock")
    }

    pub fn state(&self) -> PathBuf {
        self.update().join("state.json")
    }

    pub fn installed(&self) -> PathBuf {
        self.update().join("installed.json")
    }

    pub fn journal(&self) -> PathBuf {
        self.update().join("journal")
    }

    pub fn kept(&self) -> PathBuf {
        self.update().join("kept")
    }

    pub fn objects(&self) -> PathBuf {
        self.update().join("objects")
    }

    pub fn failed(&self, patch: &Object) -> PathBuf {
        self.objects().join(format!("{}.failed", patch.name()))
    }

    pub fn stage(&self) -> PathBuf {
        self.update().join("stage")
    }

    pub fn helper(&self) -> PathBuf {
        self.update().join("helper")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    Nothing,
    File(u64),
    Folder,
    Other,
}

pub fn look(path: &Path) -> io::Result<Found> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Ok(Found::Other),
        Ok(meta) if meta.is_dir() => Ok(Found::Folder),
        Ok(meta) if meta.is_file() => Ok(Found::File(meta.len())),
        Ok(_) => Ok(Found::Other),
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => Ok(Found::Nothing),
        Err(e) => Err(named(path, e)),
    }
}

pub fn hash(path: &Path) -> io::Result<Option<Hash>> {
    let opened = || -> io::Result<Option<File>> {
        match ssx_files::open_plain(path) {
            Ok(file) => Ok(file),
            Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => Ok(None),
            Err(e) => Err(system(e)),
        }
    };
    let Some(mut file) = opened()? else { return Ok(None) };
    let (mut digest, mut buffer) = (Sha256::new(), vec![0; 1 << 20]);
    loop {
        match file.read(&mut buffer) {
            Ok(0) => return Ok(Some(Hash(digest.finalize().into()))),
            Ok(read) => digest.update(&buffer[..read]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(named(path, e)),
        }
    }
}

pub fn bytes(path: &Path, limit: u64) -> io::Result<Option<Vec<u8>>> {
    let file = match ssx_files::open_plain(path) {
        Ok(Some(file)) => file,
        Ok(None) => return Err(named(path, io::Error::new(io::ErrorKind::InvalidInput, "not a plain file"))),
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => return Ok(None),
        Err(e) => return Err(system(e)),
    };
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).map_err(|e| named(path, e))?;
    if bytes.len() as u64 > limit {
        return Err(named(path, io::Error::new(io::ErrorKind::InvalidData, format!("larger than {limit} bytes"))));
    }
    Ok(Some(bytes))
}

pub fn may_run(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::symlink_metadata(path).is_ok_and(|meta| meta.permissions().mode() & 0o111 == 0o111)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        true
    }
}

pub fn plain_folders(root: &Path, path: &FilePath) -> io::Result<Result<(), PathBuf>> {
    for folder in path.folders() {
        let folder = below(root, folder);
        match look(&folder)? {
            Found::Folder => {}
            Found::Nothing | Found::File(_) => return Ok(Ok(())),
            Found::Other => return Ok(Err(folder)),
        }
    }
    Ok(Ok(()))
}

fn system(error: ssx_files::Error) -> io::Error {
    let path = error.path().to_path_buf();
    named(&path, error.into_io())
}

pub(crate) fn named(path: &Path, error: io::Error) -> io::Error {
    let shown = ssx_core::text::shown_max(&path.display().to_string(), 400).to_string();
    match error.raw_os_error() {
        Some(code) => io::Error::new(error.kind(), Named { shown, code, error }),
        None => io::Error::new(error.kind(), format!("{shown}: {error}")),
    }
}

#[derive(Debug)]
struct Named {
    shown: String,
    code: i32,
    error: io::Error,
}

impl std::fmt::Display for Named {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.shown, self.error)
    }
}

impl std::error::Error for Named {}

fn code(error: &io::Error) -> Option<i32> {
    let named = || error.get_ref()?.downcast_ref::<Named>().map(|named| named.code);
    error.raw_os_error().or_else(named)
}

fn is_folder_link(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTypeExt as _;
        std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink_dir())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        false
    }
}

pub trait Files {
    fn move_new(&self, from: &Path, to: &Path) -> io::Result<()>;
    fn move_over(&self, from: &Path, to: &Path) -> io::Result<()>;
    fn copy_new(&self, from: &Path, to: &Path) -> io::Result<()>;
    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;
    fn remove(&self, path: &Path) -> io::Result<()>;
    fn make_folder(&self, path: &Path) -> io::Result<()>;
    fn remove_folder(&self, path: &Path) -> io::Result<bool>;
    fn runs(&self, path: &Path) -> bool;
    fn held(&self, error: &io::Error) -> bool;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Real;

impl Files for Real {
    fn move_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        ssx_files::rename_new(from, to).map_err(system)
    }

    fn move_over(&self, from: &Path, to: &Path) -> io::Result<()> {
        ssx_files::rename_over(from, to).map_err(system)
    }

    fn copy_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        ssx_files::copy_new(from, to).map_err(system)
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        ssx_files::replace(path, bytes, &ssx_files::Options::new()).map_err(system)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        let removed = if is_folder_link(path) { std::fs::remove_dir(path) } else { std::fs::remove_file(path) };
        match removed {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(named(path, e)),
            _ => Ok(()),
        }
    }

    fn make_folder(&self, path: &Path) -> io::Result<()> {
        ssx_files::create_dir_all(path).map_err(system)
    }

    fn remove_folder(&self, path: &Path) -> io::Result<bool> {
        match std::fs::remove_dir(path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::DirectoryNotEmpty => Ok(false),
            Err(e) => Err(named(path, e)),
        }
    }

    fn runs(&self, path: &Path) -> bool {
        match std::fs::OpenOptions::new().write(true).open(path) {
            Err(e) if cfg!(windows) => self.held(&e),
            Err(e) => e.kind() == io::ErrorKind::ExecutableFileBusy,
            Ok(_) => false,
        }
    }

    fn held(&self, error: &io::Error) -> bool {
        cfg!(windows) && matches!(code(error), Some(5 | 32 | 33))
    }
}

#[derive(Clone, Copy)]
pub struct Patient<'a> {
    pub files: &'a dyn Files,
    pub pause: Duration,
}

// PORT(choice): 30 tries, 100 ms apart (as today's updater 20): a scanner that looks at a new program of 350 MB holds
// it for a second or two; after three seconds the update is undone and the player can try again. The console's files
// were on a disc.
const TRIES: u32 = 30;

impl<'a> Patient<'a> {
    pub fn new(files: &'a dyn Files) -> Self {
        Self { files, pause: Duration::from_millis(100) }
    }

    pub fn run<T>(&self, operation: impl Fn(&dyn Files) -> io::Result<T>) -> io::Result<T> {
        for _ in 1..TRIES {
            match operation(self.files) {
                Err(e) if self.files.held(&e) => std::thread::sleep(self.pause),
                done => return done,
            }
        }
        operation(self.files)
    }

    pub fn remove_tree(&self, path: &Path) -> io::Result<()> {
        match look(path)? {
            Found::Nothing => return Ok(()),
            Found::Folder => {}
            Found::File(_) | Found::Other => return self.run(|f| f.remove(path)),
        }
        for entry in std::fs::read_dir(path).map_err(|e| named(path, e))? {
            self.remove_tree(&entry.map_err(|e| named(path, e))?.path())?;
        }
        self.run(|f| f.remove_folder(path)).map(drop)
    }

    pub fn remove_empty<'b>(&self, root: &Path, folders: impl Iterator<Item = &'b str>) -> io::Result<()> {
        let mut folders: Vec<&str> = folders.collect();
        folders.sort_unstable_by_key(|f| std::cmp::Reverse((f.matches('/').count(), *f)));
        folders.dedup();
        for folder in folders {
            let folder = below(root, folder);
            if look(&folder)? == Found::Folder {
                self.run(|f| f.remove_folder(&folder))?;
            }
        }
        Ok(())
    }
}
