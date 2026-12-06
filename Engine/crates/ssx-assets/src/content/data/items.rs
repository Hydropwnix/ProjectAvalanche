use std::collections::BTreeSet;
use std::path::Path;

use ssx_content::Layer;
use ssx_content::hash::ContentHash;
use ssx_content::item::copies::{ItemTextures, SOURCE_NAME};

use super::super::store::GameContent;

impl GameContent {
    pub fn set_item_textures(&self, folder: &Path, hashes: BTreeSet<ContentHash>) -> usize {
        let source = ItemTextures::new(folder, hashes);
        let n = source.len();
        let changed = {
            let mut r = self.registry.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            let before = r.ids_of(Layer::Port, SOURCE_NAME);
            r.unmount_named(Layer::Port, SOURCE_NAME);
            if n > 0 {
                r.mount(Layer::Port, 0, Box::new(source));
            }
            let after = r.ids_of(Layer::Port, SOURCE_NAME);
            before.symmetric_difference(&after).cloned().collect::<BTreeSet<_>>()
        };
        if !changed.is_empty() {
            self.note_change(changed);
        }
        n
    }
}
