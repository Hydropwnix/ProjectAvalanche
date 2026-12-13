use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, RwLock};

use bevy::asset::{AssetPath, LoadState};
use bevy::prelude::*;
use bevy::render::renderer::{RenderAdapter, RenderDevice};
use bevy::shader::{Shader, Source};
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use ssx_content::shader::{Accepted, HookFamily, Limits, check_hook};
use wesl::syntax::ModulePath;

use bevy::shader::ShaderDefVal;

use super::closure;
use super::compose::{
    self, CheckFailure, Composer, DeviceCaps, Scope, def_key, entries, variant_modules, variant_path,
};
use super::sets::CRATE;

#[derive(Clone, Debug)]
pub enum HookState {
    Composing,
    Ready { shaders: BTreeMap<&'static str, Handle<Shader>>, accepted: Accepted },
    Refused(String),
}

static HOOKS: RwLock<BTreeMap<u64, HookState>> = RwLock::new(BTreeMap::new());

pub fn state(hash: u64) -> Option<HookState> {
    HOOKS.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(&hash).cloned()
}

fn set_state(hash: u64, s: HookState) {
    HOOKS.write().unwrap_or_else(std::sync::PoisonError::into_inner).insert(hash, s);
}

static SETTLED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

static LAST_GOOD: Mutex<BTreeMap<String, u64>> = Mutex::new(BTreeMap::new());

pub fn settled() -> u64 {
    SETTLED.load(std::sync::atomic::Ordering::Acquire)
}

pub fn drawn(hash: u64, key: &str) -> Option<u64> {
    let mut last = LAST_GOOD.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match state(hash) {
        Some(HookState::Ready { .. }) => {
            last.insert(key.to_string(), hash);
            Some(hash)
        }
        _ => last.get(key).copied().filter(|h| matches!(state(*h), Some(HookState::Ready { .. }))),
    }
}

type SetKey = (String, String);

struct Sets {
    admitted: BTreeMap<u64, BTreeSet<SetKey>>,
    denied: BTreeMap<u64, BTreeSet<SetKey>>,
    wanted: Vec<(u64, String, Vec<ShaderDefVal>)>,
    in_flight: BTreeSet<(u64, SetKey)>,
    checking: usize,
    epochs: BTreeMap<u64, u64>,
}

static SETS: Mutex<Sets> = Mutex::new(Sets {
    admitted: BTreeMap::new(),
    denied: BTreeMap::new(),
    wanted: Vec::new(),
    in_flight: BTreeSet::new(),
    checking: 0,
    epochs: BTreeMap::new(),
});

fn sets() -> std::sync::MutexGuard<'static, Sets> {
    SETS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn admit(hash: u64, entry: &str, defs: &[ShaderDefVal]) -> bool {
    let key = (entry.to_string(), def_key(defs));
    let mut s = sets();
    if s.admitted.get(&hash).is_some_and(|a| a.contains(&key)) {
        return true;
    }
    if s.denied.get(&hash).is_some_and(|d| d.contains(&key)) || s.in_flight.contains(&(hash, key.clone())) {
        return false;
    }
    if !s.wanted.iter().any(|(h, e, d)| *h == hash && *e == entry && def_key(d) == key.1) {
        s.wanted.push((hash, entry.to_string(), defs.to_vec()));
    }
    false
}

pub fn epoch(hash: u64) -> u64 {
    sets().epochs.get(&hash).copied().unwrap_or(0)
}

pub fn hook_defs(hash: u64) -> Option<Vec<ShaderDefVal>> {
    match state(hash)? {
        HookState::Ready { accepted, .. } => Some(compose::hook_flags(&accepted)),
        _ => None,
    }
}

pub fn composing() -> bool {
    let s = sets();
    if !s.wanted.is_empty() || s.checking > 0 {
        return true;
    }
    drop(s);
    HOOKS.read().unwrap_or_else(std::sync::PoisonError::into_inner).values().any(|s| matches!(s, HookState::Composing))
}

pub fn summary() -> String {
    let hooks = HOOKS.read().unwrap_or_else(std::sync::PoisonError::into_inner);
    if hooks.is_empty() {
        return String::new();
    }
    let (mut composing, mut ready, mut refused, mut why) = (0, 0, 0, None);
    for s in hooks.values() {
        match s {
            HookState::Composing => composing += 1,
            HookState::Ready { .. } => ready += 1,
            HookState::Refused(w) => {
                refused += 1;
                why = Some(w.clone());
            }
        }
    }
    let mut line = format!("shader hooks: {ready} drawn, {composing} composing, {refused} refused");
    if let Some(w) = why {
        line.push_str(&format!("\n  SHADER REFUSED: {}", w.chars().take(150).collect::<String>()));
    }
    line
}

pub fn variant_shader(hash: u64, entry: &str) -> Option<(Handle<Shader>, bool, bool)> {
    match state(hash)? {
        HookState::Ready { shaders, accepted } => {
            Some((shaders.get(entry)?.clone(), accepted.surface.is_some(), accepted.vertex.is_some()))
        }
        _ => None,
    }
}

pub fn hook_hash(family: HookFamily, text: &str) -> u64 {
    let h = ssx_content::ContentHash::of(format!("{}\n{text}", family.as_str()).as_bytes());
    let bytes = h.to_string();
    u64::from_str_radix(&bytes[..16], 16).unwrap_or(0)
}

#[derive(Clone, Debug)]
pub struct HookRequest {
    pub family: HookFamily,
    pub file: String,
    pub text: Arc<str>,
    pub always: BTreeSet<&'static str>,
    pub optional: BTreeSet<&'static str>,
    pub sets: Option<Vec<(&'static str, Vec<ShaderDefVal>)>>,
}

impl HookRequest {
    pub fn object(file: &str, text: Arc<str>) -> Self {
        HookRequest {
            family: HookFamily::Object,
            file: file.to_string(),
            text,
            always: ["VERTEX_POSITIONS", "VERTEX_NORMALS"].into(),
            optional: ["VERTEX_UVS_A", "VERTEX_UVS_B", "VERTEX_TANGENTS"].into(),
            sets: None,
        }
    }

    pub fn terrain(file: &str, text: Arc<str>) -> Self {
        HookRequest {
            family: HookFamily::Terrain,
            file: file.to_string(),
            text,
            always: ["VERTEX_POSITIONS", "VERTEX_NORMALS", "VERTEX_COLORS", "VERTEX_UVS_A", "VERTEX_UVS_B"].into(),
            optional: BTreeSet::new(),
            sets: None,
        }
    }

    pub fn own(family: HookFamily, file: &str, text: Arc<str>, sets: Vec<(&'static str, Vec<ShaderDefVal>)>) -> Self {
        HookRequest {
            family,
            file: file.to_string(),
            text,
            always: BTreeSet::new(),
            optional: BTreeSet::new(),
            sets: Some(sets),
        }
    }

    pub fn character(file: &str, text: Arc<str>) -> Self {
        HookRequest {
            family: HookFamily::Character,
            file: file.to_string(),
            text,
            always: ["VERTEX_POSITIONS", "VERTEX_NORMALS"].into(),
            optional: ["VERTEX_UVS_A", "VERTEX_UVS_B", "VERTEX_TANGENTS", "SKINNED"].into(),
            sets: None,
        }
    }

    pub fn sky(file: &str, text: Arc<str>) -> Self {
        HookRequest {
            family: HookFamily::Sky,
            file: file.to_string(),
            text,
            always: BTreeSet::new(),
            optional: BTreeSet::new(),
            sets: None,
        }
    }

    pub fn ghost(file: &str, text: Arc<str>) -> Self {
        HookRequest {
            family: HookFamily::Ghost,
            file: file.to_string(),
            text,
            always: ["VERTEX_POSITIONS", "VERTEX_NORMALS", "SKINNED"].into(),
            optional: ["VERTEX_UVS_A", "VERTEX_TANGENTS"].into(),
            sets: None,
        }
    }

    pub fn geotag(file: &str, text: Arc<str>) -> Self {
        HookRequest {
            family: HookFamily::Geotag,
            file: file.to_string(),
            text,
            always: ["VERTEX_POSITIONS", "VERTEX_NORMALS"].into(),
            optional: ["VERTEX_UVS_A", "VERTEX_COLORS"].into(),
            sets: None,
        }
    }

    pub fn ribbon(file: &str, text: Arc<str>) -> Self {
        HookRequest {
            family: HookFamily::Ribbon,
            file: file.to_string(),
            text,
            always: ["VERTEX_COLORS", "VERTEX_UVS_A"].into(),
            optional: BTreeSet::new(),
            sets: None,
        }
    }
}

pub fn material_hook(
    m: &ssx_content::material::MaterialDef,
    family: ssx_content::material::Family,
    drawn_by: &str,
    request_of: impl Fn(&str, Arc<str>) -> HookRequest,
) -> Result<Option<u64>, String> {
    let Some(hook) = m.shader.as_ref() else { return Ok(None) };
    let why = if m.family != Some(family) {
        format!("{drawn_by} draw the {family:?} family's hooks, not the {:?} family's", m.family)
    } else if let Some(p) = &hook.problem {
        p.clone()
    } else if let Some(text) = hook.source.clone() {
        let hash = request(request_of(&hook.file, text));
        match refusal(hash) {
            None => return Ok(Some(hash)),
            Some(why) => format!("refused: {why}"),
        }
    } else {
        format!("{}: its text was not read", hook.file)
    };
    Err(format!("{}: its shader hook is not used ({why}); the family's own shader draws", m.name))
}

pub fn own_variant(
    hook: Option<&(u64, String)>,
    entry: &str,
    base: &[ShaderDefVal],
) -> Option<(Handle<Shader>, Vec<ShaderDefVal>)> {
    let (hash, key) = hook?;
    let h = drawn(*hash, key)?;
    let (shader, ..) = variant_shader(h, entry)?;
    let mut defs = base.to_vec();
    defs.extend(hook_defs(h)?);
    admit(h, entry, &defs).then_some((shader, defs))
}

pub struct PipelineEntries {
    pub fragment: &'static str,
    pub vertex: Option<&'static str>,
    pub prepass_vertex: Option<&'static str>,
    pub prepass_fragment: &'static str,
}

pub fn specialize(
    descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
    hash: u64,
    e: &PipelineEntries,
) {
    let Some(flags) = hook_defs(hash) else { return };
    let with_flags = |defs: &[ShaderDefVal]| {
        let mut out = defs.to_vec();
        out.extend(flags.iter().cloned());
        out
    };
    let prepass = descriptor
        .vertex
        .shader_defs
        .iter()
        .any(|d| matches!(d, ShaderDefVal::Bool(n, true) if n == "PREPASS_PIPELINE"));
    if prepass {
        if let Some(entry) = e.prepass_vertex
            && let Some((shader, _, true)) = variant_shader(hash, entry)
        {
            let defs = with_flags(&descriptor.vertex.shader_defs);
            if admit(hash, entry, &defs) {
                descriptor.vertex.shader = shader;
                descriptor.vertex.shader_defs = defs;
            }
        }
        if crate::render::gbuffer::is_normal_prepass(descriptor)
            && let Some((shader, true, _)) = variant_shader(hash, e.prepass_fragment)
            && let Some(f) = descriptor.fragment.as_mut()
        {
            let defs = with_flags(&f.shader_defs);
            if admit(hash, e.prepass_fragment, &defs) {
                f.shader = shader;
                f.shader_defs = defs;
            }
        }
        return;
    }
    let (Some((fragment, ..)), Some(f)) = (variant_shader(hash, e.fragment), descriptor.fragment.as_mut()) else {
        return;
    };
    let fragment_defs = with_flags(&f.shader_defs);
    let Some(vertex_entry) = e.vertex else {
        if admit(hash, e.fragment, &fragment_defs) {
            f.shader = fragment;
            f.shader_defs = fragment_defs;
        }
        return;
    };
    let Some((vertex, ..)) = variant_shader(hash, vertex_entry) else { return };
    let vertex_defs = with_flags(&descriptor.vertex.shader_defs);
    let (fragment_ok, vertex_ok) = (admit(hash, e.fragment, &fragment_defs), admit(hash, vertex_entry, &vertex_defs));
    if !(fragment_ok && vertex_ok) {
        return;
    }
    f.shader = fragment;
    f.shader_defs = fragment_defs;
    descriptor.vertex.shader = vertex;
    descriptor.vertex.shader_defs = vertex_defs;
}

pub trait HookedMaterial: Asset {
    fn hook_wanted(&self) -> Option<&(u64, String)>;
    fn hook_drawn(&self) -> (Option<u64>, u64);
    fn set_hook_drawn(&mut self, hook: Option<u64>, epoch: u64);
}

pub fn follow_hooks<M: HookedMaterial>(mut seen: Local<u64>, mut materials: ResMut<Assets<M>>) {
    let now = settled();
    if now == *seen {
        return;
    }
    *seen = now;
    let changes: Vec<(AssetId<M>, Option<u64>, u64)> = materials
        .iter()
        .filter_map(|(id, m)| {
            let (hash, key) = m.hook_wanted()?;
            let d = drawn(*hash, key);
            let round = d.map_or(0, epoch);
            (m.hook_drawn() != (d, round)).then_some((id, d, round))
        })
        .collect();
    for (id, d, round) in changes {
        if let Some(mut m) = materials.get_mut(id) {
            m.set_hook_drawn(d, round);
        }
    }
}

// PORT(choice): a hook's composition is bounded: one whose family's shaders have not all loaded, or that is not
// composed and validated, within `COMPOSE_LIMIT` of its request (a def set a pipeline asked for: of that request) is
// refused for its package with the reason, and the family's own shader draws. The wait for the family's shaders and the
// composition share the one bound. The level's start waits for the hooks (`shell::game_level::frame`), so an unbounded
// wait would hold the loading screen; 60 s is far above a hook's measured composition on the development machines. The
// console had no package code to compose.
const COMPOSE_LIMIT: std::time::Duration = std::time::Duration::from_secs(60);

struct Running {
    hash: u64,
    since: std::time::Instant,
    file: String,
    accepted: Accepted,
    shaders: BTreeMap<&'static str, Handle<Shader>>,
    exact: Option<Vec<SetKey>>,
    never: Arc<[String]>,
    task: Task<Result<compose::CheckStats, CheckFailure>>,
}

struct Pending {
    hash: u64,
    request: HookRequest,
    accepted: Accepted,
    since: std::time::Instant,
    waiting: Vec<String>,
    logged: bool,
}

struct Variant {
    modules: Vec<(String, String)>,
    named: Vec<(ModulePath, Arc<HashSet<ModulePath>>)>,
}

impl Variant {
    fn of(modules: Vec<(String, String)>) -> Variant {
        let named = modules
            .iter()
            .map(|(path, source)| {
                let module = compose::module_path_of(path);
                let names = closure::named_modules(&module, source);
                (module, Arc::new(names))
            })
            .collect();
        Variant { modules, named }
    }
}

#[derive(Resource, Default)]
pub struct HookQueue {
    pending: Vec<Pending>,
    running: Vec<Running>,
    modules: HashMap<u64, Vec<Handle<Shader>>>,
    entries: BTreeMap<String, Handle<Shader>>,
    named: HashMap<AssetId<Shader>, Arc<HashSet<ModulePath>>>,
    never: HashMap<u64, Arc<[String]>>,
}

static REQUESTS: Mutex<Vec<Pending>> = Mutex::new(Vec::new());

pub fn request(r: HookRequest) -> u64 {
    let hash = hook_hash(r.family, &r.text);
    if state(hash).is_some() {
        return hash;
    }
    match check_hook(r.family, r.text.as_bytes(), &Limits::default()) {
        Ok(accepted) => {
            set_state(hash, HookState::Composing);
            REQUESTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(Pending {
                hash,
                request: r,
                accepted,
                since: std::time::Instant::now(),
                waiting: Vec::new(),
                logged: false,
            });
        }
        Err(problems) => {
            let why = problems
                .iter()
                .map(|(l, c, m)| if *l == 0 { format!("{}: {m}", r.file) } else { format!("{}:{l}:{c}: {m}", r.file) })
                .collect::<Vec<_>>()
                .join("; ");
            set_state(hash, HookState::Refused(why));
        }
    }
    hash
}

pub fn refusal(hash: u64) -> Option<String> {
    match state(hash)? {
        HookState::Refused(why) => Some(why),
        _ => None,
    }
}

enum Sources {
    Loaded(BTreeMap<String, String>),
    Loading(Vec<String>),
    Failed(String),
}

fn entry_sources(
    family: HookFamily,
    shaders: &Assets<Shader>,
    server: &AssetServer,
    held: &mut BTreeMap<String, Handle<Shader>>,
) -> Sources {
    let mut out = BTreeMap::new();
    let mut loading = BTreeSet::new();
    for (entry, _) in entries(family) {
        if let Some(source) = compose::included_entry(entry) {
            out.insert(entry.to_string(), source.to_string());
            continue;
        }
        let handle =
            held.entry(entry.to_string()).or_insert_with(|| server.load(format!("embedded://{CRATE}/{entry}")));
        match shaders.get(&*handle) {
            Some(shader) => {
                out.insert(entry.to_string(), shader.source.as_str().to_string());
            }
            None => match server.load_state(handle.id()) {
                LoadState::Failed(e) => {
                    return Sources::Failed(format!("its family's entry module {entry} did not load: {e}"));
                }
                _ => {
                    loading.insert(entry.to_string());
                }
            },
        }
    }
    if loading.is_empty() { Sources::Loaded(out) } else { Sources::Loading(loading.into_iter().collect()) }
}

enum Absent {
    Loading,
    Never(String),
}

fn absent(server: &AssetServer, module: &ModulePath) -> Absent {
    let Some(path) = closure::asset_path(module) else {
        return Absent::Never("a path relative to no module".into());
    };
    let Ok(asset) = AssetPath::try_parse(&path) else {
        return Absent::Never(format!("{path} is not an asset path"));
    };
    let Some(handle) = server.get_handle::<Shader>(asset) else {
        return Absent::Never(format!("nothing loads {path}"));
    };
    match server.load_state(handle.id()) {
        LoadState::Loading => Absent::Loading,
        LoadState::Failed(e) => Absent::Never(format!("{path} did not load: {e}")),
        LoadState::Loaded => Absent::Never(format!("{path} was loaded, then removed")),
        LoadState::NotLoaded => Absent::Never(format!("{path} is not loading")),
    }
}

fn listed(names: &[String]) -> String {
    let mut parts: Vec<String> = names.iter().take(ASKED_NAMED).cloned().collect();
    if names.len() > ASKED_NAMED {
        parts.push(format!("and {} more", names.len() - ASKED_NAMED));
    }
    parts.join(", ")
}

pub(super) fn start(
    mut queue: ResMut<HookQueue>,
    mut shaders: ResMut<Assets<Shader>>,
    server: Res<AssetServer>,
    device: Option<Res<RenderDevice>>,
    adapter: Option<Res<RenderAdapter>>,
    mut changed: MessageReader<AssetEvent<Shader>>,
) {
    queue.forget(changed.read());
    let (Some(device), Some(adapter)) = (device, adapter) else {
        queue.take_requests();
        return;
    };
    let caps =
        DeviceCaps::of("this device", device.features(), &device.limits(), adapter.get_downlevel_capabilities().flags);
    start_with(&mut queue, &mut shaders, &server, &caps);
}

impl HookQueue {
    fn take_requests(&mut self) {
        let taken = std::mem::take(&mut *REQUESTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        self.pending.extend(taken);
    }

    fn forget<'a>(&mut self, changed: impl Iterator<Item = &'a AssetEvent<Shader>>) {
        for event in changed {
            if let AssetEvent::Modified { id } | AssetEvent::Removed { id } = event {
                self.named.remove(id);
            }
        }
    }
}

fn registered_modules(shaders: &Assets<Shader>) -> HashMap<ModulePath, AssetId<Shader>> {
    shaders.iter().filter_map(|(id, shader)| Some((closure::registered_module(shader)?, id))).collect()
}

fn named_of(
    cache: &mut HashMap<AssetId<Shader>, Arc<HashSet<ModulePath>>>,
    shaders: &Assets<Shader>,
    id: AssetId<Shader>,
    module: &ModulePath,
) -> Option<Arc<HashSet<ModulePath>>> {
    if let Some(names) = cache.get(&id) {
        return Some(names.clone());
    }
    let Source::Wesl(text) = &shaders.get(id)?.source else { return None };
    let names = Arc::new(closure::named_modules(module, text));
    cache.insert(id, names.clone());
    Some(names)
}

fn start_with(queue: &mut HookQueue, shaders: &mut Assets<Shader>, server: &AssetServer, caps: &DeviceCaps) {
    queue.take_requests();
    let mut registered: Option<HashMap<ModulePath, AssetId<Shader>>> = None;
    let mut waiting = Vec::new();
    for mut p in std::mem::take(&mut queue.pending) {
        if p.since.elapsed() > COMPOSE_LIMIT {
            let still =
                if p.waiting.is_empty() { String::new() } else { format!(" (still loading: {})", listed(&p.waiting)) };
            let file = &p.request.file;
            refuse(
                p.hash,
                format!("{file}: its family's shaders did not load within {} s{still}", COMPOSE_LIMIT.as_secs()),
            );
            continue;
        }
        let variant = match entry_sources(p.request.family, shaders, server, &mut queue.entries) {
            Sources::Loaded(sources) => {
                let source_of = |e: &str| sources.get(e).cloned();
                match variant_modules(p.request.family, p.hash, &p.request.text, &source_of) {
                    Some(modules) => Variant::of(modules),
                    None => {
                        waiting.push(p);
                        continue;
                    }
                }
            }
            Sources::Loading(entries) => {
                p.waiting = entries;
                waiting.push(p);
                continue;
            }
            Sources::Failed(why) => {
                refuse(p.hash, format!("{}: {why}", p.request.file));
                continue;
            }
        };
        let registered = registered.get_or_insert_with(|| registered_modules(shaders));
        let (loading, never) = {
            let view: &Assets<Shader> = shaders;
            let cache = &mut queue.named;
            let roots: Vec<ModulePath> = variant.named.iter().map(|(m, _)| m.clone()).collect();
            let reached = closure::reach(&roots, &mut |m| match variant.named.iter().find(|(v, _)| v == m) {
                Some((_, names)) => Some(names.clone()),
                None => named_of(cache, view, *registered.get(m)?, m),
            });
            let (mut loading, mut never) = (Vec::new(), Vec::new());
            for m in &reached.absent {
                match absent(server, m) {
                    Absent::Loading => loading.push(m.to_string()),
                    Absent::Never(why) => never.push(format!("`{m}` ({why})")),
                }
            }
            loading.sort();
            never.sort();
            (loading, never)
        };
        if !loading.is_empty() {
            if !p.logged {
                info!(
                    "shader hook {}: its family's shaders import {} module(s) still loading; its check waits for them \
                     ({})",
                    p.request.file,
                    loading.len(),
                    listed(&loading)
                );
                p.logged = true;
            }
            p.waiting = loading;
            waiting.push(p);
            continue;
        }
        let Pending { hash, request: r, accepted, since, .. } = p;
        let mut handles = Vec::new();
        let mut entry_shaders = BTreeMap::new();
        for (path, src) in variant.modules {
            let handle = shaders.add(Shader::from_wesl(src, path.clone()));
            if let Some((entry, _)) = entries(r.family).iter().find(|(e, _)| variant_path(hash, e) == path) {
                entry_shaders.insert(*entry, handle.clone());
            }
            handles.push(handle);
        }
        queue.modules.insert(hash, handles);
        let scope = match &r.sets {
            Some(sets) => Scope::Listed(
                sets.iter()
                    .map(|(e, d)| {
                        let mut defs = d.clone();
                        defs.extend(compose::hook_flags(&accepted));
                        (e.to_string(), defs)
                    })
                    .collect(),
            ),
            None => Scope::Mesh { always: r.always.clone(), optional: r.optional.clone() },
        };
        if !never.is_empty() {
            debug!(
                "shader hook {}: its family's shaders name {} module(s) that will not load ({}); a def set whose \
                 composition imports one does not compose",
                r.file,
                never.len(),
                listed(&never)
            );
        }
        let never: Arc<[String]> = never.into();
        queue.never.insert(hash, never.clone());
        let task = spawn_check(shaders, caps, hash, &accepted, scope);
        info!("shader hook {}: checked ({}); composing with its family on a worker", r.file, accepted.summary());
        let file = r.file.clone();
        queue.running.push(Running { hash, since, file, accepted, shaders: entry_shaders, exact: None, never, task });
    }
    queue.pending.extend(waiting);
    let wanted = std::mem::take(&mut sets().wanted);
    let mut by_hook: BTreeMap<u64, Vec<(String, Vec<ShaderDefVal>)>> = BTreeMap::new();
    for (hash, entry, defs) in wanted {
        by_hook.entry(hash).or_default().push((entry, defs));
    }
    for (hash, list) in by_hook {
        let Some(HookState::Ready { shaders: entry_shaders, accepted }) = state(hash) else {
            continue;
        };
        let keys: Vec<SetKey> = list.iter().map(|(e, d)| (e.clone(), def_key(d))).collect();
        sets().in_flight.extend(keys.iter().map(|k| (hash, k.clone())));
        info!(
            "shader hook h{hash:016x}: {} def set(s) a pipeline asked for: composing them on a worker ({})",
            keys.len(),
            asked_text(&keys)
        );
        let task = spawn_check(shaders, caps, hash, &accepted, Scope::Exact(list));
        sets().checking += 1;
        let file = format!("h{hash:016x}");
        let since = std::time::Instant::now();
        let never = queue.never.get(&hash).cloned().unwrap_or_else(|| Arc::from(Vec::new()));
        let exact = Some(keys);
        queue.running.push(Running { hash, since, file, accepted, shaders: entry_shaders, exact, never, task });
    }
}

const ASKED_NAMED: usize = 4;

fn asked_text(keys: &[SetKey]) -> String {
    let mut parts: Vec<String> = keys.iter().take(ASKED_NAMED).map(|(e, d)| format!("{e}: {d}")).collect();
    if keys.len() > ASKED_NAMED {
        parts.push(format!("and {} more", keys.len() - ASKED_NAMED));
    }
    parts.join("; ")
}

fn spawn_check(
    shaders: &Assets<Shader>,
    caps: &DeviceCaps,
    hash: u64,
    accepted: &Accepted,
    scope: Scope,
) -> Task<Result<compose::CheckStats, CheckFailure>> {
    let snapshot: Vec<(String, AssetId<Shader>, Shader)> = shaders
        .iter()
        .map(|(id, s)| (s.path.strip_prefix("embedded://").unwrap_or(&s.path).to_string(), id, s.clone()))
        .filter(|(p, _, _)| !p.is_empty())
        .collect();
    let crate_sources: BTreeMap<String, String> = snapshot
        .iter()
        .filter(|(p, _, _)| p.starts_with(CRATE))
        .map(|(p, _, s)| (p.clone(), s.source.as_str().to_string()))
        .collect();
    let caps = caps.clone();
    let checked = accepted.clone();
    AsyncComputeTaskPool::get().spawn(async move {
        let mut composer = Composer::new(&snapshot, &caps.globals);
        compose::check_variant(&mut composer, hash, &checked, &crate_sources, &caps, &scope, &mut |_| {})
    })
}

pub(super) fn finish(mut queue: ResMut<HookQueue>) {
    let mut still = Vec::new();
    for mut run in std::mem::take(&mut queue.running) {
        let result = match block_on(poll_once(&mut run.task)) {
            Some(result) => result,
            None if run.since.elapsed() > COMPOSE_LIMIT => Err(CheckFailure {
                messages: vec![format!("not composed and validated within {} s", COMPOSE_LIMIT.as_secs())],
                import_not_loaded: false,
            }),
            None => {
                still.push(run);
                continue;
            }
        };
        if let Some(keys) = run.exact {
            finish_exact(run.hash, &run.file, keys, result, &run.never);
            continue;
        }
        match result {
            Ok(stats) => {
                let composed = stats.analysed.as_ref().map_or_else(|| "none".to_string(), |a| a.summary());
                info!(
                    "shader hook {}: composed, validated and analysed for {} def sets ({} distinct) on this device; as \
                     composed: {composed}; the entry points' function memory at most {} bytes",
                    run.file, stats.sets, stats.validated, stats.entry_frame
                );
                sets().admitted.entry(run.hash).or_default().extend(stats.admitted);
                set_state(run.hash, HookState::Ready { shaders: run.shaders, accepted: run.accepted });
                SETTLED.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
            }
            Err(failure) => refuse(
                run.hash,
                format!(
                    "{}: does not compose with its family: {}{}",
                    run.file,
                    failure.messages.join("; "),
                    unloaded(&failure, &run.never)
                ),
            ),
        }
    }
    queue.running = still;
}

fn refuse(hash: u64, why: String) {
    warn!("shader hook refused: {why}; the family's own shader draws");
    set_state(hash, HookState::Refused(why));
    SETTLED.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
}

fn unloaded(failure: &CheckFailure, never: &[String]) -> String {
    match (failure.import_not_loaded, never.is_empty()) {
        (false, _) => String::new(),
        (true, false) => format!("; its family's shaders import modules that will not load: {}", listed(never)),
        (true, true) => "; every module its family's shaders name was among the shaders when the check started".into(),
    }
}

fn finish_exact(
    hash: u64,
    file: &str,
    keys: Vec<SetKey>,
    result: Result<compose::CheckStats, CheckFailure>,
    never: &[String],
) {
    let mut s = sets();
    s.checking = s.checking.saturating_sub(1);
    for k in &keys {
        s.in_flight.remove(&(hash, k.clone()));
    }
    match result {
        Ok(stats) => {
            let admitted: BTreeSet<SetKey> = stats.admitted.into_iter().collect();
            for k in keys.iter().filter(|k| !admitted.contains(*k)) {
                warn!("shader hook {file}: def set of {} not admitted ({}); the family's own shader draws", k.0, k.1);
                s.denied.entry(hash).or_default().insert(k.clone());
            }
            info!("shader hook {file}: {} def set(s) a pipeline asked for admitted", admitted.len());
            s.admitted.entry(hash).or_default().extend(admitted);
        }
        Err(failure) => {
            warn!(
                "shader hook {file}: def sets a pipeline asked for refused: {}{}; the family's own shader draws there",
                failure.messages.join("; "),
                unloaded(&failure, never)
            );
            s.denied.entry(hash).or_default().extend(keys);
        }
    }
    *s.epochs.entry(hash).or_default() += 1;
    drop(s);
    SETTLED.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use bevy::asset::io::embedded::EmbeddedAssetRegistry;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::shader::ShaderLoader;

    use super::*;

    fn serial() -> std::sync::MutexGuard<'static, ()> {
        static SERIAL: Mutex<()> = Mutex::new(());
        SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[test]
    fn a_request_is_checked_at_once() {
        let _serial = serial();
        let sky = "fn surface(input: SurfaceIn, base: Surface, sky_texture: texture_2d<f32>, sky_sampler: sampler) -> \
                   Surface {\n    var out = base;\n    var t = input.time;\n    while (t > 0.0) { t -= 1.0; }\n    return out;\n}\n";
        let refused = request(HookRequest::sky("shaders/while.wgsl", Arc::from(sky)));
        assert!(
            matches!(state(refused), Some(HookState::Refused(why)) if why.contains("loops must be")),
            "{:?}",
            state(refused)
        );
        let object = request(HookRequest::object("shaders/glow.wgsl", Arc::from(ssx_content::shader::OBJECT_TEMPLATE)));
        assert!(matches!(state(object), Some(HookState::Composing)));
        assert!(composing());
    }

    #[test]
    fn the_other_families_requests_are_checked_as_theirs() {
        let _serial = serial();
        use ssx_content::shader::HookFamily;
        let own = |family: HookFamily, file: &str, text: &str| {
            HookRequest::own(family, file, Arc::from(text), vec![("entry.wesl", Vec::new())])
        };
        for family in [HookFamily::Midground, HookFamily::Particles, HookFamily::Post, HookFamily::Ui] {
            let file = format!("shaders/{}.wgsl", family.as_str());
            let hash = request(own(family, &file, family.template()));
            assert!(matches!(state(hash), Some(HookState::Composing)), "{family:?}: {:?}", state(hash));
        }
        let terrain =
            request(HookRequest::terrain("shaders/ice.wgsl", Arc::from(ssx_content::shader::TERRAIN_TEMPLATE)));
        assert!(matches!(state(terrain), Some(HookState::Composing)), "{:?}", state(terrain));
        let discard = "fn surface(input: SurfaceIn, base: Surface) -> Surface {\n    discard;\n    return base;\n}\n";
        let refused = request(own(HookFamily::Post, "shaders/discard.wgsl", discard));
        assert!(
            matches!(state(refused), Some(HookState::Refused(why)) if why.contains("`discard`")),
            "{:?}",
            state(refused)
        );
        let vertex = format!(
            "{}\nfn vertex_offset(input: VertexIn) -> vec3<f32> {{\n    return vec3(0.0);\n}}\n",
            ssx_content::shader::PARTICLES_IDENTITY
        );
        let refused = request(own(HookFamily::Particles, "shaders/vertex.wgsl", &vertex));
        assert!(matches!(state(refused), Some(HookState::Refused(_))), "{:?}", state(refused));
    }

    #[test]
    fn the_presentation_families_requests_are_checked_as_theirs() {
        let _serial = serial();
        use ssx_content::shader::HookFamily;
        type Make = fn(&str, Arc<str>) -> HookRequest;
        let globe = |file: &str, text: Arc<str>| {
            HookRequest::own(HookFamily::Globe, file, text, vec![(crate::ui::globe::render::HOOK_ENTRY, Vec::new())])
        };
        let requests: [(HookFamily, Make); 4] = [
            (HookFamily::Ghost, HookRequest::ghost),
            (HookFamily::Geotag, HookRequest::geotag),
            (HookFamily::Ribbon, HookRequest::ribbon),
            (HookFamily::Globe, globe),
        ];
        for (family, make) in requests {
            let file = format!("shaders/{}.wgsl", family.as_str());
            let hash = request(make(&file, Arc::from(family.template())));
            assert!(matches!(state(hash), Some(HookState::Composing)), "{family:?}: {:?}", state(hash));
            let discard = family.identity().replace("return base;", "discard;\n    return base;");
            let refused = request(make("shaders/discard.wgsl", Arc::from(discard)));
            assert!(
                matches!(state(refused), Some(HookState::Refused(why)) if why.contains("`discard`")),
                "{family:?}: {:?}",
                state(refused)
            );
            let vertex = format!(
                "{}\nfn vertex_offset(input: VertexIn) -> vec3<f32> {{\n    return vec3(0.0);\n}}\n",
                family.identity()
            );
            let refused = request(make("shaders/vertex.wgsl", Arc::from(vertex)));
            assert!(matches!(state(refused), Some(HookState::Refused(_))), "{family:?}: {:?}", state(refused));
        }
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
        updates_until(&mut app, "the entry module loaded", |app| {
            app.world().resource::<Assets<Shader>>().contains(&entry)
        });
        handles.push(entry);
        REQUESTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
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
        let all = super::super::headless::loaded_shaders().expect("the program's shaders");
        let (mut app, _held) = shader_app(&all, &[LATE]);
        let text = format!("{}\n// the race test's hook\n", HookFamily::Ghost.identity());
        let hash = request(HookRequest::ghost("shaders/race.wgsl", Arc::from(text)));
        let (_, _, late) = all.iter().find(|(p, _, _)| p == LATE).expect("the PBR module among the program's shaders");
        embed(&app, LATE, late);
        let late: Handle<Shader> = app.world().resource::<AssetServer>().load(format!("embedded://{LATE}"));
        step(&mut app);
        assert!(!app.world().resource::<Assets<Shader>>().contains(&late), "the module loaded before the first frame");
        let started_without_it = !app.world().resource::<HookQueue>().running.is_empty();
        let waits: Vec<String> =
            app.world().resource::<HookQueue>().pending.iter().flat_map(|p| p.waiting.clone()).collect();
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
        let all = super::super::headless::loaded_shaders().expect("the program's shaders");
        let (mut app, _held) = shader_app(&all, &[MISSING]);
        let text = format!("{}\n// the missing-module test's hook\n", HookFamily::Ghost.identity());
        let hash = request(HookRequest::ghost("shaders/missing.wgsl", Arc::from(text)));
        updates_until(&mut app, "the hook settled", |app| {
            step(app);
            !matches!(state(hash), Some(HookState::Composing))
        });
        let Some(HookState::Refused(why)) = state(hash) else { panic!("not refused: {:?}", state(hash)) };
        let named =
            "`ssx_bevy::rider::ghost::hook_types` (nothing loads embedded://ssx_bevy/rider/ghost/hook_types.wesl)";
        assert!(
            why.contains("its family's shaders import modules that will not load: ") && why.contains(named),
            "{why}"
        );
    }

    #[test]
    fn every_crate_module_the_families_shaders_name_is_among_the_programs_shaders() {
        let all = super::super::headless::loaded_shaders().expect("the program's shaders");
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
            assert!(
                crate_absent.is_empty(),
                "{family:?}: crate modules not among the program's shaders: {crate_absent:?}"
            );
            assert!(walk.present.len() > variant.named.len(), "{family:?}: its variant names no module of the program");
            never.extend(absent);
        }
        assert_eq!(never.into_iter().collect::<Vec<_>>(), ["bevy_pbr::meshlet::visibility_buffer_resolve"]);
    }
}
