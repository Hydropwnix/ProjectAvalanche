//! The globe's markers for the renderer (`ssx_core::globe_markers`), from the globe data's entries.

use ssx_core::globe_markers::{self, Marker};

use super::scene::GlobeEntry;

fn marker(e: &GlobeEntry, whole: bool) -> Marker {
    let at = |v: f32| if whole { (v as i32) as f32 } else { v };
    Marker { key: e.key, kind: e.kind, x: at(e.x), y: at(e.y) }
}

/// The globe data built for the menus: the markers' places as they set them.
pub(super) fn published(entries: &[GlobeEntry]) {
    globe_markers::published(entries.iter().map(|e| marker(e, true)).collect());
}

/// The globe as drawn this frame: taken with the globe's frame (the drawn globe's scene, not the one the menus'
/// update after it moves on to, a frame ahead).
pub fn now(entries: &[GlobeEntry]) {
    globe_markers::now(entries.iter().map(|e| marker(e, false)).collect());
}
