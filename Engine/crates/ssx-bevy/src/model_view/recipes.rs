use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;

use bevy::log::{info, warn};
use bevy::math::UVec2;
use bevy::prelude::{Local, Res, ResMut};
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use bevy::time::{Real, Time};
use ssx_assets::content::GameContent;
use ssx_assets::content::recipes::{RecipeCounts, RenderJob, Rendered};
use ssx_content::live::view::RENDERS_PER_SECOND;

use super::{ModelViews, RenderId};

const OWNER: &str = "render recipes";

#[derive(Default)]
pub(super) struct Recipes {
    root: Option<(PathBuf, Arc<GameContent>)>,
    work: Option<Task<()>>,
    current: Option<(RenderId, RenderJob, f64)>,
    starts: VecDeque<f64>,
    logged: RecipeCounts,
    first: Option<f64>,
    draw_all: bool,
    peak_held: u64,
}

// PORT(choice): a test option of the port (`SSX_RECIPES_DRAW_ALL=1`): every texture the mounted recipes replace is
// asked for once, as though each was drawn, so one unattended run renders a package's whole set (the disc's 1 555
// equipment icons that picture a model) and its log states the numbers; the game draws only what its screens show.
// The console had no rendered textures.
const DRAW_ALL: &str = "SSX_RECIPES_DRAW_ALL";

pub(super) fn follow(mut views: ResMut<ModelViews>, mut state: Local<Recipes>, time: Res<Time<Real>>) {
    let Some(root) = views.data_root.clone() else { return };
    if state.root.as_ref().is_none_or(|(r, _)| *r != root) {
        let draw_all = std::env::var(DRAW_ALL).is_ok_and(|v| v == "1");
        *state = Recipes { root: Some((root.clone(), GameContent::of(&root))), draw_all, ..Recipes::default() };
    }
    let Some((_, content)) = state.root.clone() else { return };
    let now = time.elapsed_secs_f64();
    if state.draw_all && content.recipe_counts().targets > 0 {
        state.draw_all = false;
        let targets = content.recipe_targets();
        info!("render recipes: {DRAW_ALL}: all {} textures the recipes replace asked for", targets.len());
        for id in &targets {
            content.recipe_wanted(id);
        }
    }
    if state.work.as_mut().is_some_and(|t| block_on(poll_once(t)).is_some()) {
        state.work = None;
    }
    if state.work.is_none() && content.recipes_pending() {
        let c = content.clone();
        state.work = Some(AsyncComputeTaskPool::get().spawn(async move {
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| c.recipes_work())).is_err() {
                warn!("render recipes: a lookup or store failed (a panic, caught)");
            }
        }));
    }
    if let Some((id, job, started)) = state.current.take() {
        match views.take_render(id) {
            None => state.current = Some((id, job, started)),
            Some(result) => {
                let target = job.job.target.clone();
                let result = result.map(|image| {
                    let reads = views
                        .take_render_reads(id)
                        .unwrap_or_else(|| ssx_content::reads::Reads { overflow: true, ..Default::default() });
                    Rendered { rgba: image.rgba.clone(), reads }
                });
                state.peak_held = state.peak_held.max(views.held());
                match &result {
                    Ok(r) => info!(
                        "render recipes: {target} rendered in {:.2} s ({} ids read; {} bytes of the model views' GPU \
                         memory held)",
                        now - started,
                        r.reads.ids.len(),
                        views.held()
                    ),
                    Err(why) => warn!("render recipes: {target}: {why}"),
                }
                content.recipe_rendered(job, result);
            }
        }
    }
    while state.starts.front().is_some_and(|&t| now - t >= 1.0) {
        state.starts.pop_front();
    }
    if state.current.is_none()
        && state.starts.len() < RENDERS_PER_SECOND
        && let Some(job) = content.recipe_job()
    {
        let size = UVec2::new(job.job.width, job.job.height);
        match views.render(OWNER, job.job.spec.clone(), size) {
            Ok(id) => {
                state.starts.push_back(now);
                state.current = Some((id, job, now));
            }
            Err(why) => content.recipe_rendered(job, Err(why)),
        }
    }
    let counts = content.recipe_counts();
    if counts.wanted > 0 && state.first.is_none() {
        state.first = Some(now);
    }
    let idle = state.current.is_none() && state.work.is_none() && !content.recipes_pending();
    if counts != state.logged && idle && content.recipes_queued() == 0 {
        let since = state.first.map_or(0.0, |f| now - f);
        info!(
            "render recipes: {} textures; {} drawn, {} from the cache without rendering, {} rendered ({} not kept, {} \
             again for changed content), {} failed, {} recipes left out ({since:.1} s since the first draw; at most {} \
             bytes of the model views' GPU memory held after a render)",
            counts.targets,
            counts.wanted,
            counts.reused,
            counts.rendered,
            counts.unkept,
            counts.followed,
            counts.failed,
            counts.refused,
            state.peak_held
        );
        state.logged = counts;
    }
}
