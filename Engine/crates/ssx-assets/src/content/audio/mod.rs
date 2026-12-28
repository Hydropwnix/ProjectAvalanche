pub mod disc;

use std::sync::{Arc, Mutex, OnceLock};

use ssx_content::{ContentId, Kind, Layer, Registry};

pub use disc::{DiscMusic, DiscSounds, DiscTrack};

use super::GameContent;

#[derive(Default)]
pub struct AudioCache {
    sounds: OnceLock<Option<Arc<DiscSounds>>>,
    music: OnceLock<Option<Arc<DiscMusic>>>,
    mounted: Mutex<(bool, bool)>,
}

pub fn provides_audio(registry: &Registry) -> (bool, bool) {
    (super::store::provides_kind(registry, Kind::Sound), super::store::provides_kind(registry, Kind::Music))
}

impl GameContent {
    pub fn disc_sounds(&self) -> Option<Arc<DiscSounds>> {
        self.audio
            .sounds
            .get_or_init(|| match DiscSounds::index(self.big_root()) {
                Ok(s) => Some(Arc::new(s)),
                Err(e) => {
                    self.notice(format!("content: the disc's sounds: {e:#}"));
                    None
                }
            })
            .clone()
    }

    pub fn disc_music(&self) -> Option<Arc<DiscMusic>> {
        self.audio
            .music
            .get_or_init(|| match DiscMusic::index(self.big_root()) {
                Ok(s) => Some(Arc::new(s)),
                Err(e) => {
                    self.notice(format!("content: the disc's music: {e:#}"));
                    None
                }
            })
            .clone()
    }

    pub(super) fn mount_audio(&self, registry: &mut Registry) -> bool {
        let (sound, music) = provides_audio(registry);
        let mut mounted = self.audio.mounted.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut any = false;
        if sound
            && !mounted.0
            && let Some(s) = self.disc_sounds()
        {
            registry.mount(Layer::Base, 0, Box::new(super::store::Shared(s)));
            mounted.0 = true;
            any = true;
        }
        if music
            && !mounted.1
            && let Some(m) = self.disc_music()
        {
            registry.mount(Layer::Base, 0, Box::new(super::store::Shared(m)));
            mounted.1 = true;
            any = true;
        }
        any
    }

    pub fn read_audio_from(&self, id: &ContentId, package: &str, layer: Layer, rel: &str) -> Result<Arc<[u8]>, String> {
        let registry = self.registry.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (_, src) = registry
            .providers(id)
            .find(|(m, _)| m.name == package && m.layer == layer)
            .ok_or_else(|| format!("{id}: {package} is no longer mounted"))?;
        match src.audio_file(id, rel) {
            Some(r) => r.map_err(|e| e.to_string()),
            None => Err(format!("{id}: {package} holds no audio files")),
        }
    }
}
