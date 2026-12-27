use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

use bevy::asset::{Asset, AssetId, Assets};
use bevy::image::Image;
use bevy::log::{info, warn};
use bevy::prelude::{App, IntoScheduleConfigs, Local, Plugin, Res, ResMut, Resource, Update};
use bevy::render::render_resource::TextureUsages;
use ssx_assets::content::GameContent;
use ssx_assets::content::dev::DevWatch;
use ssx_content::ContentId;

use crate::render::reload::{ContentReload, reload_jobs};

mod audio;
mod consumers;
mod m4;
mod overlay;
pub(crate) mod ui_content;

pub use overlay::DevOverlay;

type Rebuilt = Vec<(AssetId<Image>, Vec<ContentId>, anyhow::Result<Image>)>;

#[derive(Resource, Default)]
struct Replaced(u64);

#[derive(Resource)]
pub(crate) struct ReloadState {
    big_root: PathBuf,
    content: Arc<GameContent>,
    pending: Option<Mutex<Receiver<Rebuilt>>>,
}

pub struct ReloadPlugin {
    pub big_root: PathBuf,
    pub watch: Option<Arc<DevWatch>>,
}

impl Plugin for ReloadPlugin {
    fn build(&self, app: &mut App) {
        crate::render::reload::start_tracking();
        let content = GameContent::of(&self.big_root);
        app.insert_resource(ReloadState { big_root: self.big_root.clone(), content, pending: None })
            .init_resource::<ContentReload>()
            .init_resource::<Replaced>()
            .add_systems(Update, (follow_content, apply_images).chain())
            .add_systems(
                Update,
                (
                    consumers::particles,
                    consumers::globe,
                    consumers::ui_images,
                    ui_content::ui_content,
                    consumers::snow_noise,
                    consumers::objects,
                    m4::presentation,
                    audio::follow,
                    overlay::update,
                )
                    .after(follow_content),
            );
        if let Some(watch) = &self.watch {
            app.insert_resource(DevOverlay(watch.clone())).add_systems(bevy::prelude::Startup, overlay::spawn);
        }
        use crate::render::geotags::GeotagMaterial;
        use crate::render::objects::foreground::ForegroundMaterial;
        use crate::render::objects::material::ObjectMaterial;
        use crate::render::terrain::material::TerrainMaterial;
        use crate::rider::ghosts::GhostMaterial;
        use crate::rider::material::CharacterMaterial;
        app.add_systems(
            Update,
            (
                touch::<TerrainMaterial>,
                touch::<ObjectMaterial>,
                touch::<ForegroundMaterial>,
                touch::<CharacterMaterial>,
                touch::<GhostMaterial>,
                touch::<GeotagMaterial>,
            )
                .after(apply_images),
        );
    }
}

fn follow_content(
    mut state: ResMut<ReloadState>,
    mut reload: ResMut<ContentReload>,
    images: Res<Assets<Image>>,
    uploads: Option<Res<crate::render::uploads::LevelUploads>>,
) {
    let content = state.content.clone();
    let generation = content.generation();
    if generation == reload.generation || state.pending.is_some() || uploads.is_some_and(|u| u.pending()) {
        return;
    }
    let ids = content.changes_since(reload.generation);
    *reload = ContentReload { generation, ids: ids.clone() };
    let jobs = reload_jobs(&ids, &images);
    if jobs.is_empty() {
        return;
    }
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let built = jobs.into_iter().map(|(asset, r)| (asset, r.ids.clone(), (r.build)())).collect();
        let _ = tx.send(built);
    });
    state.pending = Some(Mutex::new(rx));
}

fn apply_images(mut state: ResMut<ReloadState>, mut images: ResMut<Assets<Image>>, mut replaced: ResMut<Replaced>) {
    let got = match &state.pending {
        Some(rx) => match rx.lock().ok().and_then(|r| r.try_recv().ok()) {
            Some(got) => got,
            None => return,
        },
        None => return,
    };
    state.pending = None;
    let mut n = 0;
    for (asset, ids, result) in got {
        match result {
            Ok(mut image) if images.contains(asset) => {
                image.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING;
                if images.insert(asset, image).is_ok() {
                    n += 1;
                }
            }
            Ok(_) => {}
            Err(e) => warn!(
                "mod-dev: {} not rebuilt: {e:#}",
                ids.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
            ),
        }
    }
    if n > 0 {
        replaced.0 += 1;
        info!("mod-dev: {n} images rebuilt");
    }
}

fn touch<M: Asset>(replaced: Res<Replaced>, mut seen: Local<u64>, mut assets: ResMut<Assets<M>>) {
    if replaced.0 == *seen {
        return;
    }
    *seen = replaced.0;
    for _ in assets.iter_mut() {}
}
