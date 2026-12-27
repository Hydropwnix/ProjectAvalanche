//! The hook runtime's tests that need the program's shaders (`headless::loaded_shaders`: every layer's), which only
//! the shell gathers; moved from the renderer's `hooks::runtime` with pull request #185, they reach its insides through
//! its `testkit`.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;
use bevy::shader::ShaderLoader;
use ssx_bevy_render::hooks::closure;
use ssx_bevy_render::hooks::compose::{DeviceCaps, variant_modules};
use ssx_bevy_render::hooks::runtime::{HookQueue, HookRequest, HookState, hook_hash, request, state, testkit};
use ssx_bevy_render::hooks::sets::CRATE;
use ssx_content::shader::HookFamily;
use wesl::syntax::ModulePath;

/// The tests of the hook runtime share its statics (the hooks, the requests): one at a time.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The ghost family's entry module, a file of the program's embedded assets.
const GHOST_ENTRY: &str = "ssx_bevy/rider/ghost/ghost.wesl";

/// A device class with the game's required features and wgpu's downlevel limits.
fn caps() -> DeviceCaps {
    DeviceCaps::of(
        "required features, downlevel limits",
        wgpu::Features::ADDRESS_MODE_CLAMP_TO_BORDER,
        &wgpu::Limits::downlevel_defaults(),
        wgpu::DownlevelCapabilities::default().flags,
    )
}

/// `shader`'s text as a file of `app`'s embedded assets at `path`.
fn embed(app: &App, path: &str, shader: &Shader) {
    let registry = app.world().resource::<EmbeddedAssetRegistry>();
    registry.insert_asset(PathBuf::from(path), Path::new(path), shader.source.as_str().as_bytes().to_vec());
}

/// Updates `app` until `done`, within twice the hook bound (the runtime settles a hook within one).
fn updates_until(app: &mut App, what: &str, mut done: impl FnMut(&mut App) -> bool) {
    let deadline = std::time::Instant::now() + testkit::COMPOSE_LIMIT * 2;
    while !done(app) {
        assert!(
            std::time::Instant::now() < deadline,
            "{what}: not within {} s",
            (testkit::COMPOSE_LIMIT * 2).as_secs()
        );
        app.update();
        std::thread::yield_now();
    }
}

/// An app with an asset server and the program's shaders (`headless::loaded_shaders`: `all`) but those `held`
/// back: each added to its shaders, but the ghost family's entry module, a file of its embedded assets which its
/// asset server loads (as the runtime has its families' entry modules loaded); the entry is loaded when this
/// returns. The shaders' handles are returned, to be kept (a shader whose last handle went is removed at the next
/// update, as the program's libraries never are: `load_shader_library!` forgets its handle).
fn shader_app(all: &[(String, AssetId<Shader>, Shader)], held: &[&str]) -> (App, Vec<Handle<Shader>>) {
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
    // the requests the earlier tests of this process left (those tests are over: `serial`)
    testkit::clear_requests();
    (app, handles)
}

/// One frame of the hook runtime on `app`: its `start` on the device class [`caps`], then its `finish`.
fn step(app: &mut App) {
    let caps = caps();
    app.world_mut()
        .run_system_once(
            move |mut queue: ResMut<HookQueue>, mut shaders: ResMut<Assets<Shader>>, server: Res<AssetServer>| {
                testkit::start_with(&mut queue, &mut shaders, &server, &caps)
            },
        )
        .expect("the runtime's start");
    app.world_mut().run_system_once(testkit::finish).expect("the runtime's finish");
}

/// A hook asked for while a module its family's shaders import is still loading (hookguard1's refused run:
/// `bevy_pbr::render::pbr_fragment` and `pbr_functions` not yet among the shaders when its check composed) waits for
/// it, then composes and is ready: never refused for it.
#[test]
fn a_check_waits_for_a_module_still_loading() {
    let _serial = serial();
    // a PBR module the ghost family's entry imports (`forward_io::VertexOutput`, its fragment shader's input)
    const LATE: &str = "bevy_pbr/render/forward_io.wesl";
    let all = crate::hooks::headless::loaded_shaders().expect("the program's shaders");
    let (mut app, _held) = shader_app(&all, &[LATE]);
    let text = format!("{}\n// the race test's hook\n", HookFamily::Ghost.identity());
    let hash = request(HookRequest::ghost("shaders/race.wgsl", Arc::from(text)));
    // the module's file there and its load asked for: loading until an update puts it among the shaders
    let (_, _, late) = all.iter().find(|(p, _, _)| p == LATE).expect("the PBR module among the program's shaders");
    embed(&app, LATE, late);
    let late: Handle<Shader> = app.world().resource::<AssetServer>().load(format!("embedded://{LATE}"));
    step(&mut app);
    assert!(!app.world().resource::<Assets<Shader>>().contains(&late), "the module loaded before the first frame");
    let started_without_it = testkit::is_running(app.world().resource::<HookQueue>());
    let waits: Vec<String> = testkit::pending_waits(app.world().resource::<HookQueue>());
    assert_eq!(waits, ["bevy_pbr::render::forward_io"], "what the request waits for after the first frame");
    updates_until(&mut app, "the hook settled", |app| {
        step(app);
        !matches!(state(hash), Some(HookState::Composing))
    });
    assert!(matches!(state(hash), Some(HookState::Ready { .. })), "{:?}", state(hash));
    assert!(!started_without_it, "the check started before the module it imports was among the shaders");
}

/// A hook whose module imports a module no part of the program loads (here the ghost family's interface, left out
/// of the shaders: a package's hook text itself can import nothing, naga refuses `import` at its request) is
/// refused, and the refusal names the module.
#[test]
fn a_hook_importing_a_module_that_will_not_load_is_refused_naming_it() {
    let _serial = serial();
    const MISSING: &str = "ssx_bevy/rider/ghost/hook_types.wesl";
    let all = crate::hooks::headless::loaded_shaders().expect("the program's shaders");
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

/// Every crate module a family's hook variant can name (its entry modules, the hook module, and what each module
/// reached names, in every `@if` branch) is among the program's shaders; a module that is not is Bevy's, of a
/// feature the port does not build — `bevy_pbr::meshlet::visibility_buffer_resolve`, imported under
/// `@if(MESHLET_MESH_MATERIAL_PASS)` by `bevy_pbr`'s `pbr_fragment.wesl` 23–24 and `pbr_functions.wesl` 30, loaded by
/// the `meshlet` feature's plugin only (`meshlet/mod.rs` 141) — which no set the port's pipelines ask for imports, so
/// it must not hold a check.
#[test]
fn every_crate_module_the_families_shaders_name_is_among_the_programs_shaders() {
    let all = crate::hooks::headless::loaded_shaders().expect("the program's shaders");
    let registered: HashMap<ModulePath, &Shader> =
        all.iter().filter_map(|(_, _, s)| Some((closure::registered_module(s)?, s))).collect();
    // an entry as the runtime takes it (`entry_sources`): from the UI's text (what the shell hands the hooks' plugin),
    // else the loaded shader's
    let source_of = |entry: &str| {
        if let Some(source) = ssx_bevy_ui::included_entry(entry) {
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
        let named = testkit::named_modules(modules);
        let roots: Vec<ModulePath> = named.iter().map(|(m, _)| m.clone()).collect();
        let walk = closure::reach(&roots, &mut |m| match named.iter().find(|(v, _)| v == m) {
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
        assert!(walk.present.len() > named.len(), "{family:?}: its variant names no module of the program");
        never.extend(absent);
    }
    // the one such module of Bevy 0.20 with the port's features: the walk finds it, and it is not loaded
    assert_eq!(never.into_iter().collect::<Vec<_>>(), ["bevy_pbr::meshlet::visibility_buffer_resolve"]);
}
