pub mod apply;
pub mod convert;
pub mod decide;
pub mod disc;
pub mod stream;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

use ssx_content::{ContentId, Kind, Layer, Registry};

pub use decide::{
    AudioBudget, AudioScope, BUDGET, MusicDecision, MusicFile, MusicPlan, SoundDecision, TakenScore, TakenSong,
    TakenTrack,
};
pub use disc::{DiscMusic, DiscSounds, DiscTrack};

use super::GameContent;
use crate::sfx_override::OverrideSound;

type SoundKey = (Option<String>, Option<ssx_content::ContentId>, u64);

#[derive(Default)]
struct AudioCache {
    sound_decisions: Mutex<BTreeMap<SoundKey, Arc<SoundDecision>>>,
    music_decisions: Mutex<BTreeMap<(AudioScope, u64), Arc<MusicDecision>>>,
    sounds: OnceLock<Option<Arc<DiscSounds>>>,
    music: OnceLock<Option<Arc<DiscMusic>>>,
}

static STATES: OnceLock<Mutex<BTreeMap<usize, Arc<AudioCache>>>> = OnceLock::new();

fn state(content: &GameContent) -> Arc<AudioCache> {
    let key = content as *const GameContent as usize;
    let states = STATES.get_or_init(|| Mutex::new(BTreeMap::new()));
    let mut states = states.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    states.entry(key).or_default().clone()
}

fn provides_kind(registry: &Registry, kind: Kind) -> bool {
    registry.mounts().any(|m| m.layer > Layer::Base)
        && (!registry.list_above(Layer::Base, kind).is_empty()
            || registry.patched_above(Layer::Base).iter().any(|id| id.kind() == kind))
}

fn provides_audio(registry: &Registry) -> (bool, bool) {
    (provides_kind(registry, Kind::Sound), provides_kind(registry, Kind::Music))
}

pub trait AudioContent {
    fn disc_sounds(&self) -> Option<Arc<DiscSounds>>;
    fn disc_music(&self) -> Option<Arc<DiscMusic>>;
    fn audio_overlay(&self) -> Vec<String>;
    fn read_audio_from(&self, id: &ContentId, package: &str, layer: Layer, rel: &str) -> Result<Arc<[u8]>, String>;
    fn sound_overrides(&self, lang: Option<&str>) -> Arc<SoundDecision>;
    fn sound_overrides_for(&self, lang: Option<&str>, rider: Option<&str>) -> Arc<SoundDecision>;
    fn music_plan(&self, scope: &AudioScope) -> Arc<MusicDecision>;
    fn script_sound(&self, id: &ContentId) -> Result<Arc<OverrideSound>, String>;
}

pub fn disc_sounds_of(content: &GameContent) -> Option<Arc<DiscSounds>> {
    state(content)
        .sounds
        .get_or_init(|| match DiscSounds::index(content.big_root()) {
            Ok(s) => Some(Arc::new(s)),
            Err(e) => {
                content.notice(format!("content: the disc's sounds: {e:#}"));
                None
            }
        })
        .clone()
}

pub fn disc_music_of(content: &GameContent) -> Option<Arc<DiscMusic>> {
    state(content)
        .music
        .get_or_init(|| match DiscMusic::index(content.big_root()) {
            Ok(s) => Some(Arc::new(s)),
            Err(e) => {
                content.notice(format!("content: the disc's music: {e:#}"));
                None
            }
        })
        .clone()
}

impl AudioContent for Arc<GameContent> {
    fn disc_sounds(&self) -> Option<Arc<DiscSounds>> {
        disc_sounds_of(self.as_ref())
    }

    fn disc_music(&self) -> Option<Arc<DiscMusic>> {
        disc_music_of(self.as_ref())
    }

    fn audio_overlay(&self) -> Vec<String> {
        let content = self.as_ref();
        let generation = content.generation();
        let state = state(content);
        let mut out = Vec::new();
        let sounds = state.sound_decisions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for ((lang, rider, _), d) in sounds.iter().filter(|((_, _, g), _)| *g == generation) {
            if d.sounds.is_empty() && d.notices.is_empty() {
                continue;
            }
            let lang = match rider {
                Some(r) => format!("{}, {r}'s lines", lang.as_deref().unwrap_or("front end")),
                None => lang.as_deref().unwrap_or("front end").to_string(),
            };
            out.push(format!(
                "sounds ({lang}): {} effects, {} speech events replaced; {} on the disc's (see the log)",
                d.sounds.effects.len(),
                d.sounds.speech.len(),
                d.notices.len()
            ));
        }
        drop(sounds);
        let music = state.music_decisions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for ((scope, _), d) in music.iter().filter(|((_, g), _)| *g == generation) {
            if d.music.is_empty() && d.notices.is_empty() {
                continue;
            }
            let m = &d.music;
            out.push(format!(
                "music ({scope:?}): {} songs added, {} licensed, {} tracks, {} scores; {} on the disc's (see the log)",
                m.added.len(),
                m.licensed.len(),
                m.tracks.len(),
                m.scores.len(),
                d.notices.len()
            ));
        }
        out
    }

    fn read_audio_from(&self, id: &ContentId, package: &str, layer: Layer, rel: &str) -> Result<Arc<[u8]>, String> {
        self.with_registry(|registry| {
            let (_, src) = registry
                .providers(id)
                .find(|(m, _)| m.name == package && m.layer == layer)
                .ok_or_else(|| format!("{id}: {package} is no longer mounted"))?;
            match src.audio_file(id, rel) {
                Some(r) => r.map_err(|e| e.to_string()),
                None => Err(format!("{id}: {package} holds no audio files")),
            }
        })
    }

    fn sound_overrides(&self, lang: Option<&str>) -> Arc<SoundDecision> {
        self.sound_overrides_for(lang, None)
    }

    fn sound_overrides_for(&self, lang: Option<&str>, rider: Option<&str>) -> Arc<SoundDecision> {
        let content = self.as_ref();
        let generation = content.generation();
        let (voice_owner, voice_lines) = match (lang, rider) {
            (Some(_), Some(r)) => content.voice_lines(r),
            _ => (None, Vec::new()),
        };
        let key = (lang.map(str::to_string), voice_owner, generation);
        let state = state(content);
        if let Some(hit) = state.sound_decisions.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&key) {
            return hit.clone();
        }
        let decision = self.with_registry(|registry| {
            if !provides_audio(registry).0 {
                Arc::new(SoundDecision::default())
            } else {
                let sounds = self.disc_sounds();
                let reader = |id: &ContentId, package: &str, layer: Layer, rel: &str| {
                    let (_, src) = registry
                        .providers(id)
                        .find(|(m, _)| m.name == package && m.layer == layer)
                        .ok_or_else(|| format!("{id}: {package} is not mounted"))?;
                    src.audio_file(id, rel)
                        .unwrap_or_else(|| Err(ssx_content::LoadError::Missing(id.clone())))
                        .map_err(|e| e.to_string())
                };
                Arc::new(decide::decide_sounds(registry, lang, sounds.as_deref(), &voice_lines, &reader))
            }
        });
        if !decision.sounds.is_empty() || !decision.notices.is_empty() || decision.added > 0 {
            content.info(decision.summary(lang));
            for n in &decision.notices {
                content.notice(n.clone());
            }
        }
        let mut cache = state.sound_decisions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.retain(|(_, _, g), _| *g == generation);
        cache.insert(key, decision.clone());
        decision
    }

    fn music_plan(&self, scope: &AudioScope) -> Arc<MusicDecision> {
        let content = self.as_ref();
        let generation = content.generation();
        let key = (scope.clone(), generation);
        let state = state(content);
        if let Some(hit) = state.music_decisions.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&key) {
            return hit.clone();
        }
        let decision = self.with_registry(|registry| {
            if !provides_audio(registry).1 {
                Arc::new(MusicDecision::default())
            } else {
                let music = self.disc_music();
                let me = self.clone();
                let music_reader = |id: &ContentId, package: &str, layer: Layer, rel: &str| {
                    let (me, id, package, rel) = (me.clone(), id.clone(), package.to_string(), rel.to_string());
                    let read: decide::OpenFile = Arc::new(move || me.read_audio_from(&id, &package, layer, &rel));
                    read
                };
                Arc::new(decide::decide_music(registry, scope, music.as_deref(), &music_reader))
            }
        });
        if !decision.music.is_empty() || !decision.notices.is_empty() {
            content.info(decision.summary(scope));
            for n in &decision.notices {
                content.notice(n.clone());
            }
        }
        let mut cache = state.music_decisions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.retain(|(_, g), _| *g == generation);
        cache.insert(key, decision.clone());
        decision
    }

    fn script_sound(&self, id: &ContentId) -> Result<Arc<OverrideSound>, String> {
        crate::content::script_audio::script_sound(self, id)
    }
}
