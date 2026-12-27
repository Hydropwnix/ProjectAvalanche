use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;

const CLASS_AUDIO_GAME_INFO: u32 = 0x2306_91A5;
const PARENTS: [u32; 2] = [0x6CA4_C880, 0xAB98_8A80];
const FIELD_SPEECH_NAME: u32 = 0xB939_B740;
const FIELD_SPEECH_ID: u32 = 0xF70C_CEC7;
const FIELD_DISPLAY_NAME: u32 = 0xEAA0_A6F7;

pub fn string_id(text: Option<&str>) -> Option<u32> {
    text.map(ssx_assets::vault_db::fnv1)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RivalNames {
    display: HashMap<u32, Option<u32>>,
    speech: HashMap<Option<u32>, i32>,
}

impl RivalNames {
    pub fn load(big_root: &Path) -> Result<Self> {
        use ssx_assets::vault_db::{fnv1, single, single_text};
        use ssx_formats::attrib::Value;
        ssx_assets::vault_db::with_all_db(big_root, |db| {
            let mut out = Self::default();
            let class_character = fnv1("character");
            for (key, _) in db.collections_of_all(class_character) {
                let fields = db.fields(class_character, key)?;
                let name = fields.iter().find(|f| f.key == FIELD_DISPLAY_NAME).and_then(|f| single_text(&f.data));
                out.display.insert(key, string_id(name.as_deref()));
            }
            for (key, _) in db.collections_of_all(CLASS_AUDIO_GAME_INFO) {
                if !PARENTS.contains(&db.parent(CLASS_AUDIO_GAME_INFO, key)) {
                    continue;
                }
                let fields = db.fields(CLASS_AUDIO_GAME_INFO, key)?;
                let name = fields.iter().find(|f| f.key == FIELD_SPEECH_NAME).and_then(|f| single_text(&f.data));
                let id = fields
                    .iter()
                    .find_map(|f| match single(&f.data) {
                        Some(Value::Int32(v)) if f.key == FIELD_SPEECH_ID => Some(*v),
                        _ => None,
                    })
                    .unwrap_or(0);
                out.insert(string_id(name.as_deref()), id);
            }
            Ok(out)
        })
    }

    // PORT(choice): two `audio_game_info` collections of one speech name (none on the disc, a mod's or a package's):
    // the first in the port's database order (the tuner, the packages, the disc's vaults) keeps the name; the console
    // walked the class's collection hash map (`Attrib::CollectionHashMap`), whose order only ever held the disc's.
    fn insert(&mut self, name: Option<u32>, id: i32) {
        self.speech.entry(name).or_insert(id);
    }

    pub fn speech_id(&self, character: u32) -> i32 {
        let name = self.display.get(&character).copied().flatten();
        self.speech.get(&name).copied().unwrap_or(-1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_keeps_the_first_id_and_lacks_give_minus_one() {
        let mut n = RivalNames::default();
        n.insert(string_id(Some("Elise")), 3);
        n.insert(string_id(Some("Elise")), 9);
        n.display.insert(1, string_id(Some("Elise")));
        n.display.insert(2, string_id(Some("elise")));
        n.display.insert(3, None);
        assert_eq!(n.speech_id(1), 3, "the first collection of a name keeps it");
        assert_eq!(n.speech_id(2), -1, "the names are compared with their case");
        assert_eq!(n.speech_id(3), -1, "no collection without a speech name");
        n.insert(None, 7);
        assert_eq!(n.speech_id(3), 7, "the empty default id matches the empty default id");
        assert_eq!(n.speech_id(4), 7, "an unknown character's name is the empty default too");
    }
}
