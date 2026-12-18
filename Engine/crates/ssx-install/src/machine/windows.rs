use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf, Prefix};

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::Storage::FileSystem::{
    BusTypeUsb, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW, GetVolumeInformationW,
    GetVolumeNameForVolumeMountPointW, GetVolumePathNameW,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_QUERY,
    StorageDeviceProperty,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey,
    RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows_sys::Win32::System::SystemServices::FILE_PERSISTENT_ACLS;
use windows_sys::Win32::System::WindowsProgramming::{DRIVE_RAMDISK, DRIVE_REMOTE, DRIVE_REMOVABLE};
use windows_sys::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_LocalAppData, FOLDERID_OneDrive, FOLDERID_ProgramFiles,
    FOLDERID_ProgramFilesX64, FOLDERID_ProgramFilesX86, FOLDERID_PublicDesktop, FOLDERID_PublicDocuments,
    FOLDERID_Windows, KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath,
};
use windows_sys::core::{GUID, PCWSTR};

use super::{Drive, FileSystem, Personal, Volume};
use crate::place::is_below;

const LONGEST: usize = 32_768;

fn wide(text: impl AsRef<std::ffi::OsStr>) -> Option<Vec<u16>> {
    let mut wide: Vec<u16> = text.as_ref().encode_wide().collect();
    (!wide.contains(&0)).then(|| {
        wide.push(0);
        wide
    })
}

fn until_end(text: &[u16]) -> OsString {
    OsString::from_wide(&text[..text.iter().position(|unit| *unit == 0).unwrap_or(text.len())])
}

fn drive_type(root: &[u16]) -> Drive {
    match unsafe { GetDriveTypeW(root.as_ptr()) } {
        DRIVE_REMOTE => Drive::Network,
        DRIVE_REMOVABLE => Drive::Removable,
        DRIVE_RAMDISK => Drive::Memory,
        _ => Drive::Fixed,
    }
}

pub fn drive(path: &Path) -> Drive {
    let Some(Component::Prefix(prefix)) = path.components().next() else { return Drive::Fixed };
    match prefix.kind() {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
            drive_type(&[u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0])
        }
        Prefix::UNC(..) | Prefix::VerbatimUNC(..) => Drive::Network,
        _ => Drive::Fixed,
    }
}

fn volume_root(dir: &Path) -> io::Result<Vec<u16>> {
    let path = wide(dir).ok_or(io::ErrorKind::InvalidInput)?;
    let mut root = vec![0u16; LONGEST];
    if unsafe { GetVolumePathNameW(path.as_ptr(), root.as_mut_ptr(), root.len() as u32) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(root)
}

pub fn same_volume(a: &Path, b: &Path) -> io::Result<bool> {
    let root = |dir| {
        let root = volume_root(dir)?;
        let plain = crate::place::without_mark(PathBuf::from(until_end(&root)));
        Ok::<_, io::Error>(plain.to_string_lossy().to_lowercase())
    };
    Ok(root(a)? == root(b)?)
}

pub fn volume(dir: &Path) -> io::Result<Volume> {
    let free = ssx_files::free_space(dir)?;
    let root = volume_root(dir)?;
    let (mut flags, mut name) = (0u32, [0u16; 64]);
    let known = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut flags,
            name.as_mut_ptr(),
            name.len() as u32,
        )
    };
    let kind = match until_end(&name).to_string_lossy().to_ascii_uppercase().as_str() {
        "FAT" | "FAT32" => FileSystem::Fat32,
        "EXFAT" => FileSystem::ExFat,
        _ => FileSystem::Other,
    };
    let drive = match drive_type(&root) {
        Drive::Fixed if on_usb(&root) => Drive::Removable,
        drive => drive,
    };
    let keeps_rights = known != 0 && flags & FILE_PERSISTENT_ACLS != 0;
    Ok(Volume { drive, kind, free, starts_programs: true, keeps_rights })
}

fn on_usb(root: &[u16]) -> bool {
    let mut name = [0u16; 64];
    if unsafe { GetVolumeNameForVolumeMountPointW(root.as_ptr(), name.as_mut_ptr(), name.len() as u32) } == 0 {
        return false;
    }
    let Some(last) = name.iter().position(|unit| *unit == 0).and_then(|end| end.checked_sub(1)) else { return false };
    let volume = std::fs::OpenOptions::new()
        .access_mode(0)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .open(OsString::from_wide(&name[..last]));
    let Ok(volume) = volume else { return false };
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let (mut said, mut length) = (STORAGE_DEVICE_DESCRIPTOR::default(), 0u32);
    let ok = unsafe {
        DeviceIoControl(
            volume.as_raw_handle(),
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&raw const query).cast(),
            size_of_val(&query) as u32,
            (&raw mut said).cast(),
            size_of_val(&said) as u32,
            &mut length,
            std::ptr::null_mut(),
        )
    };
    ok != 0
        && length as usize >= std::mem::offset_of!(STORAGE_DEVICE_DESCRIPTOR, RawPropertiesLength)
        && said.BusType == BusTypeUsb
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    let mut path = std::ptr::null_mut();
    let hr = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY as u32, std::ptr::null_mut(), &mut path) };
    let found = (hr >= 0 && !path.is_null()).then(|| {
        let mut length = 0;
        while length < LONGEST && unsafe { *path.add(length) } != 0 {
            length += 1;
        }
        PathBuf::from(OsString::from_wide(unsafe { std::slice::from_raw_parts(path, length) }))
    });
    unsafe { CoTaskMemFree(path.cast()) };
    found.filter(|path| path.is_absolute())
}

pub fn system_folders() -> Vec<PathBuf> {
    [FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX64, FOLDERID_ProgramFilesX86, FOLDERID_Windows]
        .iter()
        .filter_map(known_folder)
        .collect()
}

pub fn personal_folders() -> Vec<(Personal, PathBuf)> {
    let folders = [
        (Personal::Desktop, FOLDERID_Desktop),
        (Personal::Desktop, FOLDERID_PublicDesktop),
        (Personal::Documents, FOLDERID_Documents),
        (Personal::Documents, FOLDERID_PublicDocuments),
    ];
    folders.into_iter().filter_map(|(what, id)| Some((what, known_folder(&id)?))).collect()
}

pub fn player_folder() -> Option<PathBuf> {
    Some(known_folder(&FOLDERID_LocalAppData)?.join("Project Avalanche"))
}

pub fn synced(dir: &Path) -> bool {
    in_a_sync_root(dir) || one_drives().iter().any(|root| is_below(dir, root))
}

fn in_a_sync_root(dir: &Path) -> bool {
    type Ask = unsafe extern "system" fn(PCWSTR, i32, *mut core::ffi::c_void, u32, *mut u32) -> i32;
    const BASIC: i32 = 0;
    if system_function("ntdll.dll", c"wine_get_version").is_some() {
        return false;
    }
    let (Some(path), Some(ask)) = (wide(dir), system_function("cldapi.dll", c"CfGetSyncRootInfoByPath")) else {
        return false;
    };
    let ask = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, Ask>(ask) };
    let (mut id, mut length) = (0i64, 0u32);
    unsafe { ask(path.as_ptr(), BASIC, (&raw mut id).cast(), size_of_val(&id) as u32, &mut length) >= 0 }
}

fn system_function(library: &str, name: &std::ffi::CStr) -> Option<unsafe extern "system" fn() -> isize> {
    let library = wide(library)?;
    let library = unsafe { LoadLibraryExW(library.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if library.is_null() {
        return None;
    }
    unsafe { GetProcAddress(library, name.as_ptr().cast()) }
}

fn one_drives() -> Vec<PathBuf> {
    let keys = [
        (r"Software\Microsoft\OneDrive\Accounts", "UserFolder"),
        (r"Software\SyncEngines\Providers\OneDrive", "MountPoint"),
    ];
    let written = keys.into_iter().flat_map(|(key, value)| below_key(key, value));
    let roots = known_folder(&FOLDERID_OneDrive).into_iter().chain(written);
    roots
        .filter(|root| root.is_absolute() && root.parent().is_some())
        .filter_map(|r| crate::place::resolve(&r).ok())
        .collect()
}

fn text_value(key: HKEY, name: &[u16], value: &[u16]) -> Option<OsString> {
    let mut text = vec![0u16; 4096];
    let mut bytes = (text.len() * 2) as u32;
    let read = unsafe {
        RegGetValueW(
            key,
            name.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            text.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    (read == ERROR_SUCCESS).then(|| until_end(&text))
}

pub fn link_handler_folder() -> Option<PathBuf> {
    let key = wide(r"Software\Classes\avalanche\shell\open\command")?;
    let command = text_value(HKEY_CURRENT_USER, &key, &[0])?.into_string().ok()?;
    let program = Path::new(command.strip_prefix('"')?.split('"').next()?);
    program.parent().filter(|dir| dir.is_absolute()).map(Path::to_path_buf)
}

pub fn listed(key: &str) -> Option<crate::listed::Listed> {
    let key = wide(key)?;
    let text = |name: &str| wide(name).and_then(|name| text_value(HKEY_CURRENT_USER, &key, &name));
    let folder = text("InstallLocation")?;
    let name = wide("EstimatedSize")?;
    let mut kilobytes = 0u32;
    let mut bytes = 4u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut kilobytes as *mut u32).cast(),
            &mut bytes,
        )
    };
    let kilobytes = (read == ERROR_SUCCESS).then_some(kilobytes);
    Some(crate::listed::Listed { folder, version: text("DisplayVersion"), kilobytes })
}

pub fn set_listed(key: &str, version: &str, kilobytes: u32) -> io::Result<()> {
    let refused = || io::Error::from(io::ErrorKind::InvalidInput);
    let (key, version) = (wide(key).ok_or_else(refused)?, wide(version).ok_or_else(refused)?);
    let (name, size) = (wide("DisplayVersion").ok_or_else(refused)?, wide("EstimatedSize").ok_or_else(refused)?);
    let mut open: HKEY = std::ptr::null_mut();
    let opened = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, KEY_SET_VALUE, &mut open) };
    if opened != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(opened as i32));
    }
    let text_bytes = u32::try_from(version.len() * 2).map_err(|_| refused())?;
    let mut done = unsafe { RegSetValueExW(open, name.as_ptr(), 0, REG_SZ, version.as_ptr().cast(), text_bytes) };
    if done == ERROR_SUCCESS {
        done = unsafe { RegSetValueExW(open, size.as_ptr(), 0, REG_DWORD, (&kilobytes as *const u32).cast(), 4) };
    }
    unsafe { RegCloseKey(open) };
    match done {
        ERROR_SUCCESS => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

fn below_key(key: &str, value: &str) -> Vec<PathBuf> {
    let (Some(key), Some(value)) = (wide(key), wide(value)) else { return Vec::new() };
    let mut open: HKEY = std::ptr::null_mut();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, KEY_READ, &mut open) } != ERROR_SUCCESS {
        return Vec::new();
    }
    let mut found = Vec::new();
    for index in 0..1024 {
        let mut name = [0u16; 256];
        let mut length = name.len() as u32;
        let next = unsafe {
            RegEnumKeyExW(
                open,
                index,
                name.as_mut_ptr(),
                &mut length,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if next != ERROR_SUCCESS {
            break;
        }
        found.extend(text_value(open, &name, &value).map(PathBuf::from));
    }
    unsafe { RegCloseKey(open) };
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computers_folders_are_known() {
        let system = system_folders();
        let windows = std::env::var_os("SystemRoot").map(PathBuf::from).expect("every Windows has one");
        assert!(system.iter().any(|dir| is_below(&windows, dir)), "{system:?}");
        assert!(system.len() >= 2 && system.iter().all(|dir| dir.is_absolute()), "{system:?}");
        let personal = personal_folders();
        assert!(personal.iter().any(|(what, _)| *what == Personal::Desktop), "{personal:?}");
        assert!(personal.iter().any(|(what, _)| *what == Personal::Documents), "{personal:?}");
        assert!(player_folder().is_some_and(|dir| dir.ends_with("Project Avalanche")));
    }

    #[test]
    fn this_computers_volume_reads() {
        let here = volume(&std::env::temp_dir()).unwrap();
        assert!(here.free > 0 && here.starts_programs);
        assert!(volume(Path::new(r"C:\nothing\here")).is_err());
        assert_eq!(drive(Path::new(r"\\server\share\a")), Drive::Network);
        assert_eq!(drive(Path::new(r"\\?\UNC\server\share\a")), Drive::Network);
    }

    #[test]
    fn a_path_with_an_end_inside() {
        assert!(wide("a\0b").is_none());
        assert!(volume(Path::new("C:\\a\0b")).is_err());
        assert!(!in_a_sync_root(Path::new("C:\\a\0b")));
    }
}
