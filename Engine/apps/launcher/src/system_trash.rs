use std::path::Path;

use ssx_core::text::{PATH_CHARS, located, message, shown_max};

pub fn delete(path: &Path) -> Result<(), String> {
    trash::delete(path).map_err(|e| reason(&e))
}

pub fn reason(e: &trash::Error) -> String {
    let path = |p: &Path| p.to_string_lossy().into_owned();
    match e {
        trash::Error::Unknown { description } => message(description).to_string(),
        trash::Error::Os { code: _, description } => {
            message(description.strip_prefix("windows error: ").unwrap_or(description)).to_string()
        }
        #[cfg(all(unix, not(target_os = "macos"), not(target_os = "ios"), not(target_os = "android")))]
        trash::Error::FileSystem { path: p, source } => located(&path(p), source).to_string(),
        trash::Error::TargetedRoot => "a drive's or the system's root folder does not go to the trash".to_string(),
        trash::Error::CouldNotAccess { target } => {
            format!("{} is not there, or this program may not open it", shown_max(target, PATH_CHARS))
        }
        trash::Error::CanonicalizePath { original } => {
            located(&path(original), "its full path cannot be found").to_string()
        }
        trash::Error::ConvertOsString { original } => {
            format!(
                "the name {} is not text the system's trash takes",
                shown_max(&original.to_string_lossy(), PATH_CHARS)
            )
        }
        trash::Error::RestoreCollision { path: p, .. } | trash::Error::RestoreTwins { path: p, .. } => {
            located(&path(p), "it could not be restored from the trash").to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_is_a_sentence_with_the_systems_words() {
        #[cfg(all(unix, not(target_os = "macos"), not(target_os = "ios"), not(target_os = "android")))]
        {
            let e = trash::Error::FileSystem {
                path: "/home/p/.local/share/Trash".into(),
                source: std::io::Error::from_raw_os_error(20),
            };
            let why = reason(&e);
            assert!(why.starts_with("/home/p/.local/share/Trash: Not a directory (os error 20)"), "{why}");
            assert!(!why.contains("FileSystem") && !why.contains("kind:"), "{why}");
        }
        let e =
            trash::Error::Os { code: -2147024891, description: "windows error: Access is denied. (0x80070005)".into() };
        assert_eq!(reason(&e), "Access is denied. (0x80070005)");
        let e = trash::Error::Unknown { description: "Neither '/proc/mounts' nor '/etc/mtab' could be opened.".into() };
        assert_eq!(reason(&e), "Neither '/proc/mounts' nor '/etc/mtab' could be opened.");
        let e = trash::Error::CouldNotAccess { target: "/x/y".into() };
        assert_eq!(reason(&e), "/x/y is not there, or this program may not open it");
        let e = trash::Error::CanonicalizePath { original: "/x/a\u{1b}[2Jb".into() };
        let why = reason(&e);
        assert!(!why.contains('\u{1b}') && why.ends_with(": its full path cannot be found"), "{why}");
    }
}
