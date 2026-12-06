mod caps;
mod dress;
mod gpu;
mod light;
mod load;
mod render;
mod scene;
mod spec;
mod test_driver;
mod update;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use bevy::camera::visibility::RenderLayers;
use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::extract_component::ExtractComponent;
use bevy::tasks::{AsyncComputeTaskPool, Task};
use ssx_ui::image::ImageData;

use caps::MAX_VIEWS;
use spec::ViewSpec;

use load::{CareerCache, Loaded};

pub const VIEW_LAYER_BASE: usize = 20;
const SLOTS: usize = MAX_VIEWS + 1;
const RENDER_SLOT: usize = MAX_VIEWS;
// PORT(choice): a finished render waits for its asker to take it; at most 16 wait and the oldest is dropped first, so
// an asker that never takes its renders holds no more than 16 images (at most 1024² RGBA each); the console had no
// model view.
const MAX_DONE: usize = 16;

#[derive(Component, Clone, Copy, Debug, ExtractComponent)]
#[extract_app(RenderApp)]
pub struct ModelViewCamera;

pub type GameCamera3d = (With<Camera3d>, Without<ModelViewCamera>);

pub type GameViewTargets = (With<bevy::render::view::ViewTarget>, Without<ModelViewCamera>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ViewId {
    slot: u32,
    serial: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RenderId(u64);

#[derive(Clone, Debug, PartialEq)]
pub enum ViewState {
    Loading,
    Shown,
    Failed(String),
}

struct Slot {
    owner: String,
    serial: u64,
    spec: ViewSpec,
    task: Option<Task<Result<Loaded, String>>>,
    scene: Option<scene::Scene>,
    previous: Option<scene::Scene>,
    failed: Option<String>,
    render: Option<(RenderId, UVec2)>,
    clock: f64,
    closing: bool,
    reading: bool,
}

struct PendingRender {
    id: RenderId,
    owner: String,
    spec: ViewSpec,
    size: UVec2,
}

#[derive(Resource, Default)]
pub struct ModelViews {
    data_root: Option<PathBuf>,
    career: CareerCache,
    slots: [Option<Slot>; SLOTS],
    waiting: VecDeque<PendingRender>,
    done: VecDeque<(RenderId, Result<Arc<ImageData>, String>)>,
    serial: u64,
    shared: Option<scene::Shared>,
    retired: Vec<scene::Scene>,
}

impl ModelViews {
    pub fn set_data_root(&mut self, root: &Path) {
        self.data_root = Some(root.to_path_buf());
    }

    pub fn busy(&self) -> bool {
        self.slots.iter().any(Option::is_some) || !self.waiting.is_empty() || !self.retired.is_empty()
    }

    fn root(&self) -> Result<PathBuf, String> {
        self.data_root.clone().ok_or_else(|| "model views: no data folder is set".to_string())
    }

    fn next_serial(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }

    pub fn open(&mut self, owner: &str, spec: ViewSpec, now: f64) -> Result<ViewId, String> {
        let spec = spec.checked()?;
        let root = self.root()?;
        let Some(slot) = self.slots[..MAX_VIEWS].iter().position(Option::is_none) else {
            return Err(format!("{MAX_VIEWS} model views are open; at most {MAX_VIEWS} live at once"));
        };
        let serial = self.next_serial();
        let task = Some(self.spawn_load(&root, &spec));
        self.slots[slot] = Some(Slot {
            owner: owner.to_string(),
            serial,
            spec,
            task,
            scene: None,
            previous: None,
            failed: None,
            render: None,
            clock: now,
            closing: false,
            reading: false,
        });
        Ok(ViewId { slot: slot as u32, serial })
    }

    fn slot_mut(&mut self, id: ViewId) -> Result<&mut Slot, String> {
        self.slots[..MAX_VIEWS]
            .get_mut(id.slot as usize)
            .and_then(Option::as_mut)
            .filter(|s| s.serial == id.serial && !s.closing)
            .ok_or_else(|| "the model view is closed".to_string())
    }

    pub fn set(&mut self, id: ViewId, spec: ViewSpec, now: f64) -> Result<(), String> {
        let spec = spec.checked()?;
        let root = self.root()?;
        let reload = {
            let s = self.slot_mut(id)?;
            (s.spec.subject != spec.subject || s.spec.clip != spec.clip || s.spec.lighting != spec.lighting)
                .then(|| spec.clone())
        };
        let task = reload.map(|r| self.spawn_load(&root, &r));
        let s = self.slot_mut(id)?;
        if s.spec.clip != spec.clip {
            s.clock = now;
        }
        s.spec = spec;
        if let Some(t) = task {
            s.task = Some(t);
        }
        Ok(())
    }

    pub fn close(&mut self, id: ViewId) {
        if self.slot_mut(id).is_ok() {
            self.retire(id.slot as usize);
        }
    }

    fn retire(&mut self, k: usize) {
        if let Some(s) = self.slots[..MAX_VIEWS].get_mut(k).and_then(Option::take) {
            self.retired.extend(s.scene.into_iter().chain(s.previous));
        }
    }

    pub fn close_owner(&mut self, owner: &str) {
        for k in 0..MAX_VIEWS {
            if self.slots[k].as_ref().is_some_and(|s| s.owner == owner) {
                self.retire(k);
            }
        }
        if let Some(s) = self.slots[RENDER_SLOT].as_mut().filter(|s| s.owner == owner) {
            s.task = None;
            s.closing = true;
        }
        self.waiting.retain(|r| r.owner != owner);
    }

    pub fn state(&self, id: ViewId) -> Option<ViewState> {
        let s =
            self.slots[..MAX_VIEWS].get(id.slot as usize)?.as_ref().filter(|s| s.serial == id.serial && !s.closing)?;
        Some(match (&s.failed, &s.scene) {
            (Some(why), _) => ViewState::Failed(why.clone()),
            (None, Some(scene)) if scene.shown() => ViewState::Shown,
            _ => ViewState::Loading,
        })
    }

    pub fn image_index(id: ViewId) -> usize {
        crate::ui::VIEW_IMAGE_BASE + id.slot as usize
    }

    #[cfg(feature = "scripts")]
    pub fn loading(&self, id: ViewId) -> bool {
        self.slots[..MAX_VIEWS]
            .get(id.slot as usize)
            .and_then(Option::as_ref)
            .is_some_and(|s| s.serial == id.serial && s.task.is_some())
    }

    pub fn waiting(&self, owner: &str) -> usize {
        self.waiting.iter().filter(|r| r.owner == owner).count()
    }

    pub fn render(&mut self, owner: &str, spec: ViewSpec, size: UVec2) -> Result<RenderId, String> {
        let spec = spec.checked()?;
        let size = caps::render_request(size)?;
        self.root()?;
        let queued = self.waiting(owner);
        if queued >= caps::MAX_PENDING_RENDERS {
            return Err(format!("{queued} renders already wait; an owner keeps at most {}", caps::MAX_PENDING_RENDERS));
        }
        let id = RenderId(self.next_serial());
        self.waiting.push_back(PendingRender { id, owner: owner.to_string(), spec, size });
        Ok(id)
    }

    pub fn take_render(&mut self, id: RenderId) -> Option<Result<Arc<ImageData>, String>> {
        let k = self.done.iter().position(|(d, _)| *d == id)?;
        self.done.remove(k).map(|(_, r)| r)
    }

    fn finish(&mut self, id: RenderId, result: Result<Arc<ImageData>, String>) {
        if self.done.len() >= MAX_DONE {
            self.done.pop_front();
        }
        self.done.push_back((id, result));
    }

    fn spawn_load(&self, root: &Path, spec: &ViewSpec) -> Task<Result<Loaded, String>> {
        let (root, cache, spec) = (root.to_path_buf(), self.career.clone(), spec.clone());
        AsyncComputeTaskPool::get().spawn(async move {
            let t = Instant::now();
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| load::load(&root, &cache, &spec)))
                .unwrap_or_else(|_| Err("the subject's loader failed (a panic, caught)".into()))
                .map(|l| Loaded { seconds: t.elapsed().as_secs_f64(), ..l })
        })
    }

    pub fn held(&self) -> u64 {
        let open = self.slots.iter().flatten().flat_map(|s| s.scene.iter().chain(&s.previous));
        open.chain(&self.retired).map(scene::Scene::held).sum()
    }
}

fn layer(slot: usize) -> RenderLayers {
    RenderLayers::layer(VIEW_LAYER_BASE + slot)
}

pub struct ModelViewPlugin;

impl Plugin for ModelViewPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ModelViews>().add_systems(
            PostUpdate,
            (update::update_views, render::request)
                .chain()
                .before(TransformSystems::Propagate)
                .run_if(|v: Res<ModelViews>| v.busy()),
        );
        app.add_systems(
            First,
            follow_level_root.run_if(resource_exists_and_changed::<crate::render::lighting::BigRoot>),
        );
        #[cfg(feature = "net")]
        app.add_systems(
            First,
            follow_session_root.run_if(resource_exists_and_changed::<crate::shell::session_content::SessionRoot>),
        );
        render::register(app);
        gpu::register(app);
        test_driver::register(app);
    }
}

#[cfg(feature = "net")]
fn follow_session_root(root: Res<crate::shell::session_content::SessionRoot>, mut views: ResMut<ModelViews>) {
    views.set_data_root(&root.0);
}

fn follow_level_root(root: Res<crate::render::lighting::BigRoot>, mut views: ResMut<ModelViews>) {
    views.set_data_root(&root.0);
}
