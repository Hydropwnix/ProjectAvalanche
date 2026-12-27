//! The layers' shaders as the game holds them, without a window or a GPU: Bevy's embedded libraries (its
//! `DefaultPlugins` without a window, the log, the audio and a render backend) and the layers' own, registered by the
//! code the game's plugins run at their build (`hooks::shaders::embed`: each module's `ssx_bevy_render::embed_asset`
//! and `load_shader_library` calls, the files compiled into the program) and the shaders the game adds from their text
//! (`hooks::shaders::added`) — for the composition test (`ssx-bevy`'s `tests/wesl_compose.rs`) and the shader-hook
//! check of `mod check` (`ssx-shader-check`, which the release ships beside `ssx-assets`). Nothing is read from the
//! files the program was built from: it runs wherever the game runs (`Docs/architecture/content.md` §15.6).

use std::path::Path;

use bevy::asset::io::AssetSourceId;
use bevy::prelude::{App, AssetId, AssetServer, Assets, DefaultPlugins, Handle, PluginGroup, WindowPlugin, default};
use bevy::render::RenderPlugin;
use bevy::render::settings::{RenderCreation, WgpuSettings};
use bevy::shader::Shader;
use bevy::tasks::block_on;
use bevy::tasks::futures_lite::StreamExt;

use ssx_bevy_render::hooks::sets::CRATE;

/// The asset server's updates a load may take before it is given up (the loads finish in a few).
const MAX_UPDATES: usize = 100_000;

/// Every shader path below `dir` of the embedded asset source (Bevy's and the crate's), sorted.
fn embedded_shader_paths(app: &App, dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
    let server = app.world().resource::<AssetServer>();
    let source =
        server.get_source(AssetSourceId::Name("embedded".into())).map_err(|e| format!("the embedded assets: {e}"))?;
    let reader = source.reader();
    let mut stream =
        block_on(reader.read_directory(dir)).map_err(|e| format!("the embedded folder {}: {e}", dir.display()))?;
    let mut entries = Vec::new();
    while let Some(path) = block_on(stream.next()) {
        entries.push(path);
    }
    entries.sort();
    for path in entries {
        let folder =
            block_on(reader.is_directory(&path)).map_err(|e| format!("the embedded path {}: {e}", path.display()))?;
        if folder {
            embedded_shader_paths(app, &path, out)?;
        } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e == "wesl" || e == "wgsl") {
            out.push(path.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

/// Every shader as Bevy's `ShaderLoader` loads it, by path: Bevy's (registered by `DefaultPlugins`, the game's plugin
/// set without a window, the log and a render backend), the layers' (at their embedded paths, `ssx_bevy/…`, and those
/// the game adds from text at `ssx_bevy/<their path>`), the shader hooks' support modules.
pub fn loaded_shaders() -> Result<Vec<(String, AssetId<Shader>, Shader)>, String> {
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .build()
            .disable::<bevy::log::LogPlugin>()
            .disable::<bevy::winit::WinitPlugin>()
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: bevy::window::ExitCondition::DontExit,
                ..default()
            })
            .set(RenderPlugin {
                render_creation: RenderCreation::Automatic(Box::new(WgpuSettings { backends: None, ..default() })),
                ..default()
            }),
    );
    super::shaders::embed(&mut app);
    app.finish();
    app.cleanup();
    let mut paths = Vec::new();
    embedded_shader_paths(&app, Path::new(""), &mut paths)?;
    let handles: Vec<(String, Handle<Shader>)> = {
        let server = app.world().resource::<AssetServer>();
        paths.into_iter().map(|p| (p.clone(), server.load(format!("embedded://{p}")))).collect()
    };
    let mut updates = 0;
    loop {
        app.update();
        let server = app.world().resource::<AssetServer>();
        let mut waiting = 0;
        for (path, handle) in &handles {
            match server.load_state(handle.id()) {
                bevy::asset::LoadState::Loaded => {}
                bevy::asset::LoadState::Failed(e) => return Err(format!("{path}: {e}")),
                _ => waiting += 1,
            }
        }
        if waiting == 0 {
            break;
        }
        updates += 1;
        if updates >= MAX_UPDATES {
            return Err(format!("{waiting} shaders still loading after {MAX_UPDATES} updates"));
        }
    }
    let mut shaders = app.world_mut().resource_mut::<Assets<Shader>>();
    let mut out = Vec::new();
    for (path, handle) in handles {
        let shader = shaders.get(handle.id()).ok_or_else(|| format!("{path}: loaded, but not among the shaders"))?;
        out.push((path, handle.id(), shader.clone()));
    }
    for shader in super::shaders::added() {
        // a WGSL file at its path below `src`, a WESL file at its embedded path, as the game adds them
        let below = shader.path.trim_start_matches("embedded://").trim_start_matches(&format!("{CRATE}/"));
        let path = format!("{CRATE}/{below}");
        let id = shaders.add(shader.clone()).id();
        out.push((path, id, shader));
    }
    // the shader hooks' support modules (`ssx_bevy_render::hooks`: the families' interfaces and their hooks that
    // change nothing), registered from text as `HooksPlugin` does: every hook flag of the families composes with them
    for (path, text) in ssx_bevy_render::hooks::support_modules() {
        let shader = Shader::from_wesl(text, path.clone());
        let id = shaders.add(shader.clone()).id();
        out.push((path.trim_start_matches("embedded://").to_string(), id, shader));
    }
    Ok(out)
}
