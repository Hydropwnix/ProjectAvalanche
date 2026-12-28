//! The snowballs' snow material (`snowball.wesl`: the snow lit by the level light; pull request #185: out of the
//! world's `ride::snowballs`, which throws and draws them, and whose comment holds the port's choice of their look).

use bevy::pbr::{ExtendedMaterial, MaterialExtension, MaterialPlugin};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;

pub type SnowMaterial = ExtendedMaterial<StandardMaterial, SnowLit>;

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct SnowLit {
    #[storage(100, read_only)]
    pub light: Handle<ShaderBuffer>,
    #[uniform(101)]
    pub kind: Vec4,
}

impl MaterialExtension for SnowLit {
    fn fragment_shader() -> ShaderRef {
        "embedded://ssx_bevy/ride/snowball.wesl".into()
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }
}

/// The snow's shader into the embedded assets.
pub fn embed_shaders(app: &mut App) {
    crate::embed_asset(app, "ssx_bevy/ride/snowball.wesl", include_bytes!("snowball.wesl"));
}

/// The shader and the snow's material.
pub fn register(app: &mut App) {
    embed_shaders(app);
    app.add_plugins(MaterialPlugin::<SnowMaterial>::default());
}
