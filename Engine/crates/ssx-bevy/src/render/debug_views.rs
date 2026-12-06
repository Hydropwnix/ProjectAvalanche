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
            .add_systems(Update, (toggle_wireframe, crate::render::terrain::wireframes()).chain());
    }
}

pub fn render_plugin() -> bevy::render::RenderPlugin {
    use bevy::render::render_resource::WgpuFeatures;
    use bevy::render::settings::RenderCreation;
    let mut plugin = crate::shell::level::render_plugin();
    if let RenderCreation::Automatic(settings) = &mut plugin.render_creation {
        settings.features |= WgpuFeatures::POLYGON_MODE_LINE;
    }
    plugin
}

fn toggle_wireframe(keys: Res<ButtonInput<KeyCode>>, mut config: ResMut<WireframeConfig>) {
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
    fn the_games_levels_have_no_debug_views() {
        use bevy::pbr::wireframe::{WireframeConfig, WireframePlugin};
        use bevy::prelude::*;
        let base = || {
            let mut app = App::new();
            app.add_plugins(
                DefaultPlugins
                    .build()
                    .disable::<bevy::log::LogPlugin>()
                    .disable::<bevy::winit::WinitPlugin>()
                    .disable::<bevy::audio::AudioPlugin>()
                    .disable::<bevy::gilrs::GilrsPlugin>()
                    .set(WindowPlugin {
                        primary_window: None,
                        exit_condition: bevy::window::ExitCondition::DontExit,
                        ..default()
                    })
                    .set(bevy::render::RenderPlugin {
                        render_creation: RenderCreation::Automatic(Box::new(bevy::render::settings::WgpuSettings {
                            backends: None,
                            ..default()
                        })),
                        ..default()
                    }),
            );
            crate::shell::level::register(&mut app, crate::shell::level::Registration::default());
            app
        };
        let game = base();
        assert!(!game.is_plugin_added::<WireframePlugin>());
        assert!(!game.world().contains_resource::<WireframeConfig>());
        let mut viewer = base();
        viewer.add_plugins(super::DebugViewsPlugin { wireframe: true });
        assert!(viewer.is_plugin_added::<WireframePlugin>());
        assert!(viewer.world().get_resource::<WireframeConfig>().is_some_and(|c| c.global));
    }

    #[test]
    fn only_the_viewer_asks_for_line_polygons() {
        assert_eq!(features(crate::shell::level::render_plugin()), WgpuFeatures::ADDRESS_MODE_CLAMP_TO_BORDER);
        assert_eq!(
            features(super::render_plugin()),
            WgpuFeatures::ADDRESS_MODE_CLAMP_TO_BORDER | WgpuFeatures::POLYGON_MODE_LINE
        );
    }
}
