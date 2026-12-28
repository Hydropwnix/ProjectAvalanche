//! The world's rendering (pull request #185: out of `ssx-bevy`): terrain, objects, the game's lighting and shadows,
//! sky, post chain, snow tracks, the geotags, the racers' ribbon trails and the materials the world's drawn things use
//! (the riders', the ghosts', the helicopter's, the snowballs', the particles' shadow query).

use std::path::{Path, PathBuf};

use bevy::asset::AssetServer;
use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::prelude::{App, Handle};
use bevy::shader::Shader;

pub mod alloc_report;
pub mod anisotropy;
pub mod bind_cache;
pub mod buffers;
pub mod debug_views;
pub mod device_poll;
pub mod fx_states;
pub mod gbuffer;
pub mod geotags;
pub mod hooks;
pub mod lighting;
pub mod materials;
pub mod objects;
pub mod post;
pub mod reload;
pub mod ribbons;
pub mod scene;
pub mod shadows;
pub mod sky;
pub mod snow_tracks;
pub mod surface_guard;
pub mod swap_chain;
pub mod terrain;
// the readers against `ssx_assets::texture_slots`, the rules `texture check` lists their uses by (modtex1)
#[cfg(test)]
mod texture_slots_tests;
pub mod uploads;
pub mod warm_up;

/// A shader file compiled into the program as the embedded asset `embedded://<asset_path>`: what Bevy's
/// `embedded_asset!` does (`bevy_asset` 0.20 `io/embedded/mod.rs` 352–365; without its `embedded_watcher` feature,
/// which the port does not build, the watched path is empty, 379–384), with the path given whole. The layers keep the
/// paths the shaders had in one crate (`ssx_bevy/<module path>/<file>`), which the macro would derive from the calling
/// crate's name and the file's place in it: the modules' `import` paths, the hooks' entry modules (`hooks::sets`) and a
/// mod's shader paths name them.
pub fn embed_asset(app: &mut App, asset_path: &str, bytes: &'static [u8]) {
    let registry = app.world_mut().resource_mut::<EmbeddedAssetRegistry>();
    registry.insert_asset(PathBuf::new(), Path::new(asset_path), bytes);
}

/// [`embed_asset`] and the module loaded for good, so another module can import it: what Bevy's `load_shader_library!`
/// does (`bevy_shader` 0.20 `lib.rs` 27–39: the embedded asset, its handle loaded and forgotten).
pub fn load_shader_library(app: &mut App, asset_path: &str, bytes: &'static [u8]) {
    embed_asset(app, asset_path, bytes);
    let handle: Handle<Shader> = app.world().resource::<AssetServer>().load(format!("embedded://{asset_path}"));
    std::mem::forget(handle);
}
