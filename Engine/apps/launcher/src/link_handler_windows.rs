use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_SZ, RRF_RT_REG_SZ, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
};

use super::{Handler, Status, another_copy, another_program};

fn keys(links: &Handler) -> (String, String) {
    let key = format!(r"Software\Classes\{}", links.scheme);
    let command = format!(r"{key}\shell\open\command");
    (key, command)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn command(links: &Handler, exe: &Path) -> String {
    format!("\"{}\" {}", exe.display(), links.words.1)
}

fn launcher_of(links: &Handler, command: &str) -> Option<PathBuf> {
    let path = command.strip_prefix('"')?.strip_suffix(links.words.1)?.strip_suffix("\" ")?;
    Some(PathBuf::from(path)).filter(|path| path.is_absolute() && !path.to_string_lossy().contains('"'))
}

fn read(hive: HKEY, key: &str, name: &str) -> Result<Option<String>, String> {
    let (key, name) = (wide(key), wide(name));
    let mut buf = vec![0u16; 2048];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            hive,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    match r {
        ERROR_SUCCESS => {
            let n = (size as usize / 2).min(buf.len());
            Ok(Some(String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_string()))
        }
        ERROR_FILE_NOT_FOUND => Ok(None),
        e => Err(format!("reading the registry's {}: error {e}", String::from_utf16_lossy(&key[..key.len() - 1]))),
    }
}

fn write(key: &str, name: &str, value: &str) -> Result<(), String> {
    let (k, n, v) = (wide(key), wide(name), wide(value));
    let r = unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr(), REG_SZ, v.as_ptr().cast(), (v.len() * 2) as u32)
    };
    if r == ERROR_SUCCESS { Ok(()) } else { Err(format!("writing HKCU\\{key} {name:?}: error {r}")) }
}

pub fn status(links: &Handler, exe: &Path) -> Status {
    found(links, exe).unwrap_or_else(Status::Unavailable)
}

fn found(links: &Handler, exe: &Path) -> Result<Status, String> {
    let picked = format!(r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\{}\UserChoice", links.scheme);
    if let Some(program) = read(HKEY_CURRENT_USER, &picked, "ProgId")?
        && !program.eq_ignore_ascii_case(links.scheme)
    {
        return Ok(Status::Other(another_program(&program)));
    }
    let key = keys(links).1;
    if let Some(theirs) = read(HKEY_CURRENT_USER, &key, "")? {
        return Ok(match launcher_of(links, &theirs) {
            _ if theirs == command(links, exe) => Status::Ours,
            Some(launcher) => another_copy(&launcher),
            None => Status::Other(another_program(&theirs)),
        });
    }
    if let Some(class) = read(HKEY_CURRENT_USER, &key, "DelegateExecute")? {
        return Ok(Status::Other(another_program(&class)));
    }
    for name in ["", "DelegateExecute"] {
        if let Some(theirs) = read(HKEY_LOCAL_MACHINE, &key, name)? {
            return Ok(Status::Other(another_program(&theirs)));
        }
    }
    Ok(Status::None)
}

pub fn register(links: &Handler, exe: &Path) -> Result<String, String> {
    let ((key, command_key), command) = (keys(links), command(links, exe));
    write(&key, "", &format!("URL:{}", links.title))?;
    write(&key, "URL Protocol", "")?;
    write(&command_key, "", &command)?;
    Ok(format!("wrote HKCU\\{key} (URL Protocol) with the command {command}"))
}

pub fn unregister(links: &Handler, exe: &Path) -> Result<String, String> {
    match status(links, exe) {
        Status::Ours => {}
        Status::None => return Ok("nothing to remove".into()),
        Status::Copy(at) => {
            return Err(format!("the launcher at {at} opens the {}: links: left as it is", links.scheme));
        }
        Status::Other(c) => return Err(format!("{c} opens the {}: links: left as it is", links.scheme)),
        Status::Unavailable(e) => return Err(e),
    }
    let key = keys(links).0;
    let k = wide(&key);
    let r = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, k.as_ptr()) };
    if r == ERROR_SUCCESS {
        Ok(format!("deleted HKCU\\{key}"))
    } else {
        Err(format!("deleting HKCU\\{key}: error {r}"))
    }
}
