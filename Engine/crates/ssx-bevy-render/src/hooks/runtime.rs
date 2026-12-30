//! The shader hooks a level's materials name, from request to pipeline: each hook module checked on naga's IR, its
//! variant registered (the family's entry modules again below `ssx_bevy/hooks/h<hash>/` beside the module), composed
//! and validated on a worker for the sets the family's pipelines request for the material's meshes on this device;
//! then ready (the materials switch to it) or refused (the family's own shader draws; the reason is logged and kept for
//! the `--mod-dev` overlay). A pipeline takes the variant only for a def set a check composed, validated and analysed
//! ([`admit`]); any other set draws the family's own shader, is checked on a worker, and the pipeline is specialized
//! again when it is admitted. Port feature, not in the original (`Docs/architecture/content.md` §15.6).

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
    self, CheckFailure, Composer, DeviceCaps, IncludedEntries, Scope, def_key, entries, variant_modules, variant_path,
};
use super::sets::CRATE;

/// A hook's state.
#[derive(Clone, Debug)]
pub enum HookState {
    /// Checked on its IR; its variant composing.
    Composing,
    /// Composed and validated: the variant's entry shaders by entry path, and what it defines.
    Ready { shaders: BTreeMap<&'static str, Handle<Shader>>, accepted: Accepted },
    /// Refused: why (the family's own shader draws).
    Refused(String),
}

/// Every hook by its hash, read by the materials' `specialize` (render world; no world access there).
static HOOKS: RwLock<BTreeMap<u64, HookState>> = RwLock::new(BTreeMap::new());

/// A hook's state, when it was requested.
pub fn state(hash: u64) -> Option<HookState> {
    HOOKS.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(&hash).cloned()
}

fn set_state(hash: u64, s: HookState) {
    HOOKS.write().unwrap_or_else(std::sync::PoisonError::into_inner).insert(hash, s);
}

/// Counts the hooks that became ready or were refused (the materials look again when it moves).
static SETTLED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Each material's last hook drawn (by the material's name): kept while an edit of its hook composes, and when the
/// edit is refused (`--mod-dev`).
static LAST_GOOD: Mutex<BTreeMap<String, u64>> = Mutex::new(BTreeMap::new());

pub fn settled() -> u64 {
    SETTLED.load(std::sync::atomic::Ordering::Acquire)
}

/// The hook a material named `key` draws for the requested `hash`: it when ready (remembered as the material's good
/// one), else the material's last good hook, else none (the family's own shader).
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

/// A def set of an entry: `(entry path, def key)`.
type SetKey = (String, String);

/// Per hook: the sets a check composed, validated and analysed (a pipeline may take the variant with them), those it
/// refused, the sets pipelines asked for that wait for their check (with their defs), and how many rounds of sets
/// were admitted (the materials' pipeline key carries it, so they are specialized again).
struct Sets {
    admitted: BTreeMap<u64, BTreeSet<SetKey>>,
    denied: BTreeMap<u64, BTreeSet<SetKey>>,
    wanted: Vec<(u64, String, Vec<ShaderDefVal>)>,
    /// The sets being checked (asked for again meanwhile, they are not queued twice).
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

/// Whether a pipeline may draw hook `hash`'s variant of `entry` with `defs` (the def set as the pipeline has it, the
/// hook flags included): only a set a check composed, validated and analysed. Any other set is asked for (checked on
/// a worker; the pipeline is specialized again when it is admitted) and the family's own shader draws meanwhile; a
/// set a check refused keeps the family's own shader. Never a set unchecked: a wgpu validation error ends the game.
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

/// How many rounds of def sets hook `hash` has had admitted (a material's pipeline key carries it).
pub fn epoch(hash: u64) -> u64 {
    sets().epochs.get(&hash).copied().unwrap_or(0)
}

/// The defs a ready hook's pipelines add: one flag per hook it defines.
pub fn hook_defs(hash: u64) -> Option<Vec<ShaderDefVal>> {
    match state(hash)? {
        HookState::Ready { accepted, .. } => Some(compose::hook_flags(&accepted)),
        _ => None,
    }
}

/// Whether a hook still composes, or a def set a pipeline asked for waits for its check (the family's own shader
/// draws until it settles): a picture of the level waits for it as for a compiling pipeline.
pub fn composing() -> bool {
    let s = sets();
    if !s.wanted.is_empty() || s.checking > 0 {
        return true;
    }
    drop(s);
    HOOKS.read().unwrap_or_else(std::sync::PoisonError::into_inner).values().any(|s| matches!(s, HookState::Composing))
}

/// One line for the `--mod-dev` overlay: the hooks composing, ready and refused, and the last refusal's reason.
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

/// The variant shader of `entry` of a ready hook, and whether it defines (surface, vertex).
pub fn variant_shader(hash: u64, entry: &str) -> Option<(Handle<Shader>, bool, bool)> {
    match state(hash)? {
        HookState::Ready { shaders, accepted } => {
            Some((shaders.get(entry)?.clone(), accepted.surface.is_some(), accepted.vertex.is_some()))
        }
        _ => None,
    }
}

/// The hash a hook module is known by (its family and text).
pub fn hook_hash(family: HookFamily, text: &str) -> u64 {
    let h = ssx_content::ContentHash::of(format!("{}\n{text}", family.as_str()).as_bytes());
    let bytes = h.to_string();
    u64::from_str_radix(&bytes[..16], 16).unwrap_or(0)
}

/// A hook a material asks for: its family, the package file (for messages), the text, the mesh attributes its meshes
/// always and sometimes carry (`VERTEX_*`: the sets checked are those of such meshes in the game's views).
#[derive(Clone, Debug)]
pub struct HookRequest {
    pub family: HookFamily,
    pub file: String,
    pub text: Arc<str>,
    pub always: BTreeSet<&'static str>,
    pub optional: BTreeSet<&'static str>,
    /// An own pipeline's def sets, all known at the request (`(entry, defs)` without the hook flags): its first check
    /// composes exactly these instead of every combination of the module's flags.
    pub sets: Option<Vec<(&'static str, Vec<ShaderDefVal>)>>,
}

impl HookRequest {
    /// A material of the object family: a package's glTF meshes carry positions and normals, and UV 0, UV 1 (the
    /// vertex colour's lanes) and tangents where the file gives them (`render::objects::load::to_bevy_mesh`).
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

    /// A terrain material: the terrain's meshes carry positions, normals, the vertex colour (the snow weights) and
    /// UV 0, UV 1 (the vertex colour's other lanes; `render::terrain::terrain_mesh`).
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

    /// A hook of a family that draws with pipelines of its own (the mid-ground, the particles, the post chain, the
    /// UI): no mesh defs; `sets`, the pipelines' def sets.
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

    /// A material of the character family (a part's material, or a worn item's look): the riders' meshes carry
    /// positions and normals, and UV 0, UV 1 (`player_hair`'s AO), tangents and the skin where they have them
    /// (`render::objects::part`, `rider::skin`).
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

    /// A dome's material (the dome's own pipeline: no mesh defs).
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

    /// The rival ghosts' material (round modhooks3): the hologram's parts carry positions, normals and the skin, and
    /// UV 0 and tangents where the model gives them (`rider::ghosts::part_mesh`).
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

    /// A geotag tier's material (round modhooks3): its mesh carries positions and normals, and UV 0 and the vertex
    /// colour where the `.geom` gives them (`render::geotags::to_mesh`).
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

    /// The trails' hook (round modhooks3): the tube's mesh holds only each vertex's number; its pipelines set the
    /// vertex colour and, drawing a hook, UV 0 (the place along the trail; `render::ribbons::RibbonMaterial`).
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

/// A package material's shader hook for a family drawn by `drawn_by`: requested (`request_of` makes the request of the
/// hook's file and text), else why it is not used (the family's own shader draws; the caller reports it).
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

/// The variant of `entry` an own pipeline draws for the hook it names (`hook`: the hash requested and the name it is
/// kept under): its shader and its def set (`base` and the hook's flags) once the hook is ready and a check admitted
/// that set; else `None`, the family's own shader (a set not checked yet is asked for, [`admit`]).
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

/// The entry modules a family's material pipelines take in a hook variant (paths below `ssx_bevy/`, as
/// [`compose::entries`] names them).
pub struct PipelineEntries {
    /// The main pass's fragment and vertex shaders (no vertex shader: the family has no vertex hook, its own draws).
    pub fragment: &'static str,
    pub vertex: Option<&'static str>,
    /// A prepass's vertex shader (for a vertex hook) and the level camera's normal prepass fragment (for a surface
    /// hook; the cascades' fragment stays the family's alpha test).
    pub prepass_vertex: Option<&'static str>,
    pub prepass_fragment: &'static str,
}

/// A material with a package's shader hook: the family's entry shaders of the hook's variant, with the hook's flags,
/// for a def set a check composed, validated and analysed ([`admit`]); a prepass takes the variant's vertex shader for
/// a vertex hook and, in the level camera's normal prepass, its gbuffer fragment for a surface hook. A hook not ready,
/// or a set not admitted (yet), leaves the family's own shaders: never a set unchecked.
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
        if crate::gbuffer::is_normal_prepass(descriptor)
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
        // a family without a vertex hook: the fragment alone (its own vertex shader stays, defs and all)
        if admit(hash, e.fragment, &fragment_defs) {
            f.shader = fragment;
            f.shader_defs = fragment_defs;
        }
        return;
    };
    let Some((vertex, ..)) = variant_shader(hash, vertex_entry) else { return };
    let vertex_defs = with_flags(&descriptor.vertex.shader_defs);
    // both stages ask (each set waits for its own check); the variant draws only when both are admitted
    let (fragment_ok, vertex_ok) = (admit(hash, e.fragment, &fragment_defs), admit(hash, vertex_entry, &vertex_defs));
    if !(fragment_ok && vertex_ok) {
        return;
    }
    f.shader = fragment;
    f.shader_defs = fragment_defs;
    descriptor.vertex.shader = vertex;
    descriptor.vertex.shader_defs = vertex_defs;
}

/// A material that may draw a package's hook ([`follow_hooks`]).
pub trait HookedMaterial: Asset {
    /// The hook the material names and the key it is kept under (`None`: none).
    fn hook_wanted(&self) -> Option<&(u64, String)>;
    /// The hook drawn and its round of admitted def sets.
    fn hook_drawn(&self) -> (Option<u64>, u64);
    fn set_hook_drawn(&mut self, hook: Option<u64>, epoch: u64);
}

/// A hook settled (composed and validated, or refused), or a round of its def sets admitted: the materials that name
/// it draw it, or their last good one, or the family's own shader (only the materials whose hook or round changes are
/// touched: their pipelines are specialized again).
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

/// A composition running on a worker.
struct Running {
    hash: u64,
    /// When the hook (or the def sets) was asked for.
    since: std::time::Instant,
    file: String,
    accepted: Accepted,
    /// The variant's entry shaders by entry path.
    shaders: BTreeMap<&'static str, Handle<Shader>>,
    /// The exact sets pipelines asked for (`None`: the hook's first check).
    exact: Option<Vec<SetKey>>,
    /// The modules its family's shaders name that will not load (a set that imports one does not compose).
    never: Arc<[String]>,
    task: Task<Result<compose::CheckStats, CheckFailure>>,
}

/// A request whose composition has not started: its family's shaders are not all loaded yet.
struct Pending {
    hash: u64,
    request: HookRequest,
    accepted: Accepted,
    since: std::time::Instant,
    /// What it waited for when last looked at (the bound's refusal names it), and whether its wait for the modules its
    /// family's shaders name was logged.
    waiting: Vec<String>,
    logged: bool,
}

/// A variant's modules (asset path, WESL source), each with its module path and the module paths it names.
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

/// Requests not started yet, the running checks, and the variants' modules (kept so the assets stay).
#[derive(Resource, Default)]
pub struct HookQueue {
    pending: Vec<Pending>,
    running: Vec<Running>,
    modules: HashMap<u64, Vec<Handle<Shader>>>,
    /// The families' entry shaders, loaded once and held: a handle dropped the frame it was made would let the asset
    /// server drop the load, and the hook would wait for its sources for good.
    entries: BTreeMap<String, Handle<Shader>>,
    /// What each shader names (`closure::named_modules`), by its id: read once, forgotten when the shader changes.
    named: HashMap<AssetId<Shader>, Arc<HashSet<ModulePath>>>,
    /// Per hook: the modules its family's shaders name that will not load, as its first check found them.
    never: HashMap<u64, Arc<[String]>>,
    /// The entry modules added from their text, by their path ([`IncludedEntries`]; none without the UI).
    included: Option<IncludedEntries>,
}

impl HookQueue {
    /// The queue of a program whose entry modules `included` adds from their text ([`super::HooksPlugin`]).
    pub fn new(included: IncludedEntries) -> HookQueue {
        HookQueue { included: Some(included), ..default() }
    }
}

/// Every request so far not taken by the queue (a level loads on a worker, before the world sees it).
static REQUESTS: Mutex<Vec<Pending>> = Mutex::new(Vec::new());

/// Asks for a hook (any thread): checked on its IR at once — refused there, or queued for its composition. Returns its
/// hash (the materials key their variant by it). A refusal here is the caller's to report ([`refusal`]): a level loads
/// on a worker, where nothing may be logging yet.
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

/// Why the hook `hash` was refused, if it was (at its request or by its composition).
pub fn refusal(hash: u64) -> Option<String> {
    match state(hash)? {
        HookState::Refused(why) => Some(why),
        _ => None,
    }
}

/// A family's entry sources, as far as the asset server has loaded them.
enum Sources {
    Loaded(BTreeMap<String, String>),
    /// The entry modules still loading.
    Loading(Vec<String>),
    /// An entry module whose load failed: why.
    Failed(String),
}

/// The entry sources of a family as the asset server loaded them, or as `included` adds them from their text; the
/// handles are kept in `held`.
fn entry_sources(
    family: HookFamily,
    shaders: &Assets<Shader>,
    server: &AssetServer,
    included: Option<IncludedEntries>,
    held: &mut BTreeMap<String, Handle<Shader>>,
) -> Sources {
    let mut out = BTreeMap::new();
    let mut loading = BTreeSet::new();
    for (entry, _) in entries(family) {
        // an entry the program adds from its text (no asset server load to wait for)
        if let Some(source) = included.and_then(|of| of(entry)) {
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

/// A module the family's shaders name that is not among the shaders: still loading (the check waits for it), or not to
/// be, and why.
enum Absent {
    Loading,
    Never(String),
}

/// What the asset server knows of `module`'s shader, which is not among the shaders. Every shader library is asked for
/// at its plugin's build (`load_shader_library!`, `bevy_shader` 0.20 `lib.rs` 27–39: an embedded asset, loaded for good;
/// every crate module another imports is one, `tests/wesl_compose.rs` `every_imported_module_is_loaded_at_build`), and
/// a load in flight is `LoadState::Loading` until its asset is in the world (`bevy_asset` 0.20 `server/mod.rs`
/// 2114–2127; `server/info.rs` 474 inserts the asset before the state becomes `Loaded`): a module no load is asked for,
/// or whose load failed, will not be among the shaders.
fn absent(server: &AssetServer, module: &ModulePath) -> Absent {
    let Some(path) = closure::asset_path(module) else {
        return Absent::Never("a path relative to no module".into());
    };
    // parsed without a panic (`From<String>` unwraps the parse, `bevy_asset` 0.20 `path.rs` 610–614)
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

/// Modules named in the log and in a refusal, at most [`ASKED_NAMED`] (the rest counted).
fn listed(names: &[String]) -> String {
    let mut parts: Vec<String> = names.iter().take(ASKED_NAMED).cloned().collect();
    if names.len() > ASKED_NAMED {
        parts.push(format!("and {} more", names.len() - ASKED_NAMED));
    }
    parts.join(", ")
}

/// Starts the queued requests' compositions (main world: the shaders, the device's capabilities).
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
    /// Takes the requests made since (any thread) into the queue.
    fn take_requests(&mut self) {
        let taken = std::mem::take(&mut *REQUESTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        self.pending.extend(taken);
    }

    /// Forgets what the shaders that changed or went name (read again when a walk reaches them).
    fn forget<'a>(&mut self, changed: impl Iterator<Item = &'a AssetEvent<Shader>>) {
        for event in changed {
            if let AssetEvent::Modified { id } | AssetEvent::Removed { id } = event {
                self.named.remove(id);
            }
        }
    }
}

/// Every WESL shader by the module path the shader cache registers it under (`closure::registered_module`).
fn registered_modules(shaders: &Assets<Shader>) -> HashMap<ModulePath, AssetId<Shader>> {
    shaders.iter().filter_map(|(id, shader)| Some((closure::registered_module(shader)?, id))).collect()
}

/// What the WESL shader `id` (the module `module`) names, read once into `cache`; `None` when it is not among the
/// shaders.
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

/// [`start`] on a device with the capabilities `caps`. A request's check starts once every module its variant's
/// composition can name is among the shaders, or will not be: its family's entry modules, then every module those and
/// the hook module name, followed through each module reached (`closure`). A module still loading holds the request (the
/// check composes with the shaders as they are when it starts, and Bevy's composer fails a module path it does not
/// find); a module that will not load does not hold it, and a def set whose composition imports one fails, named.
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
        // made again each frame it waits: the entry modules as they are when its check starts
        let variant = match entry_sources(p.request.family, shaders, server, queue.included, &mut queue.entries) {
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
            // an own pipeline's sets as its pipelines will have them: the hook's flags added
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
    // the def sets pipelines asked for, of the hooks that are ready: checked exactly
    let wanted = std::mem::take(&mut sets().wanted);
    let mut by_hook: BTreeMap<u64, Vec<(String, Vec<ShaderDefVal>)>> = BTreeMap::new();
    for (hash, entry, defs) in wanted {
        by_hook.entry(hash).or_default().push((entry, defs));
    }
    for (hash, list) in by_hook {
        let Some(HookState::Ready { shaders: entry_shaders, accepted }) = state(hash) else {
            // a hook refused or replaced meanwhile: its pipelines keep the family's own shader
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

/// Def sets a pipeline asked for named in the log, at most [`ASKED_NAMED`] (the rest counted).
const ASKED_NAMED: usize = 4;

/// `keys` as the log names them: each set's entry and its defs.
fn asked_text(keys: &[SetKey]) -> String {
    let mut parts: Vec<String> = keys.iter().take(ASKED_NAMED).map(|(e, d)| format!("{e}: {d}")).collect();
    if keys.len() > ASKED_NAMED {
        parts.push(format!("and {} more", keys.len() - ASKED_NAMED));
    }
    parts.join("; ")
}

/// A check of hook `hash`'s variant for `scope` on a worker, with every shader as the render world's cache holds it, on
/// a device with the capabilities `caps`.
fn spawn_check(
    shaders: &Assets<Shader>,
    caps: &DeviceCaps,
    hash: u64,
    accepted: &Accepted,
    scope: Scope,
) -> Task<Result<compose::CheckStats, CheckFailure>> {
    // every shader as the render world's cache holds it, and every crate module's text (the sets' flags)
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

/// Collects finished compositions: ready (the variant's entry shaders) or refused.
pub(super) fn finish(mut queue: ResMut<HookQueue>) {
    let mut still = Vec::new();
    for mut run in std::mem::take(&mut queue.running) {
        let result = match block_on(poll_once(&mut run.task)) {
            Some(result) => result,
            // over the bound: refused (the worker's result, when it comes, is dropped with the task)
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

/// Refuses hook `hash` for `why` (logged; the family's own shader draws, the materials follow).
fn refuse(hash: u64, why: String) {
    warn!("shader hook refused: {why}; the family's own shader draws");
    set_state(hash, HookState::Refused(why));
    SETTLED.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
}

/// What a failure adds when a def set's composition imports a module not among the shaders: the modules its family's
/// shaders name that will not load (none known: every module they name was among the shaders when the check started).
fn unloaded(failure: &CheckFailure, never: &[String]) -> String {
    match (failure.import_not_loaded, never.is_empty()) {
        (false, _) => String::new(),
        (true, false) => format!("; its family's shaders import modules that will not load: {}", listed(never)),
        (true, true) => "; every module its family's shaders name was among the shaders when the check started".into(),
    }
}

/// The exact sets a check composed: admitted (the hook's pipelines are specialized again) or refused (they keep the
/// family's own shader), each named in the log.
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

/// The runtime's insides for the tests that need the program's shaders, which only the shell gathers (its
/// `hooks::runtime_tests`; pull request #185 moved them there): never in a program's build.
#[cfg(feature = "testkit")]
pub mod testkit {
    use super::*;

    /// How long a hook may wait for its family's shaders before it is refused.
    pub const COMPOSE_LIMIT: std::time::Duration = super::COMPOSE_LIMIT;

    /// Forgets the requests the queue has not taken (those of earlier tests of the process).
    pub fn clear_requests() {
        REQUESTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
    }

    /// The runtime's start on the device class `caps`.
    pub fn start_with(queue: &mut HookQueue, shaders: &mut Assets<Shader>, server: &AssetServer, caps: &DeviceCaps) {
        super::start_with(queue, shaders, server, caps);
    }

    /// The runtime's finish (a system).
    pub fn finish(queue: ResMut<HookQueue>) {
        super::finish(queue);
    }

    /// A check is running.
    pub fn is_running(queue: &HookQueue) -> bool {
        !queue.running.is_empty()
    }

    /// What the requests not started wait for.
    pub fn pending_waits(queue: &HookQueue) -> Vec<String> {
        queue.pending.iter().flat_map(|p| p.waiting.clone()).collect()
    }

    /// A variant's modules (asset path, WESL source), each with its module path and the module paths it names.
    pub fn named_modules(modules: Vec<(String, String)>) -> Vec<(ModulePath, Arc<HashSet<ModulePath>>)> {
        Variant::of(modules).named
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests of the hook runtime share its statics (the hooks, the requests): one at a time.
    fn serial() -> std::sync::MutexGuard<'static, ()> {
        static SERIAL: Mutex<()> = Mutex::new(());
        SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A hook that breaks the rules is refused at its request, before anything composes; one that keeps them waits
    /// for its composition.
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

    /// The terrain, mid-ground, particles, post and UI families' requests (round modhooks2) are checked as their
    /// family's hooks: each template waits for its composition; a `discard`, or a vertex hook where the family has
    /// none, is refused at once.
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

    /// The globe's, the ghosts', the geotags' and the trails' requests (round modhooks3) are checked as their
    /// family's: each template waits for its composition; a `discard` or a vertex hook is refused at once.
    #[test]
    fn the_presentation_families_requests_are_checked_as_theirs() {
        let _serial = serial();
        use ssx_content::shader::HookFamily;
        // a family's request of a hook file and its text
        type Make = fn(&str, Arc<str>) -> HookRequest;
        let globe = |file: &str, text: Arc<str>| {
            HookRequest::own(
                HookFamily::Globe,
                file,
                text,
                vec![(compose::entries(HookFamily::Globe)[0].0, Vec::new())],
            )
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
}
