//! The layers' shaders, as the game holds them, in one list: each module's registrations (`embed_shaders`: its
//! `ssx_bevy_render::embed_asset` and `load_shader_library` calls, which its plugin runs at its build) and the shaders
//! the game adds from their text (`added_shaders`, which its setup adds). The files are compiled into the program;
//! nothing reads them at run time. The shader hooks' check (`ssx-shader-check`, through `hooks::headless`) composes a
//! hook with exactly these, so the program the release ships beside `ssx-assets` needs no source tree (round modfix2;
//! `Docs/architecture/content.md` §15.6). `ssx-bevy`'s `tests/wesl_compose.rs` holds the list to the layers' shader
//! files.

use bevy::prelude::App;
use bevy::shader::Shader;

/// Every module's shaders registered into `app`'s embedded assets, as the plugins' builds register them.
pub fn embed(app: &mut App) {
    ssx_bevy_world::particles::render::embed_shaders(app);
    ssx_bevy_render::materials::shadow_query::embed_shaders(app);
    ssx_bevy_render::geotags::embed_shaders(app);
    ssx_bevy_render::hooks::embed_shaders(app);
    ssx_bevy_render::lighting::game::embed_shaders(app);
    ssx_bevy_render::lighting::local::embed_shaders(app);
    ssx_bevy_render::objects::foreground::embed_shaders(app);
    ssx_bevy_render::objects::material::embed_shaders(app);
    ssx_bevy_render::post::embed_shaders(app);
    ssx_bevy_render::post::fsr::embed_shaders(app);
    ssx_bevy_render::ribbons::embed_shaders(app);
    ssx_bevy_render::sky::embed_shaders(app);
    ssx_bevy_render::terrain::material::embed_shaders(app);
    ssx_bevy_render::materials::heli::embed_shaders(app);
    ssx_bevy_render::materials::snow::embed_shaders(app);
    ssx_bevy_render::materials::ghost::embed_shaders(app);
    ssx_bevy_render::materials::character::embed_shaders(app);
}

/// Every shader the game adds from its text, once each (the screen fade's is the UI's and the globe's).
pub fn added() -> Vec<Shader> {
    let mut out: Vec<Shader> = Vec::new();
    let all = [
        ssx_bevy_world::model_view::gpu::added_shaders().to_vec(),
        ssx_bevy_ui::gpu::added_shaders().to_vec(),
        ssx_bevy_ui::fade::added_shaders().to_vec(),
        ssx_bevy_ui::gpu::mouse_cursor::added_shaders().to_vec(),
        ssx_bevy_ui::intro::added_shaders().to_vec(),
        ssx_bevy_ui::globe::render::added_shaders().to_vec(),
    ];
    for shader in all.into_iter().flatten() {
        if !out.iter().any(|s| s.path == shader.path) {
            out.push(shader);
        }
    }
    out
}
