//! The hot reload's ledger of images (pull request #185: out of the shell's `reload`, which follows the content's
//! generation and rebuilds them): every image built from content ids, kept with how to build it again while reloading
//! is on ([`add`], [`track`]), and the content change the consumers that are not images follow ([`ContentReload`]).
//! Port feature, not in the original (`Docs/architecture/content.md` §12.6).

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use bevy::asset::{AssetId, Assets, Handle};
use bevy::image::Image;
use bevy::prelude::Resource;
use ssx_content::ContentId;

/// Builds an image again from the registry's current content.
pub type Build = Arc<dyn Fn() -> anyhow::Result<Image> + Send + Sync>;

/// The ids an image was built from, and how to build it again.
#[derive(Clone)]
pub struct Recipe {
    pub ids: Vec<ContentId>,
    pub build: Build,
}

impl Recipe {
    pub fn new(ids: Vec<ContentId>, build: impl Fn() -> anyhow::Result<Image> + Send + Sync + 'static) -> Self {
        Recipe { ids, build: Arc::new(build) }
    }
}

/// Images built with their recipes, not yet in `Assets<Image>`.
pub type BuiltImages = Vec<(Image, Recipe)>;

static TRACKING: AtomicBool = AtomicBool::new(false);
static LEDGER: Mutex<Vec<(AssetId<Image>, Recipe)>> = Mutex::new(Vec::new());

/// Whether images are kept for reloading (`--mod-dev`).
pub fn tracking() -> bool {
    TRACKING.load(Ordering::Relaxed)
}

/// Turns the keeping of recipes on (the shell's `ReloadPlugin`, at its build).
pub fn start_tracking() {
    TRACKING.store(true, Ordering::Relaxed);
}

/// Adds `image` to `images`; while reloading is on, keeps its recipe.
pub fn add(images: &mut Assets<Image>, image: Image, recipe: Option<Recipe>) -> Handle<Image> {
    let handle = images.add(image);
    if let Some(r) = recipe {
        track(handle.id(), r);
    }
    handle
}

/// Keeps `recipe` for the image `asset` (one inserted under a fixed handle), in place of an earlier one.
pub fn track(asset: AssetId<Image>, recipe: Recipe) {
    if tracking() {
        let mut ledger = LEDGER.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        ledger.retain(|(a, _)| *a != asset);
        ledger.push((asset, recipe));
    }
}

/// The kept images built from any of `ids` (`None`: every one), with their recipes; images whose assets are gone (a
/// level torn down) leave the ledger.
pub fn reload_jobs(ids: &Option<BTreeSet<ContentId>>, images: &Assets<Image>) -> Vec<(AssetId<Image>, Recipe)> {
    let mut ledger = LEDGER.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    ledger.retain(|(id, _)| images.contains(*id));
    ledger
        .iter()
        .filter(|(_, r)| r.ids.iter().any(|id| ids.as_ref().is_none_or(|set| set.contains(id))))
        .cloned()
        .collect()
}

/// The content change the consumers outside `Assets<Image>` follow: the generation and its changed ids (`None`: the
/// change log no longer reached back — everything).
#[derive(Resource, Default, Clone)]
pub struct ContentReload {
    pub generation: u64,
    pub ids: Option<BTreeSet<ContentId>>,
}

impl ContentReload {
    pub fn touches(&self, id: &ContentId) -> bool {
        self.ids.as_ref().is_none_or(|ids| ids.contains(id))
    }
}
