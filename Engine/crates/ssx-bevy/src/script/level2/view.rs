mod converge;
#[cfg(test)]
mod tests;
mod user;

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::prelude::*;
use ssx_content::live::LiveId;
use ssx_script::host::game::GameFrame;
use ssx_script::host::game::view::{ImageOutcome, ViewSpec, ViewSync, ViewsFrame};
use ssx_ui::image::ImageData;

use crate::model_view::{ModelViews, RenderId, ViewId};

struct Open {
    id: Option<ViewId>,
    version: u64,
    spec: ViewSpec,
    failed: Option<String>,
}

pub(crate) enum LiveImage {
    View(usize),
    Picture(Arc<ImageData>),
}

#[derive(Default)]
pub(crate) struct Views {
    wanted: Option<Arc<ViewSync>>,
    open: BTreeMap<(String, u32), Open>,
    pictures: BTreeMap<(String, String), (u64, Arc<ImageData>)>,
    running: BTreeMap<(String, String), (u64, RenderId)>,
    done: BTreeMap<(String, String), ImageOutcome>,
    users: user::UserImages,
    report: Arc<ViewsFrame>,
    clear: bool,
    logged: (usize, usize, u64, u64),
}

impl Views {
    pub(in crate::script) fn take(&mut self, wanted: &mut Option<Arc<ViewSync>>) {
        if let Some(w) = wanted.take() {
            self.wanted = Some(w);
        }
    }

    pub(in crate::script) fn clear(&mut self) {
        self.wanted = None;
        self.clear = true;
    }

    pub(super) fn fill(&self, f: &mut GameFrame) {
        f.views = self.report.clone();
    }

    pub(super) fn picture(&self, package: &str, name: &str) -> Option<(u64, Arc<ImageData>)> {
        self.pictures.get(&(package.to_string(), name.to_string())).map(|(serial, p)| (*serial, p.clone()))
    }

    pub(crate) fn resolve(&self, id: &LiveId) -> Option<LiveImage> {
        match id {
            LiveId::View { package, n } => {
                let open = self.open.get(&(package.clone(), *n))?;
                open.id.map(|v| LiveImage::View(ModelViews::image_index(v)))
            }
            LiveId::Generated { package, name } => {
                self.pictures.get(&(package.clone(), name.clone())).map(|(_, p)| LiveImage::Picture(p.clone()))
            }
            LiveId::User { package, kind, name } => self.users.resolve(package, *kind, name).map(LiveImage::Picture),
        }
    }
}

pub(in crate::script) fn run(mut level2: ResMut<super::Level2>, mut engine: ResMut<ModelViews>, time: Res<Time<Real>>) {
    let v = &mut level2.views;
    if std::mem::take(&mut v.clear) {
        for o in std::mem::take(&mut v.open).into_values() {
            if let Some(id) = o.id {
                engine.close(id);
            }
        }
        v.pictures.clear();
        v.running.clear();
        v.done.clear();
        v.users.clear();
    }
    let wanted = v.wanted.clone().unwrap_or_default();
    converge::views(v, &wanted, &mut engine, time.elapsed_secs_f64());
    converge::images(v, &wanted, &mut engine);
    v.users.run(&wanted.user_images, time.elapsed());
    let mut report = converge::report(v, &engine);
    report.users = v.users.report().clone();
    if *v.report != report {
        v.report = Arc::new(report);
    }
    let bytes = v.pictures.values().map(|(_, p)| p.rgba.len() as u64).sum();
    let now = (v.open.len(), v.pictures.len(), bytes, engine.held());
    if now != v.logged {
        v.logged = now;
        info!(
            "scripts' model views: {} open, {} generated images ({} bytes); GPU bytes held {}",
            now.0, now.1, now.2, now.3
        );
    }
}
