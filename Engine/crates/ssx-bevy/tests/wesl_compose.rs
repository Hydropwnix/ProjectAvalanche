mod source_tree;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy::prelude::AssetId;
use bevy::render::renderer::RenderDevice;
use bevy::shader::{Shader, ShaderCache, ShaderCacheError, ShaderCacheSource, ShaderDefVal, ValidateShader};
use bevy::tasks::block_on;
use source_tree::{Registration, shader_files_on_disk, shader_files_registered};
use ssx_bevy_render::hooks::compose::{error_key, view_bindings_fit};
use ssx_bevy_render::hooks::sets::{
    CRATE, Kind, Module, combination, condition_flags, counterpart, describe, has_entry_point, kinds_of, module_model,
    package_imports, variations, with,
};
use ssx_bevy_shell::hooks::headless::loaded_shaders;

fn invariant(path: &str, defs: &[ShaderDefVal]) -> bool {
    match path {
        "ssx_bevy/render/terrain/terrain_prepass.wesl" | "ssx_bevy/render/objects/object_prepass.wesl" => true,
        "ssx_bevy/render/lighting/game_vertex.wesl" => {
            defs.iter().any(|d| matches!(d, ShaderDefVal::Bool(n, true) if n == "SSX_INVARIANT_POSITION"))
        }
        _ => false,
    }
}

const REQUIRED: wgpu::Features = wgpu::Features::ADDRESS_MODE_CLAMP_TO_BORDER;

struct DeviceClass {
    name: &'static str,
    device: RenderDevice,
    binding_arrays: bool,
    globals: Vec<ShaderDefVal>,
}

fn device_class(name: &'static str, features: Option<wgpu::Features>, limits: Option<wgpu::Limits>) -> DeviceClass {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::NOOP,
        flags: wgpu::InstanceFlags::default(),
        memory_budget_thresholds: Default::default(),
        display: None,
        backend_options: wgpu::BackendOptions {
            noop: wgpu::NoopBackendOptions { enable: true, ..Default::default() },
            ..Default::default()
        },
    });
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).expect("noop adapter");
    let features = features.unwrap_or(adapter.features() - wgpu::Features::all_experimental_mask());
    let limits = limits.unwrap_or(adapter.limits());
    let (device, _queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: features,
        required_limits: limits.clone(),
        ..Default::default()
    }))
    .expect("noop device");
    let array_len = (16 + bevy::pbr::MAX_VIEW_LIGHT_PROBES) as u32;
    let binding_arrays = limits.max_binding_array_elements_per_shader_stage >= array_len
        && limits.max_binding_array_sampler_elements_per_shader_stage >= array_len
        && features.contains(
            wgpu::Features::TEXTURE_BINDING_ARRAY
                | wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING,
        );
    let storage = limits.max_storage_buffers_per_shader_stage;
    let globals = vec![
        ShaderDefVal::UInt("AVAILABLE_STORAGE_BUFFER_BINDINGS".into(), storage),
        ShaderDefVal::Bool("AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3".into(), storage >= 3),
        ShaderDefVal::Bool("AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_6".into(), storage >= 6),
    ];
    DeviceClass { name, device: RenderDevice::from(device), binding_arrays, globals }
}

fn device_classes() -> Vec<DeviceClass> {
    vec![
        device_class("all features", None, None),
        device_class("required features, downlevel limits", Some(REQUIRED), Some(wgpu::Limits::downlevel_defaults())),
    ]
}

fn composed_wgsl(_: &(), source: ShaderCacheSource, _: &ValidateShader) -> Result<String, ShaderCacheError> {
    match source {
        ShaderCacheSource::Wgsl(wgsl) => Ok(wgsl),
        ShaderCacheSource::SpirV(_) => Err(ShaderCacheError::ProcessShaderError("SPIR-V".into())),
    }
}

fn validate(device: &RenderDevice, wgsl: &str) -> Result<(), String> {
    let scope = device.wgpu_device().push_error_scope(wgpu::ErrorFilter::Validation);
    drop(device.create_and_validate_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(wgsl.into()),
    }));
    match block_on(scope.pop()) {
        Some(error) => Err(error.to_string()),
        None => Ok(()),
    }
}

fn vertex_outputs(wgsl: &str) -> Result<Option<(Vec<String>, bool)>, String> {
    let module = naga::front::wgsl::parse_str(wgsl).map_err(|e| e.emit_to_string(wgsl))?;
    let Some(entry) = module.entry_points.iter().find(|e| e.stage == naga::ShaderStage::Vertex) else {
        return Ok(None);
    };
    let result = entry.function.result.as_ref().ok_or("a vertex entry point without a result")?;
    let naga::TypeInner::Struct { members, .. } = &module.types[result.ty].inner else {
        return Err("a vertex entry point's result that is not a struct".into());
    };
    let mut invariant = false;
    let mut outputs = Vec::new();
    for member in members {
        let binding = match member.binding {
            Some(naga::Binding::BuiltIn(naga::BuiltIn::Position { invariant: i })) => {
                invariant = i;
                "position".to_string()
            }
            ref other => format!("{other:?}"),
        };
        outputs.push(format!("{binding}: {:?}", module.types[member.ty].inner));
    }
    outputs.sort();
    Ok(Some((outputs, invariant)))
}

fn same_outputs(ours: &str, bevy: &str, invariant: bool) -> Result<(), String> {
    let Some((ours, is_invariant)) = vertex_outputs(ours)? else {
        return Err("no vertex entry point".into());
    };
    let Ok(bevy) = vertex_outputs(bevy) else { return Ok(()) };
    let Some((bevy, _)) = bevy else {
        return Err("Bevy's module: no vertex entry point".into());
    };
    if ours != bevy {
        return Err(format!("vertex outputs differ from Bevy's: {ours:?} vs. {bevy:?}"));
    }
    if invariant != is_invariant {
        return Err(format!("vertex output position @invariant: {is_invariant}, expected {invariant}"));
    }
    Ok(())
}

struct Composer {
    cache: ShaderCache<String, ()>,
    shaders: HashMap<String, (AssetId<Shader>, Shader)>,
}

impl Composer {
    fn new(shaders: &[(String, AssetId<Shader>, Shader)], globals: &[ShaderDefVal]) -> Self {
        let mut cache = ShaderCache::new((), composed_wgsl);
        let mut by_path = HashMap::new();
        for (path, id, shader) in shaders {
            let mut shader = shader.clone();
            shader.shader_defs.splice(0..0, globals.iter().cloned());
            cache.set_shader(*id, shader.clone());
            by_path.insert(path.clone(), (*id, shader));
        }
        Self { cache, shaders: by_path }
    }

    fn compose(&mut self, module: &str, defs: &[ShaderDefVal]) -> Result<String, String> {
        let (id, shader) = self.shaders.get(module).expect("a registered module").clone();
        let out = self.cache.get(0, id, defs).map(|wgsl| wgsl.as_ref().clone()).map_err(|e| e.to_string());
        self.cache.set_shader(id, shader);
        out
    }
}

#[test]
fn the_programs_shaders_are_the_source_trees_files() {
    let crate_prefix = format!("{CRATE}/");
    let support: BTreeSet<String> = ssx_bevy_render::hooks::support_modules()
        .into_iter()
        .map(|(p, _)| p.trim_start_matches("embedded://").to_string())
        .collect();
    let loaded: BTreeMap<String, String> = loaded_shaders()
        .expect("the crate's shaders")
        .into_iter()
        .filter(|(p, _, _)| p.starts_with(&crate_prefix) && !support.contains(p))
        .map(|(p, _, s)| (p, s.source.as_str().to_string()))
        .collect();
    let on_disk: BTreeMap<String, String> = shader_files_on_disk()
        .into_iter()
        .map(|(p, f)| (p, std::fs::read_to_string(f).expect("a shader file")))
        .collect();
    assert_eq!(
        loaded.keys().collect::<Vec<_>>(),
        on_disk.keys().collect::<Vec<_>>(),
        "the program's shaders vs. the source tree's files"
    );
    for (path, text) in &on_disk {
        assert!(loaded[path] == *text, "{path}: the program's text is not the file's");
    }
}

fn modules() -> Vec<Module> {
    let disk = shader_files_on_disk();
    let on_disk: BTreeSet<String> = disk.keys().cloned().collect();
    let registered: BTreeSet<String> = shader_files_registered().into_keys().collect();
    assert_eq!(on_disk, registered, "shader files on disk vs. the ones the code registers");
    let sources: BTreeMap<String, String> =
        disk.iter().map(|(p, f)| (p.clone(), std::fs::read_to_string(f).expect("a shader file"))).collect();
    let wesl: BTreeSet<String> = on_disk.iter().filter(|p| p.ends_with(".wesl")).cloned().collect();
    let closure = |path: &str| {
        let mut seen = BTreeSet::from([path.to_string()]);
        let mut todo = vec![path.to_string()];
        while let Some(p) = todo.pop() {
            for import in package_imports(&sources[&p], &wesl) {
                if seen.insert(import.clone()) {
                    todo.push(import);
                }
            }
        }
        seen
    };
    let mut out = Vec::new();
    let mut imported = BTreeSet::new();
    for (path, src) in &sources {
        if !has_entry_point(src) {
            continue;
        }
        let kinds = kinds_of(path).unwrap_or_else(|| panic!("{path}: an entry point but no kind in kinds_of()"));
        let modules = closure(path);
        let flags: BTreeSet<String> = modules.iter().flat_map(|m| condition_flags(&sources[m])).collect();
        imported.extend(modules.into_iter().filter(|m| m != path));
        for kind in kinds {
            out.push(module_model(path, *kind, flags.clone()));
        }
    }
    for (path, src) in &sources {
        if !has_entry_point(src) {
            assert!(imported.contains(path), "{path}: a library no composed module imports");
        }
    }
    out
}

#[test]
fn every_imported_module_is_loaded_at_build() {
    let disk = shader_files_on_disk();
    let registrations = shader_files_registered();
    let wesl: BTreeSet<String> = disk.keys().filter(|p| p.ends_with(".wesl")).cloned().collect();
    let mut imported = BTreeSet::new();
    for path in &wesl {
        imported.extend(package_imports(&std::fs::read_to_string(&disk[path]).expect("a shader file"), &wesl));
    }
    assert!(!imported.is_empty(), "no crate module imports another");
    let late: Vec<&String> =
        imported.iter().filter(|m| registrations.get(*m) != Some(&Registration::Library)).collect();
    assert!(late.is_empty(), "imported, but not loaded with `load_shader_library!`: {late:?}");
}

#[test]
fn the_hook_guard_is_imported_by_hook_variants_only() {
    let mut importers = Vec::new();
    for (path, file) in shader_files_on_disk() {
        let text = std::fs::read_to_string(&file).expect("a shader file");
        let lines: Vec<&str> = text.lines().collect();
        for (i, l) in lines.iter().enumerate() {
            if l.contains("hooks::guard") && l.trim_start().starts_with("import") {
                let above = if i > 0 { lines[i - 1].trim() } else { "" };
                assert!(above.starts_with("@if(SSX_HOOK_"), "{path}:{}: `{above}` above the import", i + 1);
                importers.push(path.clone());
            }
        }
    }
    let want = [
        "ssx_bevy/particles/render/particles.wesl",
        "ssx_bevy/render/geotag/geotag.wesl",
        "ssx_bevy/render/lighting/game_vertex.wesl",
        "ssx_bevy/render/objects/object.wesl",
        "ssx_bevy/render/objects/object_gbuffer.wesl",
        "ssx_bevy/render/objects/object_prepass.wesl",
        "ssx_bevy/render/post/post_final.wesl",
        "ssx_bevy/render/ribbon/ribbon.wesl",
        "ssx_bevy/render/sky/midground/midground.wesl",
        "ssx_bevy/render/sky/sky_dome.wesl",
        "ssx_bevy/render/terrain/terrain.wesl",
        "ssx_bevy/render/terrain/terrain_normal.wesl",
        "ssx_bevy/rider/character.wesl",
        "ssx_bevy/rider/character_gbuffer.wesl",
        "ssx_bevy/rider/ghost/ghost.wesl",
        "ssx_bevy/ui/globe/render/globe.wesl",
        "ssx_bevy/ui/gpu/ui_fill.wesl",
    ];
    assert_eq!(importers, want, "the twelve families' entry modules, each importing the guard once");
}

fn all_but_hooks(module: &Module) -> u64 {
    module
        .dims
        .iter()
        .enumerate()
        .filter(|(_, d)| !d.iter().any(|f| f.starts_with("SSX_HOOK_")))
        .fold(0, |bits, (k, _)| bits | 1 << k)
}

#[derive(Clone, Copy)]
enum Job {
    Combination { bits: u64, compressed: bool },
    Variation { index: usize, all_on: bool, hooks: bool },
    Unproducible { index: usize, bits: u64 },
}

#[derive(Default)]
struct Stats {
    combinations: AtomicUsize,
    not_produced: AtomicUsize,
    variations: AtomicUsize,
    unproducible: AtomicUsize,
    validated: AtomicUsize,
    outputs_compared: AtomicUsize,
    bevy_too: AtomicUsize,
    failures: AtomicUsize,
    unproducible_failures: AtomicUsize,
    compose_ns: AtomicUsize,
    validate_ns: AtomicUsize,
}

fn hash_of(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

type Outcomes = BTreeMap<(usize, &'static str, String), (usize, String)>;

fn shard_of(value: Option<std::ffi::OsString>) -> Result<Option<(usize, usize)>, String> {
    let Some(value) = value else { return Ok(None) };
    let text = value.to_str().ok_or_else(|| format!("SSX_WESL_SHARD={value:?}: not UTF-8"))?;
    let refused = || format!("SSX_WESL_SHARD={text:?}: expected k/n with 1 <= k <= n, e.g. 2/4");
    let (k, n) = text.split_once('/').ok_or_else(refused)?;
    let number = |s: &str| s.bytes().all(|b| b.is_ascii_digit()).then(|| s.parse::<usize>().ok()).flatten();
    match (number(k), number(n)) {
        (Some(k), Some(n)) if 1 <= k && k <= n => Ok(Some((k, n))),
        _ => Err(refused()),
    }
}

fn share<T>(items: Vec<T>, k: usize, n: usize) -> Vec<T> {
    items.into_iter().skip(k - 1).step_by(n).collect()
}

#[test]
fn the_shards_are_the_whole_list_once() {
    for len in [0, 1, 7, 64, 1001] {
        for n in 1..=9 {
            let mut seen: Vec<usize> = (1..=n).flat_map(|k| share((0..len).collect(), k, n)).collect();
            assert_eq!(seen.len(), len, "{n} shards of {len}");
            seen.sort_unstable();
            assert!(seen.iter().copied().eq(0..len), "{n} shards of {len}: not every item once");
            let sizes: Vec<usize> = (1..=n).map(|k| share((0..len).collect::<Vec<_>>(), k, n).len()).collect();
            assert!(sizes.iter().max().unwrap_or(&0) - sizes.iter().min().unwrap_or(&0) <= 1, "{sizes:?}");
        }
    }
}

#[test]
fn a_shard_is_k_of_n_or_refused() {
    let shard = |s: &str| shard_of(Some(s.into()));
    assert_eq!(shard_of(None), Ok(None));
    assert_eq!(shard("1/1"), Ok(Some((1, 1))));
    assert_eq!(shard("2/4"), Ok(Some((2, 4))));
    assert_eq!(shard("4/4"), Ok(Some((4, 4))));
    let refused =
        ["", "/", "1", "1/", "/4", "0/4", "5/4", "1/0", "-1/4", "+1/4", " 1/4", "1/4 ", "1/2/4", "a/4", "1.0/4"];
    for bad in refused {
        assert!(shard(bad).is_err(), "{bad:?} taken");
    }
    assert!(shard("99999999999999999999999/1").is_err(), "an overflowing k taken");
}

#[test]
fn every_wesl_module_composes_and_validates_for_every_def_set() {
    let shard = shard_of(std::env::var_os("SSX_WESL_SHARD")).unwrap_or_else(|e| panic!("{e}"));
    let modules = modules();
    let kinds: Vec<Kind> = modules.iter().map(|m| m.kind).collect();
    let disk = shader_files_on_disk();
    let vertex: Vec<bool> = modules
        .iter()
        .map(|m| {
            let src = std::fs::read_to_string(&disk[&m.path]).expect("a shader file");
            src.lines().any(|l| l.trim_start().starts_with("@vertex"))
        })
        .collect();
    let shaders = loaded_shaders().expect("the crate's shaders");
    let devices = device_classes();
    let paths: BTreeSet<&str> = shaders.iter().map(|(p, _, _)| p.as_str()).collect();
    for kind in [Kind::MainVertex, Kind::MainFragment, Kind::ShadowPrepass, Kind::CameraPrepass] {
        let c = counterpart(kind).expect("a counterpart");
        assert!(paths.contains(c), "{c} is not among Bevy's shaders");
    }
    let mut jobs: Vec<(usize, usize, Job)> = Vec::new();
    for (m, module) in modules.iter().enumerate() {
        assert!(module.dims.len() < 24, "{}: {} dims", module.path, module.dims.len());
        let combos = 1u64 << module.dims.len();
        for (d, device) in devices.iter().enumerate() {
            for compressed in if module.vertex_input { &[false, true][..] } else { &[false][..] } {
                jobs.extend((0..combos).map(|bits| (m, d, Job::Combination { bits, compressed: *compressed })));
            }
            for (index, v) in variations(module.kind).iter().enumerate() {
                if v.add.contains(&"CLUSTERED_DECALS_ARE_USABLE") && !device.binding_arrays {
                    continue;
                }
                jobs.extend([false, true].map(|all_on| (m, d, Job::Variation { index, all_on, hooks: false })));
                if all_but_hooks(module) != (1u64 << module.dims.len()) - 1 {
                    jobs.push((m, d, Job::Variation { index, all_on: true, hooks: true }));
                }
            }
        }
        for index in 0..module.unproducible.len() {
            jobs.extend((0..combos).map(|bits| (m, 0, Job::Unproducible { index, bits })));
        }
    }
    // PORT(choice): `SSX_WESL_SHARD=k/n` keeps every n-th job of the list above (deterministic: sorted files, fixed
    // kinds, devices and bit orders), from the k-th on, so n runs side by side (the public CI's matrix) check exactly
    // the whole list and each module's combinations spread over all of them; unset, one run checks every job; the
    // console had no CI and no shader tests
    let all = jobs.len();
    if let Some((k, n)) = shard {
        jobs = share(jobs, k, n);
        assert!(!jobs.is_empty(), "SSX_WESL_SHARD={k}/{n}: none of the {all} jobs falls to this shard");
    }
    let shard_text = shard.map_or_else(|| "every job".to_string(), |(k, n)| format!("shard {k}/{n}"));
    ssx_core::println!("{shard_text}: {} of {all} jobs", jobs.len());
    let stats: Vec<Stats> = modules.iter().map(|_| Stats::default()).collect();
    let validated: Vec<Mutex<HashMap<u64, Option<String>>>> =
        devices.iter().map(|_| Mutex::new(HashMap::new())).collect();
    let outcomes = Mutex::new(Outcomes::new());
    let dump = std::env::var_os("SSX_WESL_DUMP").map(|path| (path, Mutex::new(Vec::<String>::new())));
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let started = std::time::Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let devices = device_classes();
                let mut composers: Vec<Composer> =
                    devices.iter().map(|d| Composer::new(&shaders, &d.globals)).collect();
                let mut check =
                    |m: usize, d: usize, path: &str, defs: &[ShaderDefVal], bevy: Option<&str>| -> Result<(), String> {
                        let t0 = std::time::Instant::now();
                        let wgsl = composers[d].compose(path, defs);
                        let theirs =
                            bevy.filter(|_| wgsl.is_ok()).and_then(|bevy| composers[d].compose(bevy, defs).ok());
                        stats[m].compose_ns.fetch_add(t0.elapsed().as_nanos() as usize, Ordering::Relaxed);
                        let wgsl = wgsl?;
                        let outputs = |wgsl: &str| match &theirs {
                            Some(theirs) => {
                                stats[m].outputs_compared.fetch_add(1, Ordering::Relaxed);
                                same_outputs(wgsl, theirs, invariant(path, defs))
                            }
                            None => Ok(()),
                        };
                        let hash = hash_of(&wgsl);
                        if let Some((_, lines)) = &dump
                            && path.starts_with(CRATE)
                        {
                            let mut sorted: Vec<&str> = wgsl.lines().collect();
                            sorted.sort_unstable();
                            let lines_hash = hash_of(&sorted.join("\n"));
                            lines.lock().expect("lock").push(format!(
                                "{path}\t{}\t{}\t{lines_hash:016x}",
                                devices[d].name,
                                describe(defs)
                            ));
                        }
                        let known = validated[d].lock().expect("lock").get(&hash).cloned();
                        if let Some(known) = known {
                            return known.map_or_else(|| outputs(&wgsl), Err);
                        }
                        stats[m].validated.fetch_add(1, Ordering::Relaxed);
                        let t1 = std::time::Instant::now();
                        let result =
                            validate(&devices[d].device, &wgsl).and_then(|()| view_bindings_fit(kinds[m], &wgsl));
                        stats[m].validate_ns.fetch_add(t1.elapsed().as_nanos() as usize, Ordering::Relaxed);
                        validated[d].lock().expect("lock").insert(hash, result.clone().err());
                        result.and_then(|()| outputs(&wgsl))
                    };
                loop {
                    let start = next.fetch_add(32, Ordering::Relaxed);
                    if start >= jobs.len() {
                        break;
                    }
                    for &(m, d, job) in &jobs[start..(start + 32).min(jobs.len())] {
                        let (module, s) = (&modules[m], &stats[m]);
                        let device = &devices[d];
                        let defs = match job {
                            Job::Combination { bits, compressed } => {
                                combination(module, device.binding_arrays, bits, compressed)
                            }
                            Job::Variation { index, all_on, hooks } => {
                                let bits = match (all_on, hooks) {
                                    (false, _) => 0,
                                    (true, false) => all_but_hooks(module),
                                    (true, true) => (1u64 << module.dims.len()) - 1,
                                };
                                let v = &variations(module.kind)[index];
                                combination(module, device.binding_arrays, bits, false)
                                    .map(|defs| with(defs, v.add, v.remove))
                            }
                            Job::Unproducible { index, bits } => {
                                let u = &module.unproducible[index];
                                combination(module, device.binding_arrays, bits, false)
                                    .map(|defs| with(defs, &u.add, &u.remove))
                            }
                        };
                        let Some(defs) = defs else {
                            s.not_produced.fetch_add(1, Ordering::Relaxed);
                            continue;
                        };
                        match job {
                            Job::Combination { .. } => s.combinations.fetch_add(1, Ordering::Relaxed),
                            Job::Variation { .. } => s.variations.fetch_add(1, Ordering::Relaxed),
                            Job::Unproducible { .. } => s.unproducible.fetch_add(1, Ordering::Relaxed),
                        };
                        let compare = (vertex[m] && d == 0 && !matches!(job, Job::Unproducible { .. }))
                            .then(|| counterpart(module.kind))
                            .flatten();
                        let Err(error) = check(m, d, &module.path, &defs, compare) else { continue };
                        let key = error_key(&error);
                        let bevy_too = counterpart(module.kind)
                            .map(|c| check(m, d, c, &defs, None))
                            .is_some_and(|bevy| bevy.err().is_some_and(|e| error_key(&e) == key));
                        let outcome = if bevy_too {
                            s.bevy_too.fetch_add(1, Ordering::Relaxed);
                            "Bevy's own module fails with the same error"
                        } else if let Job::Unproducible { index, .. } = job {
                            s.unproducible_failures.fetch_add(1, Ordering::Relaxed);
                            module.unproducible[index].why
                        } else {
                            s.failures.fetch_add(1, Ordering::Relaxed);
                            "FAILED"
                        };
                        let mut o = outcomes.lock().expect("lock");
                        let entry = o.entry((m, outcome, key)).or_insert((0, String::new()));
                        entry.0 += 1;
                        if entry.1.is_empty() {
                            entry.1 = format!("[{}] {}\n{error}", device.name, describe(&defs));
                        }
                    }
                }
            });
        }
    });
    ssx_core::println!(
        "{shard_text}: {} of {all} jobs; {} shaders; device classes: {}; {threads} threads, {:.1} s",
        jobs.len(),
        shaders.len(),
        devices.iter().map(|d| d.name).collect::<Vec<_>>().join(" | "),
        started.elapsed().as_secs_f64()
    );
    ssx_core::println!(
        "{:<42} {:<13} {:>4} {:>7} {:>6} {:>5} {:>6} {:>9} {:>7} {:>6} {:>6} {:>6} {:>8}",
        "module",
        "kind",
        "dims",
        "combos",
        "not by",
        "views",
        "unprod",
        "validated",
        "outputs",
        "bevy",
        "unp.f",
        "FAILED",
        "cpu s"
    );
    let mut failed = 0;
    for (module, s) in modules.iter().zip(&stats) {
        let n = |a: &AtomicUsize| a.load(Ordering::Relaxed);
        failed += n(&s.failures);
        ssx_core::println!(
            "{:<42} {:<13} {:>4} {:>7} {:>6} {:>5} {:>6} {:>9} {:>7} {:>6} {:>6} {:>6} {:>8.1}",
            module.path.trim_start_matches("ssx_bevy/"),
            format!("{:?}", module.kind),
            module.dims.len(),
            n(&s.combinations),
            n(&s.not_produced),
            n(&s.variations),
            n(&s.unproducible),
            n(&s.validated),
            n(&s.outputs_compared),
            n(&s.bevy_too),
            n(&s.unproducible_failures),
            n(&s.failures),
            (n(&s.compose_ns) + n(&s.validate_ns)) as f64 * 1e-9,
        );
        let dims: Vec<String> = module.dims.iter().map(|d| d.join("+")).collect();
        ssx_core::println!("    dims: {}", dims.join(" "));
        if !module.contract.is_empty() {
            ssx_core::println!("    always: {}", module.contract.join(" "));
        }
        for u in &module.unproducible {
            ssx_core::println!("    unproducible: +{:?} -{:?} ({})", u.add, u.remove, u.why);
        }
    }
    for ((m, outcome, key), (count, example)) in outcomes.lock().expect("lock").iter() {
        ssx_core::println!("-- {} | {outcome} | {count}× | {key}", modules[*m].path);
        ssx_core::println!("   e.g. {example}");
        ssx_core::println!();
    }
    if let Some((path, lines)) = dump {
        let mut lines = lines.into_inner().expect("lock");
        lines.sort();
        lines.dedup();
        std::fs::write(path, lines.join("\n") + "\n").expect("the dump");
    }
    assert_eq!(failed, 0, "def sets a key produces failed to compose or validate");
}
