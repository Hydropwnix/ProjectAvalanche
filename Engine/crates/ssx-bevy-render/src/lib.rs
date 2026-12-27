use std::path::{Path, PathBuf};

use bevy::asset::AssetServer;
use bevy::prelude::{App, Handle};
use bevy::shader::Shader;

pub(crate) fn embed_asset(app: &mut App, asset_path: &str, bytes: &'static [u8]) {
    let registry = app.world_mut().resource_mut::<bevy::asset::io::embedded::EmbeddedAssetRegistry>();
    registry.insert_asset(PathBuf::new(), Path::new(asset_path), bytes);
}

pub(crate) fn load_shader_library(app: &mut App, asset_path: &str, bytes: &'static [u8]) {
    let registry = app.world_mut().resource_mut::<bevy::asset::io::embedded::EmbeddedAssetRegistry>();
    registry.insert_asset(PathBuf::new(), Path::new(asset_path), bytes);
    let server = app.world().resource::<AssetServer>();
    let handle: Handle<Shader> = server.load(format!("embedded://{asset_path}"));
    std::mem::forget(handle);
}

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
#[cfg(test)]
mod texture_slots_tests;
pub mod uploads;
pub mod warm_up;
