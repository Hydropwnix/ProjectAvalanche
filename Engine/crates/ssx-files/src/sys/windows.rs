pub mod owner;

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use windows_sys::Win32::Foundation::{
    ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_LOCK_VIOLATION, ERROR_NOT_LOCKED, ERROR_NOT_SUPPORTED,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_ID_128, FILE_ID_INFO, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FILE_WRITE_ATTRIBUTES, FileIdInfo, GetDiskFreeSpaceExW, GetFileInformationByHandleEx, LOCKFILE_EXCLUSIVE_LOCK,
    LOCKFILE_FAIL_IMMEDIATELY, LockFileEx, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    READ_CONTROL, UnlockFile,
};
use windows_sys::Win32::System::IO::{OVERLAPPED, OVERLAPPED_0, OVERLAPPED_0_0};

const WRITERS_BYTE: u64 = 1 << 62;

pub fn try_lock_writers(file: &File) -> Result<(), TryLockError> {
    let mut at = OVERLAPPED {
        Anonymous: OVERLAPPED_0 {
            Anonymous: OVERLAPPED_0_0 { Offset: WRITERS_BYTE as u32, OffsetHigh: (WRITERS_BYTE >> 32) as u32 },
        },
        ..Default::default()
    };
    let flags = LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY;
    if unsafe { LockFileEx(file.as_raw_handle(), flags, 0, 1, 0, &mut at) } != 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    if e.raw_os_error() == Some(ERROR_LOCK_VIOLATION as i32) {
        Err(TryLockError::WouldBlock)
    } else {
        Err(TryLockError::Error(e))
    }
}

pub fn unlock_writers(file: &File) -> io::Result<()> {
    if unsafe { UnlockFile(file.as_raw_handle(), WRITERS_BYTE as u32, (WRITERS_BYTE >> 32) as u32, 1, 0) } != 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    if e.raw_os_error() == Some(ERROR_NOT_LOCKED as i32) { Ok(()) } else { Err(e) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileId(u64, [u8; 16]);

pub fn id(file: &File) -> io::Result<FileId> {
    let mut info = FILE_ID_INFO { VolumeSerialNumber: 0, FileId: FILE_ID_128 { Identifier: [0; 16] } };
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&raw mut info).cast(),
            std::mem::size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(FileId(info.VolumeSerialNumber, info.FileId.Identifier))
}

pub const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
pub const NO_FOLLOW: u32 = FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS;

pub fn is_regular(file: &File) -> io::Result<bool> {
    let a = file.metadata()?.file_attributes();
    Ok(a & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) == 0)
}

pub fn create_new(path: &Path, mode: u32) -> io::Result<File> {
    if owner::wanted(mode) {
        return owner::create(path);
    }
    OpenOptions::new().read(true).write(true).create_new(true).open(path)
}

pub fn open_regular(path: &Path) -> io::Result<Option<File>> {
    let file = OpenOptions::new().read(true).share_mode(SHARE_ALL).custom_flags(NO_FOLLOW).open(path)?;
    Ok(is_regular(&file)?.then_some(file))
}

pub fn set_modified_regular(path: &Path, time: std::time::SystemTime) -> io::Result<bool> {
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES)
        .share_mode(SHARE_ALL)
        .custom_flags(NO_FOLLOW)
        .open(path)?;
    if !is_regular(&file)? {
        return Ok(false);
    }
    file.set_modified(time)?;
    Ok(true)
}

pub fn id_of(path: &Path) -> io::Result<Option<FileId>> {
    let file = match OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(SHARE_ALL)
        .custom_flags(NO_FOLLOW)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if !is_regular(&file)? {
        return Ok(None);
    }
    id(&file).map(Some)
}

pub fn mode_of(path: &Path) -> Option<u32> {
    let file = OpenOptions::new()
        .access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES)
        .share_mode(SHARE_ALL)
        .custom_flags(NO_FOLLOW)
        .open(path)
        .ok()?;
    mode_of_file(&file)
}

pub fn mode_of_file(file: &File) -> Option<u32> {
    if !is_regular(file).ok()? {
        return None;
    }
    let kept = owner::dacl(file).ok()?.keeps_to(&owner::trustees().ok()?);
    kept.then_some(owner::MODE)
}

fn verbatim(path: &Path) -> io::Result<Vec<u16>> {
    let abs = std::path::absolute(path)?;
    let wide: Vec<u16> = abs.as_os_str().encode_wide().collect();
    let prefix = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    let mut out = if wide.starts_with(&prefix(r"\\?\")) || wide.starts_with(&prefix(r"\\.\")) {
        wide
    } else if let Some(unc) = wide.strip_prefix(prefix(r"\\").as_slice()) {
        [prefix(r"\\?\UNC\"), unc.to_vec()].concat()
    } else {
        [prefix(r"\\?\"), wide].concat()
    };
    if out.contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "a NUL in the path"));
    }
    out.push(0);
    Ok(out)
}

fn move_file(from: &Path, to: &Path, flags: u32) -> io::Result<()> {
    let (f, t) = (verbatim(from)?, verbatim(to)?);
    if unsafe { MoveFileExW(f.as_ptr(), t.as_ptr(), flags) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn rename_replace(from: &Path, to: &Path) -> io::Result<()> {
    match posix_replace(from, to) {
        // TODO(guess): a Windows or a file system without the POSIX rename answers with one of the three errors std's
        // POSIX delete falls back on (std library/std/src/sys/fs/windows.rs `delete`: ERROR_INVALID_PARAMETER,
        // ERROR_NOT_SUPPORTED, ERROR_INVALID_FUNCTION; documented there for the delete, not for the rename); settle:
        // the error of FileRenameInfoEx with FILE_RENAME_FLAG_POSIX_SEMANTICS on FAT32, exFAT and an SMB share.
        Err(e)
            if [ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED, ERROR_INVALID_FUNCTION]
                .iter()
                .any(|&code| e.raw_os_error() == Some(code as i32)) =>
        {
            move_file(from, to, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)
        }
        r => r,
    }
}

// TODO(guess): the rename through a write-through handle (every replace's first way) is taken to be on the disk when it
// returns, as MOVEFILE_WRITE_THROUGH's is (ReactOS's MoveFileWithProgressW opens its source with FILE_WRITE_THROUGH and
// renames through that handle; Microsoft documents write-through for writes only); settle: Microsoft documentation of
// write-through for FileRenameInfoEx, or a power-cut test on NTFS.
fn posix_replace(from: &Path, to: &Path) -> io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_FLAG_WRITE_THROUGH, FILE_RENAME_INFO, FileRenameInfoEx, SYNCHRONIZE, SetFileInformationByHandle,
    };
    use windows_sys::Win32::System::WindowsProgramming::{
        FILE_RENAME_FLAG_POSIX_SEMANTICS, FILE_RENAME_FLAG_REPLACE_IF_EXISTS,
    };
    let file = OpenOptions::new()
        .access_mode(DELETE | SYNCHRONIZE)
        .share_mode(SHARE_ALL)
        .custom_flags(NO_FOLLOW | FILE_FLAG_WRITE_THROUGH)
        .open(from)?;
    let name = verbatim(to)?;
    let name = &name[..name.len() - 1];
    let name_bytes = u32::try_from(name.len() * 2)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "a path too long to rename"))?;
    let offset = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
    let size = (offset + name.len() * 2 + 2).max(std::mem::size_of::<FILE_RENAME_INFO>());
    let mut buf = vec![0u64; size.div_ceil(8)];
    let info = buf.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    unsafe {
        (&raw mut (*info).Anonymous.Flags).write(FILE_RENAME_FLAG_REPLACE_IF_EXISTS | FILE_RENAME_FLAG_POSIX_SEMANTICS);
        (&raw mut (*info).FileNameLength).write(name_bytes);
        std::ptr::copy_nonoverlapping(name.as_ptr(), (&raw mut (*info).FileName).cast::<u16>(), name.len());
    }
    let ok =
        unsafe { SetFileInformationByHandle(file.as_raw_handle(), FileRenameInfoEx, buf.as_ptr().cast(), size as u32) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    move_file(from, to, MOVEFILE_WRITE_THROUGH)
}

// TODO(guess): with no folder sync, a name made in a folder (a file of an installed folder, a new folder of the
// setup) is taken as durable once a write-through rename after it returns (NTFS keeps one metadata log, written in
// order); settle: a power-cut test on NTFS, or Microsoft documentation of the order NTFS commits its log records in.
pub fn sync_folder(_dir: &Path) -> io::Result<()> {
    Ok(())
}

pub fn sync_file(path: &Path) -> io::Result<()> {
    OpenOptions::new()
        .write(true)
        .share_mode(SHARE_ALL)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?
        .sync_all()
}

#[cfg(feature = "cap-std")]
pub fn rename_noreplace_in(dir: &impl AsRawHandle, from: &std::ffi::OsStr, to: &std::ffi::OsStr) -> io::Result<()> {
    let base = handle_path(dir)?;
    rename_noreplace(&base.join(from), &base.join(to))
}

#[cfg(feature = "cap-std")]
pub fn handle_path(handle: &impl AsRawHandle) -> io::Result<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_NAME_NORMALIZED, GetFinalPathNameByHandleW, VOLUME_NAME_DOS};
    let mut buf = vec![0u16; 512];
    loop {
        let n = unsafe {
            GetFinalPathNameByHandleW(
                handle.as_raw_handle(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                FILE_NAME_NORMALIZED | VOLUME_NAME_DOS,
            )
        } as usize;
        if n == 0 {
            return Err(io::Error::last_os_error());
        }
        if n < buf.len() {
            buf.truncate(n);
            return Ok(std::ffi::OsString::from_wide(&buf).into());
        }
        if n > 32_768 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "a folder path longer than 32 767 characters"));
        }
        buf = vec![0u16; n];
    }
}

pub fn free_space(path: &Path) -> io::Result<u64> {
    let (path, mut free) = (verbatim(path)?, 0u64);
    if unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(free)
}
