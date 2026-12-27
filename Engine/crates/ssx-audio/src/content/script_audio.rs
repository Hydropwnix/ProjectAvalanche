//! A package's own sound for a client script's `playSound` (M7b): the strongest package source of the id, its
//! `sounds.toml` (or one file), every file decoded under the sound caps and converted to the mixer's 48 kHz (as M5's
//! replacements are), as one set with its variation, volume and pitch. The disc's sounds are the game's CSIS events,
//! fired by name. Port feature, not in the original (`Docs/architecture/scripting.md` §15.3, `content.md` §16).

use std::sync::Arc;

use ssx_assets::content::GameContent;
use ssx_content::audio::sounds::SoundDef;
use ssx_content::audio::{Limits, decode_file};
use ssx_content::{ContentId, Kind, Layer};

use crate::sfx_override::OverrideSound;

/// The package sound `id` of `content` decoded for a script (`Err`: why it cannot play; a disc sound is fired by its
/// event; `AudioContent::script_sound`).
pub fn script_sound(content: &GameContent, id: &ContentId) -> Result<Arc<OverrideSound>, String> {
    if id.kind() != Kind::Sound {
        return Err(format!("{id} is not a sound id"));
    }
    let (package, layer, def) = content.with_registry(|r| {
        let res = r.load(id).map_err(|e| e.to_string())?;
        if res.layer == Layer::Base {
            return Err(format!("{id} is the game's own sound (fired as its event)"));
        }
        let def = res.asset.value::<SoundDef>().cloned().ok_or_else(|| format!("{id}: not a sound record"))?;
        Ok((res.source, res.layer, def))
    })?;
    let limits = Limits::sound();
    let mut set = Vec::new();
    for rel in &def.files {
        let bytes = content.read_audio_from(id, &package, layer, rel)?;
        let pcm = decode_file(rel, bytes, &limits).map_err(|e| e.to_string())?;
        set.push(super::convert::samples48(rel, pcm));
    }
    if set.is_empty() {
        return Err(format!("{id}: no files"));
    }
    Ok(Arc::new(OverrideSound::new(id.as_str(), &package, set, &def)))
}
