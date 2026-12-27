//! Hot reload of textures (`avalanche-game --mod-dev`, and client packages with scripts: their run-time overrides,
//! `content.override`): every image built from content ids is kept with how to build it again (render's `reload`
//! ledger, only while reloading is on); when the content's generation moves (a package swapped by
//! `ssx_assets::content::dev`, a package's run-time overrides mounted or taken down), the images of the changed ids are
//! built again on a worker thread and replace their assets, every material type that binds such images is prepared
//! again, and the consumers that are not images in `Assets<Image>` (particles, the globe, the UI's images, the snow
//! tracks' noise) follow [`ContentReload`]. Port feature, not in the original (`Docs/architecture/content.md` §12.6).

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
use ssx_bevy_render::reload::{ContentReload, reload_jobs};
use ssx_content::ContentId;

mod audio;
mod consumers;
mod m4;
mod overlay;
pub(crate) mod ui_content;

pub use overlay::DevOverlay;

/// A worker's rebuilt images: the asset, its ids, the image or why it failed.
type Rebuilt = Vec<(AssetId<Image>, Vec<ContentId>, anyhow::Result<Image>)>;

/// Counts the rounds of replaced images; the material types are prepared again when it moves.
#[derive(Resource, Default)]
struct Replaced(u64);

/// The data folder followed, and the rebuild running on a worker thread.
#[derive(Resource)]
pub(crate) struct ReloadState {
    big_root: PathBuf,
    /// The data folder's content (looked up once, not every frame).
    content: Arc<GameContent>,
    pending: Option<Mutex<Receiver<Rebuilt>>>,
}

/// Turns reloading on for the data folder `big_root`: the game with `--mod-dev` (with the watched package's overlay,
/// `watch`), or with client packages with scripts (their run-time overrides; no overlay).
pub struct ReloadPlugin {
    pub big_root: PathBuf,
    pub watch: Option<Arc<DevWatch>>,
}

impl Plugin for ReloadPlugin {
    fn build(&self, app: &mut App) {
        ssx_bevy_render::reload::start_tracking();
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
        use ssx_bevy_render::geotags::GeotagMaterial;
        use ssx_bevy_render::materials::character::CharacterMaterial;
        use ssx_bevy_render::materials::ghost::GhostMaterial;
        use ssx_bevy_render::objects::foreground::ForegroundMaterial;
        use ssx_bevy_render::objects::material::ObjectMaterial;
        use ssx_bevy_render::terrain::material::TerrainMaterial;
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

/// A new generation: the images of its ids are built again on a worker thread; the other consumers see it. It waits
/// while a level's textures are still queued (`render::uploads`): their recipes are kept, their assets not yet there.
fn follow_content(
    mut state: ResMut<ReloadState>,
    mut reload: ResMut<ContentReload>,
    images: Res<Assets<Image>>,
    uploads: Option<Res<ssx_bevy_render::uploads::LevelUploads>>,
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

/// The rebuilt images replace their assets: a new GPU texture each — Bevy writes a replacement with an equal
/// descriptor into the old texture, level 0 of each layer only (`bevy_render` 0.20 `GpuImage::prepare_asset`); without
/// `COPY_DST` in the descriptor it makes a new texture with every level and layer.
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

/// Prepares every material of `M` again when images were replaced (their bind groups name the old textures).
fn touch<M: Asset>(replaced: Res<Replaced>, mut seen: Local<u64>, mut assets: ResMut<Assets<M>>) {
    if replaced.0 == *seen {
        return;
    }
    *seen = replaced.0;
    for _ in assets.iter_mut() {}
}
