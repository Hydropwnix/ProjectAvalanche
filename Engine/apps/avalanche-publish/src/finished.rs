use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context as _, Result, ensure};
use ssx_update::disk::Folder;
use ssx_update::record::Install;

use crate::package::{NOT_LISTED, Packaged};
use crate::record::Listed;

pub fn is_the_build(listed: &Listed, package: &[Packaged]) -> Result<()> {
    let named: BTreeMap<_, _> = listed.list.files.iter().map(|file| (&file.path, &file.hash)).collect();
    let here: BTreeMap<_, _> = package.iter().map(|file| (&file.path, &file.hash)).collect();
    for (path, hash) in &named {
        let found = here.get(path).with_context(|| format!("{path}: build {} has it", listed.list.id.build))?;
        ensure!(found == hash, "{path}: other bytes than build {}'s", listed.list.id.build);
    }
    for path in here.keys() {
        ensure!(named.contains_key(path), "{path}: build {} has no such file", listed.list.id.build);
    }
    Ok(())
}

pub fn folder(listed: &Listed, package: &[Packaged], from: &Path, out: &Path) -> Result<()> {
    is_the_build(listed, package)?;
    std::fs::create_dir(out).with_context(|| format!("{}: not a new folder", out.display()))?;
    let folder = Folder::new(out, listed.list.platform);
    let copy = |from: &Path, to: &Path| -> Result<()> {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).with_context(|| parent.display().to_string())?;
        }
        std::fs::copy(from, to).map(drop).with_context(|| to.display().to_string())
    };
    for file in package {
        copy(&file.at, &folder.at(&file.path))?;
    }
    for name in NOT_LISTED {
        let at = from.join(name);
        if at.is_file() {
            copy(&at, &out.join(name))?;
        }
    }
    let parts = listed.list.parts.iter().filter(|part| !part.required).map(|part| (part.id.clone(), true)).collect();
    let mut install = Install::new(listed.list.platform, "portable");
    install.set_parts(&parts);
    std::fs::create_dir(folder.update()).with_context(|| folder.update().display().to_string())?;
    std::fs::write(folder.install(), install.bytes()).with_context(|| folder.install().display().to_string())?;
    std::fs::write(folder.installed(), &listed.bytes).with_context(|| folder.installed().display().to_string())
}
