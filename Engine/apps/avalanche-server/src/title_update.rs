use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::prelude::Resource;
use ssx_assets::content::title_update::{self as tu, TuSet};
use ssx_net_proto::TitleUpdate;

use crate::config::Config;

// PORT(choice): the default folder is `Title Updates` below `--data` (the game's `DLC/Title Updates` name), used when
// it exists (no folder: no title update); a configured folder must exist. The console's title updates were installed
// by the system, and Xbox Live required the newest before a session (the service's rule; not decoded).
pub const DEFAULT_FOLDER: &str = tu::TU_DIR;

#[derive(Clone, Debug)]
pub struct ServerTitleUpdate {
    pub state: Option<TitleUpdate>,
    pub set: Option<Arc<TuSet>>,
    pub folder: PathBuf,
}

#[derive(Resource, Clone, Copy, Debug)]
pub struct Stated(pub Option<TitleUpdate>);

pub fn folder(config: &Config, data_dir: &Path) -> (PathBuf, bool) {
    match &config.title_update {
        Some(p) if p.is_absolute() => (p.clone(), true),
        Some(p) => (data_dir.join(p), true),
        None => (data_dir.join(DEFAULT_FOLDER), false),
    }
}

pub fn load(config: &Config, data_dir: &Path, rules: &Path) -> Result<ServerTitleUpdate, String> {
    let (folder, configured) = folder(config, data_dir);
    let at = |e: String| format!("[data] title_update {}: {e}", folder.display());
    match std::fs::symlink_metadata(&folder) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => return Err(at("not a folder".into())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !configured => {
            return Ok(ServerTitleUpdate { state: None, set: None, folder });
        }
        Err(e) => return Err(at(e.to_string())),
    }
    let header = tu::retail_header(rules);
    let set = TuSet::load(&folder, header.as_deref());
    let problems = tu::problems(&set);
    if !problems.is_empty() {
        return Err(at(problems.join("; ")));
    }
    let state = match set.mounted() {
        None => None,
        Some(entry) => {
            let id = tu::verify_installed(entry).map_err(at)?;
            Some(TitleUpdate::new(entry.target_version, id).map_err(|e| at(e.to_string()))?)
        }
    };
    Ok(ServerTitleUpdate { state, set: Some(Arc::new(set)), folder })
}

impl ServerTitleUpdate {
    pub fn none(folder: PathBuf) -> Self {
        Self { state: None, set: None, folder }
    }

    pub fn mount(&self) {
        if let Some(set) = &self.set {
            tu::set_active(Arc::clone(set));
        }
        ssx_assets::data_roots::set_title_update(self.set.as_ref().and_then(|s| s.mounted_mount()));
    }

    pub fn lines(&self) -> Vec<String> {
        let mut out = vec![match (&self.state, &self.set) {
            (Some(t), Some(set)) => format!(
                "title update: the session plays with {} from {} (every player needs it)",
                t.label(),
                set.mounted().map_or_else(|| self.folder.display().to_string(), |e| e.root.display().to_string())
            ),
            (Some(t), None) => format!("title update: the session plays with {} (stated)", t.label()),
            (None, Some(_)) => format!(
                "title update: none applies from {} (the session plays without one; so must every player)",
                self.folder.display()
            ),
            (None, None) => format!(
                "title update: none ({} does not exist; the session plays without one, so must every player)",
                self.folder.display()
            ),
        }];
        if let Some(set) = &self.set {
            out.extend(set.line_strings());
        }
        out
    }
}
