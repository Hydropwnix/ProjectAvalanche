use std::ffi::OsStr;
use std::path::Path;
use std::sync::OnceLock;

use crate::layout::Layout;

pub const RECOMPLAUNCHER_ENV: &str = "RECOMPLAUNCHER";
pub const RECOMPLAUNCHER_FOLDER: &str = "recompdata";

pub fn recomplauncher_marks(env: Option<&OsStr>, program_dir: Option<&Path>) -> bool {
    env.is_some_and(|v| v == "1")
        || program_dir.is_some_and(|d| std::fs::symlink_metadata(d.join(RECOMPLAUNCHER_FOLDER)).is_ok())
}

pub fn managed_by_recomplauncher() -> bool {
    static MANAGED: OnceLock<bool> = OnceLock::new();
    *MANAGED.get_or_init(|| {
        let root = Layout::this().as_ref().ok().map(Layout::root);
        recomplauncher_marks(std::env::var_os(RECOMPLAUNCHER_ENV).as_deref(), root)
    })
}

pub fn update_hint() -> &'static str {
    if managed_by_recomplauncher() {
        "update Project Avalanche in RecompLauncher"
    } else {
        "update Project Avalanche in the launcher (Extras, Updates)"
    }
}

pub fn protocol_hint(server: u32, ours: u32) -> String {
    if server > ours {
        format!("this game is older than the server: {}", update_hint())
    } else {
        "the server runs an older version of Project Avalanche".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marks() {
        let dir = std::env::temp_dir().join(format!("ssx-core-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!recomplauncher_marks(None, Some(&dir)));
        assert!(!recomplauncher_marks(Some(OsStr::new("0")), None));
        assert!(!recomplauncher_marks(Some(OsStr::new("")), None));
        assert!(recomplauncher_marks(Some(OsStr::new("1")), None));
        std::fs::create_dir(dir.join(RECOMPLAUNCHER_FOLDER)).unwrap();
        assert!(recomplauncher_marks(None, Some(&dir)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn who_updates_for_a_protocol() {
        assert!(protocol_hint(15, 14).starts_with("this game is older than the server: update Project Avalanche"));
        assert_eq!(protocol_hint(13, 14), "the server runs an older version of Project Avalanche");
    }
}
