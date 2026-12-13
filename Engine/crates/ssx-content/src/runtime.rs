use std::collections::BTreeMap;
use std::sync::Arc;

use crate::package::PackageSource;
use crate::registry::{Asset, AudioProbe, LoadError, Source};
use crate::{ContentId, Kind, PORT_NAMESPACE};

pub const KINDS: [Kind; 4] = [Kind::Texture, Kind::Sound, Kind::Music, Kind::Movie];

// PORT(choice): 256 run-time overrides per package (each is one entry of a source read lazily; a mounted change
// re-reads its package's folder once on a worker); a menu-background, music-player or icon package needs a handful.
// The console had no mods.
pub const MAX_OVERRIDES: usize = 256;

pub fn source_name(package: &str) -> String {
    format!("{package} (at run time)")
}

pub const MOVIE_SLOTS: [&str; 1] = ["fe_background"];

pub fn is_movie_slot(id: &ContentId) -> bool {
    id.namespace() == PORT_NAMESPACE && id.kind() == Kind::Movie && MOVIE_SLOTS.contains(&id.path())
}

pub const BACKGROUND_TEXTURE: &str = "ssx:texture/frontend/textures/fe_background";

pub fn is_background(id: &ContentId) -> bool {
    is_movie_slot(id) || id.as_str() == BACKGROUND_TEXTURE
}

pub fn fits(target: &ContentId, from: Kind) -> bool {
    match target.kind() {
        Kind::Movie if is_movie_slot(target) => matches!(from, Kind::Movie | Kind::Texture),
        Kind::Sound | Kind::Music => matches!(from, Kind::Sound | Kind::Music),
        k => k == from,
    }
}

pub fn user_kind(kind: crate::user::FileKind) -> Kind {
    match kind {
        crate::user::FileKind::Image => Kind::Texture,
        crate::user::FileKind::Audio => Kind::Music,
        crate::user::FileKind::Movie => Kind::Movie,
    }
}

pub fn slot_picture_id(slot: &ContentId) -> Option<ContentId> {
    let path = format!("movie_slots/{}", slot.path());
    ContentId::new(PORT_NAMESPACE, Kind::Texture, &path).ok()
}

#[derive(Debug)]
pub struct SlotPicture {
    pub texture: Arc<crate::texture::Texture>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverrideFrom {
    Own(ContentId),
    User { kind: crate::user::FileKind, file: String },
    Generated { name: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Own,
    User,
    Generated,
}

pub struct RunTimeSource {
    name: String,
    targets: BTreeMap<ContentId, (Provider, Option<ContentId>)>,
    own: Option<PackageSource>,
    user: Option<PackageSource>,
    generated: BTreeMap<ContentId, Arc<crate::texture::Texture>>,
}

impl RunTimeSource {
    pub fn new(
        package: &str,
        own: Option<PackageSource>,
        user: Option<PackageSource>,
        pictures: &[(ContentId, Provider)],
    ) -> Self {
        let mut targets = BTreeMap::new();
        for (from, source) in [(Provider::Own, &own), (Provider::User, &user)] {
            for id in source.iter().flat_map(|s| s.manifest.overrides.keys()) {
                if id.namespace() != PORT_NAMESPACE || !id.path().starts_with("movie_slots/") {
                    targets.insert(id.clone(), (from, None));
                }
            }
        }
        for (slot, from) in pictures {
            targets.insert(slot.clone(), (*from, slot_picture_id(slot)));
        }
        RunTimeSource { name: source_name(package), targets, own, user, generated: BTreeMap::new() }
    }

    pub fn with_generated(mut self, targets: BTreeMap<ContentId, Arc<crate::texture::Texture>>) -> Self {
        for id in targets.keys() {
            self.targets.insert(id.clone(), (Provider::Generated, None));
        }
        self.generated = targets;
        self
    }

    pub fn targets(&self) -> impl Iterator<Item = (&ContentId, Provider)> {
        self.targets.iter().map(|(id, (from, _))| (id, *from))
    }

    fn inner<'a>(&'a self, id: &'a ContentId) -> Option<(&'a PackageSource, &'a ContentId)> {
        let (from, picture) = self.targets.get(id)?;
        let source = match from {
            Provider::Own => self.own.as_ref(),
            Provider::User => self.user.as_ref(),
            Provider::Generated => None,
        }?;
        Some((source, picture.as_ref().unwrap_or(id)))
    }
}

impl Source for RunTimeSource {
    fn name(&self) -> &str {
        &self.name
    }

    fn has(&self, id: &ContentId) -> bool {
        self.targets.contains_key(id)
    }

    fn load(&self, id: &ContentId) -> Result<Asset, LoadError> {
        if let Some(texture) = self.generated.get(id) {
            if is_movie_slot(id) {
                return Ok(Asset::Value(Arc::new(SlotPicture { texture: texture.clone() })));
            }
            return Ok(Asset::Value(texture.clone()));
        }
        let (source, read) = self.inner(id).ok_or_else(|| LoadError::Missing(id.clone()))?;
        let asset = source.load(read)?;
        if read == id {
            return Ok(asset);
        }
        let texture = match asset {
            Asset::Value(v) => v.downcast::<crate::texture::Texture>().ok(),
            _ => None,
        };
        let texture = texture.ok_or_else(|| LoadError::Failed { id: id.clone(), message: "not a picture".into() })?;
        Ok(Asset::Value(Arc::new(SlotPicture { texture })))
    }

    fn list(&self, kind: Kind) -> Vec<ContentId> {
        self.targets.keys().filter(|id| id.kind() == kind).cloned().collect()
    }

    fn file_of(&self, id: &ContentId) -> Option<String> {
        let (source, read) = self.inner(id)?;
        source.file_of(read)
    }

    fn texture_probe(&self, id: &ContentId) -> Option<Result<crate::texture::TextureProbe, LoadError>> {
        let (source, read) = self.inner(id)?;
        if read != id {
            return None;
        }
        source.texture_probe(read)
    }

    fn audio_probe(&self, id: &ContentId) -> Option<AudioProbe> {
        let (source, read) = self.inner(id)?;
        source.audio_probe(read)
    }

    fn audio_file(&self, id: &ContentId, rel: &str) -> Option<Result<Arc<[u8]>, LoadError>> {
        let (source, read) = self.inner(id)?;
        source.audio_file(read, rel)
    }

    fn movie_file(&self, id: &ContentId) -> Option<Result<(std::fs::File, u64), LoadError>> {
        let (source, read) = self.inner(id)?;
        if read != id {
            return None;
        }
        source.movie_file(read)
    }
}

#[cfg(test)]
mod tests;
