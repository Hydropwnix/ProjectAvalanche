mod mount;
mod signature;
pub mod subject;
#[cfg(test)]
mod tests;
mod work;

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use ssx_content::reads::Reads;
use ssx_content::recipe::cache::RenderCache;
use ssx_content::recipe::{Job, Ready, Recipe};
use ssx_content::{ContentHash, ContentId, Layer};

use crate::career::CareerDb;

pub use mount::{Declared, Expanded, diagnostic, expand};

#[derive(Clone, Debug)]
pub struct RenderJob {
    pub job: Job,
    key: [u8; 32],
    serial: u64,
}

#[derive(Clone, Debug)]
pub struct Rendered {
    pub rgba: Vec<u8>,
    pub reads: Reads,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecipeCounts {
    pub targets: u64,
    pub wanted: u64,
    pub reused: u64,
    pub rendered: u64,
    pub unkept: u64,
    pub followed: u64,
    pub failed: u64,
    pub refused: u64,
}

struct Pkg {
    layer: Layer,
    name: String,
    priority: i32,
    recipes: Vec<Recipe>,
    ready: BTreeMap<ContentId, Ready>,
    mounted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Checking,
    Queued,
    Rendering,
    Ready,
    Failed,
}

#[derive(Default)]
struct Inner {
    serial: u64,
    cache: Option<RenderCache>,
    packages: Vec<Pkg>,
    targets: BTreeMap<ContentId, (usize, usize)>,
    states: BTreeMap<ContentId, State>,
    checks: VecDeque<ContentId>,
    jobs: VecDeque<RenderJob>,
    stores: VecDeque<(RenderJob, Result<Rendered, String>)>,
    counts: RecipeCounts,
    seen: u64,
}

#[derive(Default)]
pub struct RecipeState {
    inner: Mutex<Inner>,
    signatures: Mutex<BTreeMap<(String, PathBuf), signature::Signatures>>,
    renderer: OnceLock<Result<ContentHash, String>>,
    data: OnceLock<ContentHash>,
    career: Mutex<Option<(u64, Arc<Pictures>)>>,
}

struct Pictures {
    db: CareerDb,
    meshless: std::collections::BTreeSet<u32>,
}

fn lock(m: &Mutex<Inner>) -> std::sync::MutexGuard<'_, Inner> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
