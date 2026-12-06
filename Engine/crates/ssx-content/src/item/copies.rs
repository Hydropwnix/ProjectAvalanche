use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{MAX_TEXTURE_FILE, MAX_TEXTURE_SIDE, parse_hash, texture_hash, texture_id};
use crate::hash::ContentHash;
use crate::id::{ContentId, Kind};
use crate::profile_state::{ModState, StateValue};
use crate::registry::{Asset, LoadError, Source};
use crate::texture::{Limits, TextureSettings, chain_bytes, decode_file};

pub const SOURCE_NAME: &str = "profile items";

pub fn folder_of(save: &Path) -> PathBuf {
    let mut name = save.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".items");
    save.with_file_name(name)
}

pub fn file_name(hash: &ContentHash) -> String {
    format!("{hash}.png")
}

pub fn limits() -> Limits {
    let side = MAX_TEXTURE_SIDE;
    Limits {
        max_file_bytes: MAX_TEXTURE_FILE,
        max_side: side,
        max_decoded_bytes: chain_bytes(side, side),
        max_jpeg_scans: 0,
    }
}

pub fn encode(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 || width > MAX_TEXTURE_SIDE || height > MAX_TEXTURE_SIDE {
        return Err(format!(
            "a {width} × {height} picture; an item's texture is 1 to {MAX_TEXTURE_SIDE} pixels a side"
        ));
    }
    if rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 {
        return Err(format!("{} bytes are not {width} × {height} RGBA", rgba.len()));
    }
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, width, height);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    let mut writer = e.write_header().map_err(|e| format!("PNG: {e}"))?;
    writer.write_image_data(rgba).map_err(|e| format!("PNG: {e}"))?;
    writer.finish().map_err(|e| format!("PNG: {e}"))?;
    if out.len() as u64 > MAX_TEXTURE_FILE {
        return Err(format!("{} bytes as PNG, over an item texture's {MAX_TEXTURE_FILE}", out.len()));
    }
    Ok(out)
}

pub fn write(folder: &Path, png: &[u8]) -> Result<ContentHash, String> {
    let hash = ContentHash::of(png);
    let path = folder.join(file_name(&hash));
    if read_checked(&path, &hash).is_ok() {
        return Ok(hash);
    }
    ssx_files::create_dir_all(folder).map_err(|e| format!("{}: {}", folder.display(), e.io()))?;
    match ssx_files::create(&path, png, &ssx_files::Options::new()) {
        Ok(()) => Ok(hash),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            ssx_files::replace(&path, png, &ssx_files::Options::new())
                .map(|()| hash)
                .map_err(|e| format!("{}: {}", path.display(), e.io()))
        }
        Err(e) => Err(format!("{}: {}", path.display(), e.io())),
    }
}

fn read_checked(path: &Path, hash: &ContentHash) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let meta = file.metadata().map_err(|e| format!("{}: {e}", path.display()))?;
    if !meta.is_file() || meta.len() > MAX_TEXTURE_FILE {
        return Err(format!("{}: not a file of at most {MAX_TEXTURE_FILE} bytes", path.display()));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_TEXTURE_FILE + 1).read_to_end(&mut bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() as u64 > MAX_TEXTURE_FILE || ContentHash::of(&bytes) != *hash {
        return Err(format!("{}: changed since the item was made (its hash differs)", path.display()));
    }
    Ok(bytes)
}

pub fn sizes(folder: &Path, hashes: impl IntoIterator<Item = ContentHash>) -> BTreeMap<ContentHash, u64> {
    hashes
        .into_iter()
        .filter_map(|h| {
            let meta = std::fs::metadata(folder.join(file_name(&h))).ok()?;
            (meta.is_file() && meta.len() <= MAX_TEXTURE_FILE).then_some((h, meta.len()))
        })
        .collect()
}

pub fn named_by(state: &ModState) -> BTreeSet<ContentHash> {
    let copy = |k: &str| k.ends_with("_file") && (k.starts_with("texture_") || k.starts_with("look_mask_"));
    let named = |(k, v): (&String, &StateValue)| match v {
        StateValue::Text(t) if copy(k) => parse_hash(t),
        _ => None,
    };
    state.items.values().flat_map(|f| f.iter().filter_map(named)).collect()
}

pub fn prune(folder: &Path, released: &BTreeSet<ContentHash>, state: &ModState) -> Vec<String> {
    let keep = named_by(state);
    let mut removed = Vec::new();
    for h in released.iter().filter(|h| !keep.contains(h)) {
        let path = folder.join(file_name(h));
        let regular = std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file());
        if regular && std::fs::remove_file(&path).is_ok() {
            removed.push(file_name(h));
        }
    }
    removed
}

pub struct ItemTextures {
    folder: PathBuf,
    ids: BTreeMap<ContentId, ContentHash>,
}

impl ItemTextures {
    pub fn new(folder: &Path, hashes: impl IntoIterator<Item = ContentHash>) -> ItemTextures {
        let ids = sizes(folder, hashes).into_keys().filter_map(|h| Some((texture_id(&h).ok()?, h))).collect();
        ItemTextures { folder: folder.to_path_buf(), ids }
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
}

impl Source for ItemTextures {
    fn name(&self) -> &str {
        SOURCE_NAME
    }

    fn has(&self, id: &ContentId) -> bool {
        self.ids.contains_key(id)
    }

    fn load(&self, id: &ContentId) -> Result<Asset, LoadError> {
        let hash = self.ids.get(id).filter(|h| texture_hash(id).as_ref() == Some(*h));
        let hash = hash.ok_or_else(|| LoadError::Missing(id.clone()))?;
        let failed = |message: String| LoadError::Failed { id: id.clone(), message };
        let name = file_name(hash);
        let bytes = read_checked(&self.folder.join(&name), hash).map_err(failed)?;
        let texture =
            decode_file(&name, &bytes, &TextureSettings::default(), &limits()).map_err(|e| failed(e.to_string()))?;
        Ok(Asset::Value(Arc::new(texture)))
    }

    fn list(&self, kind: Kind) -> Vec<ContentId> {
        if kind == Kind::Texture { self.ids.keys().cloned().collect() } else { Vec::new() }
    }
}

#[cfg(test)]
mod tests;
