use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;
use bevy::shader::{Shader, ShaderLoader};
use ssx_bevy_render::hooks::compose;
use ssx_bevy_render::hooks::compose::{DeviceCaps, variant_modules};
use ssx_bevy_render::hooks::runtime::{
    HookQueue, HookRequest, HookState, Variant, clear_requests, finish, hook_hash, request, start_with, state,
};
use ssx_bevy_render::hooks::{closure, sets::CRATE};
use ssx_content::shader::HookFamily;
use wesl::syntax::ModulePath;

use crate::hooks::headless::loaded_shaders;

const COMPOSE_LIMIT: std::time::Duration = std::time::Duration::from_secs(60);

fn serial() -> std::sync::MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

const GHOST_ENTRY: &str = "ssx_bevy/rider/ghost/ghost.wesl";

fn caps() -> DeviceCaps {
    DeviceCaps::of(
        "required features, downlevel limits",
        wgpu::Features::ADDRESS_MODE_CLAMP_TO_BORDER,
        &wgpu::Limits::downlevel_defaults(),
        wgpu::DownlevelCapabilities::default().flags,
    )
}

fn embed(app: &App, path: &str, shader: &Shader) {
    let registry = app.world().resource::<EmbeddedAssetRegistry>();
    registry.insert_asset(PathBuf::from(path), Path::new(path), shader.source.as_str().as_bytes().to_vec());
}

fn updates_until(app: &mut App, what: &str, mut done: impl FnMut(&mut App) -> bool) {
    let deadline = std::time::Instant::now() + COMPOSE_LIMIT * 2;
    while !done(app) {
        assert!(std::time::Instant::now() < deadline, "{what}: not within {} s", (COMPOSE_LIMIT * 2).as_secs());
        app.update();
        std::thread::yield_now();
    }
}

fn shader_app(all: &[(String, bevy::asset::AssetId<Shader>, Shader)], held: &[&str]) -> (App, Vec<Handle<Shader>>) {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()));
    app.init_asset::<Shader>().init_asset_loader::<ShaderLoader>().init_resource::<HookQueue>();
    app.finish();
    app.cleanup();
    let mut handles = Vec::new();
    for (path, _, shader) in all {
        if held.contains(&path.as_str()) {
            continue;
        }
        if path == GHOST_ENTRY {
            embed(&app, path, shader);
        } else {
            handles.push(app.world_mut().resource_mut::<Assets<Shader>>().add(shader.clone()));
        }
    }
    let entry: Handle<Shader> = app.world().resource::<AssetServer>().load(format!("embedded://{GHOST_ENTRY}"));
    updates_until(&mut app, "the entry module loaded", |app| app.world().resource::<Assets<Shader>>().contains(&entry));
    handles.push(entry);
    clear_requests();
    (app, handles)
}

fn step(app: &mut App) {
    let caps = caps();
    app.world_mut()
        .run_system_once(
            move |mut queue: ResMut<HookQueue>, mut shaders: ResMut<Assets<Shader>>, server: Res<AssetServer>| {
                start_with(&mut queue, &mut shaders, &server, &caps)
            },
        )
        .expect("the runtime's start");
    app.world_mut().run_system_once(finish).expect("the runtime's finish");
}

#[test]
fn a_check_waits_for_a_module_still_loading() {
    let _serial = serial();
    const LATE: &str = "bevy_pbr/render/forward_io.wesl";
    let all = loaded_shaders().expect("the program's shaders");
    let (mut app, _held) = shader_app(&all, &[LATE]);
    let text = format!("{}\n// the race test's hook\n", HookFamily::Ghost.identity());
    let hash = request(HookRequest::ghost("shaders/race.wgsl", Arc::from(text)));
    let (_, _, late) = all.iter().find(|(p, _, _)| p == LATE).expect("the PBR module among the program's shaders");
    embed(&app, LATE, late);
    let late: Handle<Shader> = app.world().resource::<AssetServer>().load(format!("embedded://{LATE}"));
    step(&mut app);
    assert!(!app.world().resource::<Assets<Shader>>().contains(&late), "the module loaded before the first frame");
    let started_without_it = app.world().resource::<HookQueue>().is_running();
    let waits: Vec<String> = app.world().resource::<HookQueue>().pending_waits();
    assert_eq!(waits, ["bevy_pbr::render::forward_io"], "what the request waits for after the first frame");
    updates_until(&mut app, "the hook settled", |app| {
        step(app);
        !matches!(state(hash), Some(HookState::Composing))
    });
    assert!(matches!(state(hash), Some(HookState::Ready { .. })), "{:?}", state(hash));
    assert!(!started_without_it, "the check started before the module it imports was among the shaders");
}

#[test]
fn a_hook_importing_a_module_that_will_not_load_is_refused_naming_it() {
    let _serial = serial();
    const MISSING: &str = "ssx_bevy/rider/ghost/hook_types.wesl";
    let all = loaded_shaders().expect("the program's shaders");
    let (mut app, _held) = shader_app(&all, &[MISSING]);
    let text = format!("{}\n// the missing-module test's hook\n", HookFamily::Ghost.identity());
    let hash = request(HookRequest::ghost("shaders/missing.wgsl", Arc::from(text)));
    updates_until(&mut app, "the hook settled", |app| {
        step(app);
        !matches!(state(hash), Some(HookState::Composing))
    });
    let Some(HookState::Refused(why)) = state(hash) else { panic!("not refused: {:?}", state(hash)) };
    let named = "`ssx_bevy::rider::ghost::hook_types` (nothing loads embedded://ssx_bevy/rider/ghost/hook_types.wesl)";
    assert!(why.contains("its family's shaders import modules that will not load: ") && why.contains(named), "{why}");
}

#[test]
fn every_crate_module_the_families_shaders_name_is_among_the_programs_shaders() {
    let all = loaded_shaders().expect("the program's shaders");
    let registered: HashMap<ModulePath, &Shader> =
        all.iter().filter_map(|(_, _, s)| Some((closure::registered_module(s)?, s))).collect();
    let source_of = |entry: &str| {
        if let Some(source) = compose::included_entry(entry) {
            return Some(source.to_string());
        }
        let path = format!("{CRATE}/{entry}");
        all.iter().find(|(p, _, _)| *p == path).map(|(_, _, s)| s.source.as_str().to_string())
    };
    let mut never = BTreeSet::new();
    for family in ssx_content::shader::HOOK_FAMILIES {
        let text = family.identity();
        let hash = hook_hash(family, text);
        let modules = variant_modules(family, hash, text, &source_of).expect("the family's entry modules");
        let variant = Variant::of(modules);
        let roots: Vec<ModulePath> = variant.named.iter().map(|(m, _)| m.clone()).collect();
        let walk = closure::reach(&roots, &mut |m| match variant.named.iter().find(|(v, _)| v == m) {
            Some((_, names)) => Some(names.clone()),
            None => {
                let shader = registered.get(m)?;
                Some(Arc::new(closure::named_modules(m, shader.source.as_str())))
            }
        });
        let mut absent: Vec<String> = walk.absent.iter().map(ToString::to_string).collect();
        absent.sort();
        let crate_absent: Vec<&String> = absent.iter().filter(|m| m.starts_with("ssx_bevy::")).collect();
        assert!(crate_absent.is_empty(), "{family:?}: crate modules not among the program's shaders: {crate_absent:?}");
        assert!(walk.present.len() > variant.named.len(), "{family:?}: its variant names no module of the program");
        never.extend(absent);
    }
    assert_eq!(never.into_iter().collect::<Vec<_>>(), ["bevy_pbr::meshlet::visibility_buffer_resolve"]);
}
