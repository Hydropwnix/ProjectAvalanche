use bevy::pbr::wireframe::{WireframeConfig, WireframePlugin};
use bevy::prelude::*;

const WIREFRAME: Color = Color::srgb(0.08, 0.12, 0.22);

// PORT(choice): the wireframe and the terrain's debug shadings belong to the asset viewer and its test ride, the
// development tool; the game has neither, by any option, key or settings file. They let a player see through a
// Darkness event or a whiteout, offline and online: Snake Bite's Survive It with the head lamp out, the mean grey of
// the scene 4 / 8 / 12 s after the GO, the game's 2.0 / 4.5 / 10.8 (the original 2.6 / 3.8 / 8.1), Shading Height
// 47.7 / 59.7 / 76.9, Material 28.9 / 48.8 / 53.4 (Bevy's `StandardMaterial` outside the game's lighting), the
// wireframe 2.75 / 6.10 / 11.18 (round darkloop1). The console had no such views.
pub struct DebugViewsPlugin {
    pub wireframe: bool,
}

impl Plugin for DebugViewsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(WireframePlugin::default())
            .insert_resource(WireframeConfig { global: self.wireframe, default_color: WIREFRAME, ..default() })
            .add_systems(Update, (toggle_wireframe, crate::terrain::wireframes()).chain());
    }
}

// PORT(choice): the colour-cube bypass is the asset viewer's and its test ride's, read at their start alone; the game
// never reads `SSX_POST_LUT` (until round modhooks2 it did: an environment switch undid the night grade). The night
// presets' cube darkens the low values, which is play in a Darkness event: Snake Bite's Survive It with the head lamp
// out, the mean grey of the scene 4 / 8 / 12 s after the GO, the game's 2.0 / 4.5 / 10.8 (the original 2.6 / 3.8 /
// 8.1), without the cube 13.4 / 18.6 / 28.1 (round darkloop1). The console had no such switch.
pub fn colour_cubes() -> crate::post::ColourCubes {
    if crate::post::env_is("SSX_POST_LUT", "identity") {
        crate::post::ColourCubes::ViewerIdentity
    } else {
        crate::post::ColourCubes::Game
    }
}

pub fn render_plugin() -> bevy::render::RenderPlugin {
    use bevy::render::render_resource::WgpuFeatures;
    use bevy::render::settings::RenderCreation;
    let mut plugin = ssx_bevy_core::render_setup::render_plugin();
    if let RenderCreation::Automatic(settings) = &mut plugin.render_creation {
        settings.features |= WgpuFeatures::POLYGON_MODE_LINE;
    }
    plugin
}

pub fn toggle_wireframe(keys: Res<ButtonInput<KeyCode>>, mut config: ResMut<WireframeConfig>) {
    if keys.just_pressed(KeyCode::KeyF) {
        config.global = !config.global;
    }
}

#[cfg(test)]
mod tests {
    use bevy::render::render_resource::WgpuFeatures;
    use bevy::render::settings::RenderCreation;

    fn features(plugin: bevy::render::RenderPlugin) -> WgpuFeatures {
        let RenderCreation::Automatic(settings) = plugin.render_creation else {
            panic!("the programs let Bevy create their renderer");
        };
        settings.features
    }

    #[test]
    fn only_the_viewer_asks_for_line_polygons() {
        assert_eq!(features(ssx_bevy_core::render_setup::render_plugin()), WgpuFeatures::ADDRESS_MODE_CLAMP_TO_BORDER);
        assert_eq!(
            features(super::render_plugin()),
            WgpuFeatures::ADDRESS_MODE_CLAMP_TO_BORDER | WgpuFeatures::POLYGON_MODE_LINE
        );
    }
}
