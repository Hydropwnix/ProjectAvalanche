use std::collections::BTreeSet;
use std::sync::{Arc, PoisonError};

use ssx_content::live::view::ViewSpec;
use ssx_content::recipe::cache::{self, Entry};
use ssx_content::recipe::{Job, Ready, RecipeSource, RecipeSubject};
use ssx_content::{ContentHash, ContentId, Layer, Registry};

use super::{Inner, RecipeCounts, RenderJob, Rendered, State, lock};
use crate::career::CareerDb;
use crate::content::GameContent;

enum Outcome {
    Ready(Ready),
    Render(Box<RenderJob>),
    Unkept(Ready, String),
    Failed(String),
}

impl GameContent {
    pub fn recipe_wanted(&self, id: &ContentId) {
        let mut inner = lock(&self.recipes.inner);
        if inner.targets.is_empty() || inner.states.contains_key(id) || !inner.targets.contains_key(id) {
            return;
        }
        let &(p, _) = &inner.targets[id];
        if inner.packages.get(p).is_some_and(|pkg| !pkg.mounted) {
            return;
        }
        inner.states.insert(id.clone(), State::Checking);
        inner.checks.push_back(id.clone());
        inner.counts.wanted += 1;
    }

    pub fn recipe_targets(&self) -> Vec<ContentId> {
        lock(&self.recipes.inner).targets.keys().cloned().collect()
    }

    pub fn recipes_pending(&self) -> bool {
        let generation = self.generation();
        let inner = lock(&self.recipes.inner);
        let kept = inner.packages.iter().any(|p| !p.ready.is_empty());
        !inner.checks.is_empty() || !inner.stores.is_empty() || (kept && inner.seen != generation)
    }

    pub fn recipes_queued(&self) -> usize {
        lock(&self.recipes.inner).jobs.len()
    }

    pub fn recipe_job(&self) -> Option<RenderJob> {
        let mut inner = lock(&self.recipes.inner);
        let job = inner.jobs.pop_front()?;
        inner.states.insert(job.job.target.clone(), State::Rendering);
        Some(job)
    }

    pub fn recipe_rendered(&self, job: RenderJob, result: Result<Rendered, String>) {
        lock(&self.recipes.inner).stores.push_back((job, result));
    }

    pub fn recipe_counts(&self) -> RecipeCounts {
        lock(&self.recipes.inner).counts
    }

    fn renderer_identity(&self) -> Result<ContentHash, String> {
        self.recipes
            .renderer
            .get_or_init(|| {
                let exe = std::env::current_exe().map_err(|e| format!("the executable: {e}"))?;
                ssx_content::hash::hash_file(&exe).map(|(_, h)| h).map_err(|e| format!("{}: {e}", exe.display()))
            })
            .clone()
    }

    fn data_identity(&self) -> ContentHash {
        *self.recipes.data.get_or_init(|| {
            let index = self.big_root().parent().map(|d| d.join("content.tsv"));
            match index.and_then(|i| std::fs::read(i).ok()) {
                Some(bytes) => ContentHash::of(&bytes),
                None => ContentHash::of(self.big_root().to_string_lossy().as_bytes()),
            }
        })
    }

    fn recipe_career(&self) -> Result<Arc<super::Pictures>, String> {
        let generation = self.generation();
        let mut slot = self.recipes.career.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, p)) = slot.as_ref().filter(|(g, _)| *g == generation) {
            return Ok(p.clone());
        }
        let db = CareerDb::load(self.big_root()).map_err(|e| format!("the career's records: {e:#}"))?;
        let mut meshless = super::subject::meshless(self.big_root())?;
        let drawn = self.package_item_keys(&meshless.iter().copied().collect::<Vec<_>>());
        meshless.retain(|k| !drawn.contains_key(k));
        let pictures = Arc::new(super::Pictures { db, meshless });
        *slot = Some((generation, pictures.clone()));
        Ok(pictures)
    }

    fn recipe_job_of(&self, inner_job: (String, ssx_content::recipe::Recipe), id: &ContentId) -> Result<Job, String> {
        let (package, r) = inner_job;
        let subject = match &r.subject {
            RecipeSubject::Named(s) => s.clone(),
            RecipeSubject::Pictured { wearer } => {
                let p = self.recipe_career()?;
                super::subject::pictured(&p.db, self.disc_riders().as_deref(), &p.meshless, id, wearer.as_ref())
                    .map_err(|e| e.to_string())?
            }
        };
        let spec =
            ViewSpec { subject, clip: r.clip.clone(), lighting: r.lighting.clone(), orbit: r.orbit }.checked()?;
        Ok(Job { package, target: id.clone(), spec, width: r.width, height: r.height })
    }

    fn recipe_check(
        &self,
        cache: &cache::RenderCache,
        recipe: (String, ssx_content::recipe::Recipe),
        serial: u64,
        id: &ContentId,
    ) -> Outcome {
        let job = match self.recipe_job_of(recipe, id) {
            Ok(j) => j,
            Err(why) => return Outcome::Failed(why),
        };
        let key = match self.renderer_identity() {
            Ok(r) => cache::key(&job.key_bytes(), &r, &self.data_identity()),
            Err(why) => return Outcome::Failed(why),
        };
        let render = RenderJob { job, key, serial };
        match cache.read(&key, render.job.width, render.job.height) {
            Ok(Some(e)) => match self.reads_signature(&e.reads) {
                Ok(sig) if sig == e.signature => {
                    cache.touch(&key);
                    Outcome::Ready(Ready { key, width: e.width, height: e.height, signature: e.signature })
                }
                Ok(_) => Outcome::Render(Box::new(render)),
                Err(why) => {
                    self.info(format!("content: {id}: its kept render is not reused: {why}"));
                    Outcome::Render(Box::new(render))
                }
            },
            Ok(None) => Outcome::Render(Box::new(render)),
            Err(why) => {
                self.notice(format!("content: {id}: its kept render: {why}"));
                Outcome::Render(Box::new(render))
            }
        }
    }

    fn recipe_store(&self, cache: &cache::RenderCache, job: &RenderJob, result: Result<Rendered, String>) -> Outcome {
        let r = match result {
            Ok(r) => r,
            Err(why) => return Outcome::Failed(why),
        };
        if r.reads.ids.contains(&job.job.target) {
            return Outcome::Failed("its subject draws the texture it replaces".into());
        }
        let other = {
            let inner = lock(&self.recipes.inner);
            r.reads.ids.iter().find(|i| inner.targets.contains_key(*i)).cloned()
        };
        if let Some(other) = other {
            return Outcome::Failed(format!("its subject draws {other}, a rendered texture"));
        }
        let (signature, unkept) = match self.reads_signature(&r.reads) {
            Ok(sig) => (sig, None),
            Err(why) => (ContentHash::of(format!("not kept: {why}").as_bytes()), Some(why)),
        };
        let (width, height) = (job.job.width, job.job.height);
        let entry = Entry { key: job.key, width, height, reads: r.reads, signature, rgba: r.rgba };
        match cache.write(&entry) {
            Ok(pruned) => {
                if pruned.files > 0 {
                    self.info(format!(
                        "content: rendered textures: {} kept renders pruned ({} bytes); {} bytes kept (at most {})",
                        pruned.files, pruned.bytes, pruned.kept, cache.bound
                    ));
                }
                let ready = Ready { key: job.key, width, height, signature };
                match unkept {
                    Some(why) => Outcome::Unkept(ready, why),
                    None => Outcome::Ready(ready),
                }
            }
            Err(why) => Outcome::Failed(format!("not kept: {why}")),
        }
    }
}

impl GameContent {
    pub fn recipes_work(&self) {
        let (serial, cache, checks, stores) = {
            let mut inner = lock(&self.recipes.inner);
            let Some(cache) = inner.cache.clone() else {
                inner.checks.clear();
                inner.stores.clear();
                return;
            };
            let ids: Vec<ContentId> = inner.checks.drain(..).collect();
            let checks: Vec<(ContentId, (String, ssx_content::recipe::Recipe))> = ids
                .into_iter()
                .filter_map(|id| {
                    let &(p, r) = inner.targets.get(&id)?;
                    let pkg = inner.packages.get(p)?;
                    let recipe = (pkg.name.clone(), pkg.recipes.get(r)?.clone());
                    Some((id, recipe))
                })
                .collect();
            let stores: Vec<_> = inner.stores.drain(..).collect();
            (inner.serial, cache, checks, stores)
        };
        let mut outcomes = self.recipes_follow_changes(&cache, serial);
        for (id, recipe) in checks {
            let o = self.recipe_check(&cache, recipe, serial, &id);
            outcomes.push((id, serial, true, o));
        }
        for (job, result) in stores {
            let o = self.recipe_store(&cache, &job, result);
            outcomes.push((job.job.target.clone(), job.serial, false, o));
        }
        let changed = self.recipe_apply(outcomes);
        if !changed.is_empty() {
            {
                let mut registry = self.registry.write().unwrap_or_else(PoisonError::into_inner);
                self.mount_rendered(&mut registry);
            }
            self.note_change(changed);
        }
    }

    fn recipes_follow_changes(&self, cache: &cache::RenderCache, serial: u64) -> Vec<(ContentId, u64, bool, Outcome)> {
        let generation = self.generation();
        let since = std::mem::replace(&mut lock(&self.recipes.inner).seen, generation);
        if since == generation {
            return Vec::new();
        }
        let changed = self.changes_since(since);
        let kept: Vec<(ContentId, Ready, (String, ssx_content::recipe::Recipe))> = {
            let inner = lock(&self.recipes.inner);
            if let Some(ids) = &changed
                && ids.iter().all(|i| inner.targets.contains_key(i))
            {
                return Vec::new();
            }
            let recipe = |id: &ContentId| {
                let &(p, r) = inner.targets.get(id)?;
                let pkg = inner.packages.get(p)?;
                Some((pkg.name.clone(), pkg.recipes.get(r)?.clone()))
            };
            let ready = inner.packages.iter().flat_map(|p| p.ready.iter());
            ready.filter_map(|(id, r)| Some((id.clone(), *r, recipe(id)?))).collect()
        };
        let mut out = Vec::new();
        for (id, ready, recipe) in kept {
            let moved = match cache.read(&ready.key, ready.width, ready.height) {
                Ok(Some(e)) => {
                    let touched = changed
                        .as_ref()
                        .is_none_or(|c| c.iter().any(|i| e.reads.ids.contains(i) || e.reads.kinds.contains(&i.kind())));
                    touched && !matches!(self.reads_signature(&e.reads), Ok(s) if s == ready.signature)
                }
                Ok(None) | Err(_) => true,
            };
            if moved {
                match self.recipe_job_of(recipe, &id) {
                    Ok(job) => {
                        let render = RenderJob { job, key: ready.key, serial };
                        out.push((id, serial, false, Outcome::Render(Box::new(render))));
                    }
                    Err(why) => out.push((id, serial, false, Outcome::Failed(why))),
                }
            }
        }
        out
    }

    fn recipe_apply(&self, outcomes: Vec<(ContentId, u64, bool, Outcome)>) -> BTreeSet<ContentId> {
        let mut changed = BTreeSet::new();
        let mut lines = Vec::new();
        let mut inner = lock(&self.recipes.inner);
        for (id, serial, checked, o) in outcomes {
            if serial != inner.serial {
                continue;
            }
            let Some(&(p, _)) = inner.targets.get(&id) else { continue };
            let ready = |inner: &mut Inner, r: Ready| {
                inner.states.insert(id.clone(), State::Ready);
                if let Some(pkg) = inner.packages.get_mut(p) {
                    pkg.ready.insert(id.clone(), r);
                }
            };
            match o {
                Outcome::Ready(r) => {
                    ready(&mut inner, r);
                    if checked {
                        inner.counts.reused += 1;
                    } else {
                        inner.counts.rendered += 1;
                        let file = inner.cache.as_ref().and_then(|c| c.path(&r.key).file_name().map(|n| n.to_owned()));
                        let file = file.map_or_else(String::new, |f| format!(", {}", f.to_string_lossy()));
                        lines.push((
                            false,
                            format!("content: {id}: rendered and kept ({} x {}{file})", r.width, r.height),
                        ));
                    }
                    changed.insert(id);
                }
                Outcome::Unkept(r, why) => {
                    ready(&mut inner, r);
                    inner.counts.rendered += 1;
                    inner.counts.unkept += 1;
                    lines.push((false, format!("content: {id}: rendered; rendered again next start ({why})")));
                    changed.insert(id);
                }
                Outcome::Render(job) => {
                    if inner.states.get(&id) == Some(&State::Ready) {
                        inner.counts.followed += 1;
                    }
                    inner.states.insert(id, State::Queued);
                    inner.jobs.push_back(*job);
                }
                Outcome::Failed(why) => {
                    inner.states.insert(id.clone(), State::Failed);
                    if inner.packages.get_mut(p).is_some_and(|pkg| pkg.ready.remove(&id).is_some()) {
                        changed.insert(id.clone());
                    }
                    inner.counts.failed += 1;
                    lines.push((true, format!("content: {id}: not rendered: {why}; the texture below it is drawn")));
                }
            }
        }
        drop(inner);
        for (problem, line) in lines {
            if problem { self.notice(line) } else { self.info(line) }
        }
        changed
    }

    pub(in crate::content) fn mount_rendered(&self, registry: &mut Registry) {
        let aside = self.view_set_aside(Layer::ClientMods);
        let mut inner = lock(&self.recipes.inner);
        let cache = inner.cache.clone();
        for p in inner.packages.iter_mut() {
            match &cache {
                Some(c) if !(aside && p.layer == Layer::ClientMods) => {
                    let source = RecipeSource::new(&p.name, c.clone(), p.ready.clone());
                    p.mounted = registry.mount_rendered(p.layer, &p.name, Box::new(source));
                }
                _ => {
                    registry.unmount_beside(p.layer, &ssx_content::recipe::source_name(&p.name));
                    p.mounted = false;
                }
            }
        }
    }

    pub(in crate::content) fn recipes_follow_policy(&self) -> (BTreeSet<ContentId>, Vec<(String, Vec<ContentId>)>) {
        {
            let mut registry = self.registry.write().unwrap_or_else(PoisonError::into_inner);
            self.mount_rendered(&mut registry);
        }
        let aside = self.view_set_aside(Layer::ClientMods);
        let inner = lock(&self.recipes.inner);
        let mut moved = BTreeSet::new();
        let mut named = Vec::new();
        for (pi, p) in inner.packages.iter().enumerate().filter(|(_, p)| p.layer == Layer::ClientMods) {
            let ids: Vec<ContentId> =
                inner.targets.iter().filter(|(_, (i, _))| *i == pi).map(|(id, _)| id.clone()).collect();
            moved.extend(p.ready.keys().cloned());
            if aside && !ids.is_empty() {
                named.push((p.name.clone(), ids));
            }
        }
        (moved, named)
    }
}
