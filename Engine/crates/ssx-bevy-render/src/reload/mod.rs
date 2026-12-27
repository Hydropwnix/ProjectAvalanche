use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use bevy::asset::{AssetId, Assets, Handle};
use bevy::image::Image;
use bevy::prelude::Resource;
use ssx_content::ContentId;

pub type Build = Arc<dyn Fn() -> anyhow::Result<Image> + Send + Sync>;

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

pub type BuiltImages = Vec<(Image, Recipe)>;

static TRACKING: AtomicBool = AtomicBool::new(false);
static LEDGER: Mutex<Vec<(AssetId<Image>, Recipe)>> = Mutex::new(Vec::new());

pub fn tracking() -> bool {
    TRACKING.load(Ordering::Relaxed)
}

pub fn start_tracking() {
    TRACKING.store(true, Ordering::Relaxed);
}

pub fn add(images: &mut Assets<Image>, image: Image, recipe: Option<Recipe>) -> Handle<Image> {
    let handle = images.add(image);
    if let Some(r) = recipe {
        track(handle.id(), r);
    }
    handle
}

pub fn track(asset: AssetId<Image>, recipe: Recipe) {
    if tracking() {
        let mut ledger = LEDGER.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        ledger.retain(|(a, _)| *a != asset);
        ledger.push((asset, recipe));
    }
}

pub fn reload_jobs(ids: &Option<BTreeSet<ContentId>>, images: &Assets<Image>) -> Vec<(AssetId<Image>, Recipe)> {
    let mut ledger = LEDGER.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    ledger.retain(|(id, _)| images.contains(*id));
    ledger
        .iter()
        .filter(|(_, r)| r.ids.iter().any(|id| ids.as_ref().is_none_or(|set| set.contains(id))))
        .cloned()
        .collect()
}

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
