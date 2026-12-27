//! What a scope takes from packages' sounds and music (modding phase M5, `decide`), over the disc's sound and music
//! ids that `ssx_assets::content::audio` mounts as the base layer. With no package that provides sounds or music
//! nothing here runs: the engines get no replacement and play as before. Port feature, not in the original
//! (`Docs/architecture/content.md` §16, `modding.md` §9). Out of `ssx-assets` with the audio engines since pull request
//! #184: the decisions are [`AudioContent`]'s, their caches kept per content (`GameContent::extension`).

pub mod apply;
pub mod convert;
pub mod decide;
pub mod export_audio;
pub mod script_audio;
pub mod stream;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use ssx_assets::content::GameContent;
use ssx_assets::content::audio::provides_audio;
use ssx_content::{ContentId, Layer};

pub use decide::{
    AudioBudget, AudioScope, BUDGET, MusicDecision, MusicFile, MusicPlan, SoundDecision, TakenScore, TakenSong,
    TakenTrack,
};

use crate::sfx_override::OverrideSound;

/// A sound decision's speech language (`None`: the front end's engine), the character whose own lines it holds (none:
/// no lines) and the content generation.
type SoundKey = (Option<String>, Option<ContentId>, u64);

/// The scopes' audio decisions of one data folder's content (in its [`GameContent::extension`]).
#[derive(Default)]
struct Decisions {
    sounds: Mutex<BTreeMap<SoundKey, Arc<SoundDecision>>>,
    music: Mutex<BTreeMap<(AudioScope, u64), Arc<MusicDecision>>>,
}

/// The packages' sounds and music as a content's scopes take them (what were `GameContent`'s own methods before pull
/// request #184).
pub trait AudioContent {
    /// The `--mod-dev` overlay's lines about the current generation's audio: what was replaced, and what the budget or
    /// a broken file left on the disc's (the log names each with its reason).
    fn audio_overlay(&self) -> Vec<String>;
    /// What the packages' sounds replace for the speech language `lang` (`None`: no speech, the front end) at the
    /// current generation, decided once (the sounds decoded then); empty — at no cost — when no package provides
    /// sounds.
    fn sound_overrides(&self, lang: Option<&str>) -> Arc<SoundDecision>;
    /// [`Self::sound_overrides`] with the riding character's own speech lines (`rider`: its launch name or id; its
    /// `[voice_lines]`, `content.md` §17.4).
    fn sound_overrides_for(&self, lang: Option<&str>, rider: Option<&str>) -> Arc<SoundDecision>;
    /// What `scope` takes from packages' music at the current generation, decided once (nothing is decoded: a song
    /// streams when it plays, the engines decode a track's or a score's files when the level loads); empty — at no
    /// cost — when no package provides music.
    fn music_plan(self: &Arc<Self>, scope: &AudioScope) -> Arc<MusicDecision>;
    /// The package sound `id` decoded for a script (`Err`: why it cannot play; a disc sound is fired by its event;
    /// [`script_audio`]).
    fn script_sound(&self, id: &ContentId) -> Result<Arc<OverrideSound>, String>;
}

impl AudioContent for GameContent {
    fn audio_overlay(&self) -> Vec<String> {
        let generation = self.generation();
        let decisions = self.extension::<Decisions>();
        let mut out = Vec::new();
        let sounds = decisions.sounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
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
        let music = decisions.music.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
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

    fn sound_overrides(&self, lang: Option<&str>) -> Arc<SoundDecision> {
        self.sound_overrides_for(lang, None)
    }

    fn sound_overrides_for(&self, lang: Option<&str>, rider: Option<&str>) -> Arc<SoundDecision> {
        let generation = self.generation();
        let (voice_owner, voice_lines) = match (lang, rider) {
            (Some(_), Some(r)) => self.voice_lines(r),
            _ => (None, Vec::new()),
        };
        let key = (lang.map(str::to_string), voice_owner, generation);
        let decisions = self.extension::<Decisions>();
        if let Some(hit) = decisions.sounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&key) {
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
            self.info(decision.summary(lang));
            for n in &decision.notices {
                self.notice(n.clone());
            }
        }
        let mut cache = decisions.sounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.retain(|(_, _, g), _| *g == generation);
        cache.insert(key, decision.clone());
        decision
    }

    fn music_plan(self: &Arc<Self>, scope: &AudioScope) -> Arc<MusicDecision> {
        let generation = self.generation();
        let key = (scope.clone(), generation);
        let decisions = self.extension::<Decisions>();
        if let Some(hit) = decisions.music.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&key) {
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
            self.info(decision.summary(scope));
            for n in &decision.notices {
                self.notice(n.clone());
            }
        }
        let mut cache = decisions.music.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.retain(|(_, g), _| *g == generation);
        cache.insert(key, decision.clone());
        decision
    }

    fn script_sound(&self, id: &ContentId) -> Result<Arc<OverrideSound>, String> {
        script_audio::script_sound(self, id)
    }
}
