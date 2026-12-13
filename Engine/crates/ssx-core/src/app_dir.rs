//! The game's own data folder (settings, saves, mods and the mods' files): %LOCALAPPDATA%\Project Avalanche on
//! Windows, ~/Library/Application Support/Project Avalanche on macOS, $XDG_DATA_HOME/project-avalanche (else
//! ~/.local/share/project-avalanche) on Linux; PROJECT_AVALANCHE_HOME overrides it. ssx-assets' `setup::app_dir`
//! is this one.
use std::path::PathBuf;

pub fn app_dir() -> PathBuf {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(home) = env("PROJECT_AVALANCHE_HOME") {
        return home;
    }
    if cfg!(windows) {
        let base = env("LOCALAPPDATA").or_else(|| env("USERPROFILE").map(|h| h.join("AppData").join("Local")));
        return base.unwrap_or_else(|| PathBuf::from(".")).join("Project Avalanche");
    }
    if cfg!(target_os = "macos") {
        let home = env("HOME").unwrap_or_else(|| PathBuf::from("."));
        return home.join("Library").join("Application Support").join("Project Avalanche");
    }
    let base = env("XDG_DATA_HOME").or_else(|| env("HOME").map(|h| h.join(".local").join("share")));
    base.unwrap_or_else(|| PathBuf::from(".")).join("project-avalanche")
}
