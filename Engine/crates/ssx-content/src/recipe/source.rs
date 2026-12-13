use std::collections::BTreeMap;
use std::sync::Arc;

use super::cache::RenderCache;
use crate::registry::{Asset, LoadError, Source};
use crate::texture::Texture;
use crate::{ContentHash, ContentId, Kind};

pub fn source_name(package: &str) -> String {
    format!("{package} (rendered)")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ready {
    pub key: [u8; 32],
    pub width: u32,
    pub height: u32,
    pub signature: ContentHash,
}

pub struct RecipeSource {
    name: String,
    cache: RenderCache,
    ready: BTreeMap<ContentId, Ready>,
}

impl RecipeSource {
    pub fn new(package: &str, cache: RenderCache, ready: BTreeMap<ContentId, Ready>) -> Self {
        RecipeSource { name: source_name(package), cache, ready }
    }

    pub fn ready(&self) -> &BTreeMap<ContentId, Ready> {
        &self.ready
    }
}

impl Source for RecipeSource {
    fn name(&self) -> &str {
        &self.name
    }

    fn has(&self, id: &ContentId) -> bool {
        self.ready.contains_key(id)
    }

    fn load(&self, id: &ContentId) -> Result<Asset, LoadError> {
        let r = self.ready.get(id).ok_or_else(|| LoadError::Missing(id.clone()))?;
        let failed = |message: String| LoadError::Failed { id: id.clone(), message };
        let entry = self.cache.read(&r.key, r.width, r.height).map_err(failed)?;
        let entry = entry.ok_or_else(|| failed("its kept render is gone".into()))?;
        if entry.signature != r.signature {
            return Err(failed("its kept render was replaced".into()));
        }
        let texture = Texture::from_rgba8(entry.width, entry.height, entry.rgba).map_err(failed)?;
        Ok(Asset::Value(Arc::new(texture)))
    }

    fn list(&self, kind: Kind) -> Vec<ContentId> {
        self.ready.keys().filter(|id| id.kind() == kind).cloned().collect()
    }

    fn content_signature(&self, id: &ContentId) -> Option<ContentHash> {
        let r = self.ready.get(id)?;
        let mut h = blake3::Hasher::new();
        h.update(b"rendered\0");
        h.update(&r.key);
        h.update(&r.signature.0);
        Some(ContentHash(*h.finalize().as_bytes()))
    }
}
