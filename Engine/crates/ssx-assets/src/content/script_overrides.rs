use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

use ssx_content::policy::ClientMods;
use ssx_content::{Asset, BASE_NAMESPACE, ContentId, Kind, Layer};
use ssx_lua::game::Binder;
use ssx_lua::game::batch::{BatchScript, Cause, NoThread, Override, Refusal, on_script_thread};
use ssx_lua::game::graph::{Graph, run_batch_guarded};
use ssx_lua::limits::{Limit, Limits};

use super::GameContent;

#[derive(Default)]
pub struct ScriptStops(Mutex<Stops>);

#[derive(Default)]
struct Stops {
    generation: u64,
    refused: BTreeSet<(String, String)>,
    pending: BTreeSet<String>,
    stopped: BTreeSet<String>,
}

#[derive(Clone, Debug)]
pub struct ScriptRead {
    pub source: Arc<[u8]>,
    pub over: Option<Override>,
}

impl ScriptRead {
    pub fn disc(source: Arc<[u8]>) -> Self {
        ScriptRead { source, over: None }
    }

    pub fn batch_script(&self, name: &str) -> BatchScript {
        BatchScript { name: name.to_string(), source: self.source.clone(), over: self.over.clone() }
    }
}

pub fn script_id(path: &str) -> Option<ContentId> {
    let p = path.replace('\\', "/").to_ascii_lowercase();
    let p = p.strip_suffix(".lua")?;
    ContentId::new(BASE_NAMESPACE, Kind::Script, &super::path_segments(p)?).ok()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptRoot {
    Common,
    GameExplorer,
}

impl ScriptRoot {
    fn dir(self) -> &'static str {
        match self {
            ScriptRoot::Common => "data/common",
            ScriptRoot::GameExplorer => "data/xenon/gameexplorer",
        }
    }
}

pub fn disc_file(big_root: &Path, id: &ContentId) -> Option<(ScriptRoot, std::path::PathBuf)> {
    if !id.is_disc_script() {
        return None;
    }
    [ScriptRoot::Common, ScriptRoot::GameExplorer].into_iter().find_map(|root| {
        Some((root, ssx_rules::data_roots::find(big_root, &format!("{}/{}.lua", root.dir(), id.path()))?))
    })
}

pub fn export_files(big_root: &Path, id: &ContentId) -> anyhow::Result<Vec<(String, Vec<u8>)>> {
    let (_, file) = disc_file(big_root, id).ok_or_else(|| anyhow::anyhow!("{id}: the disc has no such script"))?;
    let bytes = std::fs::read(&file).map_err(|e| anyhow::anyhow!("{}: {e}", file.display()))?;
    let leaf = id.path().rsplit('/').next().unwrap_or(id.path());
    Ok(vec![(format!("{leaf}.lua"), bytes)])
}

pub fn read(big_root: &Path, root: ScriptRoot, path: &str) -> Option<ScriptRead> {
    let file = ssx_rules::data_roots::find(big_root, &format!("{}/{}", root.dir(), path.replace('\\', "/")))?;
    let disc: Arc<[u8]> = Arc::from(std::fs::read(file).ok()?);
    Some(GameContent::of(big_root).script(path, disc))
}

pub fn script_source(big_root: &Path) -> ssx_rules::intro::ScriptSource {
    let content = GameContent::of(big_root);
    Arc::new(move |path: &str, disc: Vec<u8>| content.script(path, Arc::from(disc)).source.to_vec())
}

pub fn refused(refused: &[Refusal]) {
    if refused.is_empty() {
        return;
    }
    for content in super::store::all() {
        let mine: Vec<&Refusal> = refused
            .iter()
            .filter(|r| {
                ContentId::parse(&r.id)
                    .is_ok_and(|id| content.with_registry(|reg| reg.providers(&id).any(|(m, _)| m.name == r.package)))
            })
            .collect();
        for r in mine {
            content.refuse_script(r);
        }
    }
}

pub fn run_graph(big_root: &Path, binder: Binder, root: ScriptRoot, paths: &[(&str, &str)]) -> Graph {
    let batch: Vec<BatchScript> =
        paths.iter().filter_map(|(name, path)| Some(read(big_root, root, path)?.batch_script(name))).collect();
    run_scripts(binder, &batch)
}

pub fn run_scripts(binder: Binder, scripts: &[BatchScript]) -> Graph {
    let g = run_batch_guarded(binder, scripts);
    refused(&g.refused);
    g.out
}

pub fn common_script(big_root: &Path, routed: bool, path: &str, name: &str, disc: Arc<[u8]>) -> BatchScript {
    if routed { GameContent::of(big_root).script(path, disc).batch_script(name) } else { BatchScript::disc(name, disc) }
}

pub fn runs(id: &ContentId) -> bool {
    id.kind() == Kind::Script && id.namespace() == BASE_NAMESPACE && !id.path().starts_with("fe/")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontEnd {
    Runtime,
    Library,
}

pub fn frontend(id: &ContentId) -> Option<FrontEnd> {
    if id.kind() != Kind::Script || id.namespace() != BASE_NAMESPACE {
        return None;
    }
    let path = id.path().strip_prefix("fe/lua/")?;
    use ssx_lua::game::frontend::{LIBRARIES, RUNTIME};
    if RUNTIME.contains(&path) {
        Some(FrontEnd::Runtime)
    } else if LIBRARIES.contains(&path) {
        Some(FrontEnd::Library)
    } else {
        None
    }
}

pub fn frontend_paths() -> impl Iterator<Item = String> {
    use ssx_lua::game::frontend::{LIBRARIES, RUNTIME};
    RUNTIME.iter().chain(LIBRARIES.iter()).map(|p| format!("fe/lua/{p}.lua"))
}

pub fn frontend_json(j: &serde_json::Value) -> ssx_lua::game::frontend::Json {
    use serde_json::Value as J;
    use ssx_lua::game::frontend::Json;
    match j {
        J::Null => Json::Null,
        J::Bool(b) => Json::Bool(*b),
        J::Number(n) => match n.as_i64() {
            Some(i) => Json::Num(f64::from(i as i32)),
            None => n.as_f64().map_or(Json::Null, Json::Num),
        },
        J::String(s) => Json::Str(s.clone()),
        J::Array(a) => Json::Array(a.iter().map(frontend_json).collect()),
        J::Object(m) => Json::Object(m.iter().map(|(k, v)| (k.clone(), frontend_json(v))).collect()),
    }
}

// PORT(choice): the host registers a handler for every action the chart names but `invoke` (an action the scripts
// define themselves stays theirs): the port's game takes every action, as its own interpreter hands it every one
// (`ssx_ui`'s `Nav::next_action`); the console's C++ registers a fixed set of handlers (`nav:addAction`, 0x82F9B018:
// the views' 0x82F960E0, the popups', the HUD's, the controller's `print` 0x82F9C958, …), which replace a script's own
// of the same name.
pub fn frontend_actions(chart: &serde_json::Value) -> Vec<String> {
    fn walk(j: &serde_json::Value, out: &mut BTreeSet<String>) {
        for key in ["onEnter", "onExit"] {
            names(j.get(key), out);
        }
        names(j.get("initial").and_then(|i| i.get("actions")), out);
        for t in j.get("transitions").and_then(serde_json::Value::as_array).into_iter().flatten() {
            names(t.get("actions"), out);
        }
        for c in j.get("states").and_then(serde_json::Value::as_array).into_iter().flatten() {
            walk(c, out);
        }
    }
    fn names(list: Option<&serde_json::Value>, out: &mut BTreeSet<String>) {
        for a in list.and_then(serde_json::Value::as_array).into_iter().flatten() {
            if let Some(n) = a.get(0).and_then(serde_json::Value::as_str) {
                out.insert(n.to_string());
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(chart, &mut out);
    out.remove("invoke");
    out.into_iter().collect()
}

impl GameContent {
    pub fn script(&self, path: &str, disc: Arc<[u8]>) -> ScriptRead {
        let Some(id) = script_id(path) else { return ScriptRead::disc(disc) };
        let keep_client = self.sim_policy() == ClientMods::Any;
        let found = self.with_registry(|r| {
            let (m, s) = r
                .providers(&id)
                .find(|(m, _)| m.layer != Layer::Base && (keep_client || m.layer != Layer::ClientMods))?;
            Some((m.name.to_string(), s.load(&id)))
        });
        let Some((package, loaded)) = found else { return ScriptRead::disc(disc) };
        if self.script_off(&package, &id) {
            return ScriptRead::disc(disc);
        }
        let over = Override { package: package.clone(), id: id.to_string(), disc: disc.clone() };
        match loaded {
            Ok(Asset::Bytes(b)) if b.len() <= Limits::SANDBOX.source && std::str::from_utf8(&b).is_ok() => {
                self.info(format!("script: {id} from {package} in the disc script's place"));
                ScriptRead { source: b, over: Some(over) }
            }
            Ok(Asset::Bytes(b)) if b.len() <= Limits::SANDBOX.source => {
                self.notice(format!("script: {package}'s {id} is not UTF-8 text; the disc's script runs"));
                ScriptRead::disc(disc)
            }
            Ok(Asset::Bytes(_)) => {
                self.refuse_script(&Refusal { package, id: id.to_string(), cause: Cause::Limit(Limit::Source) });
                ScriptRead::disc(disc)
            }
            Ok(_) => {
                self.notice(format!("script: {package}'s {id} is not a Lua file; the disc's script runs"));
                ScriptRead::disc(disc)
            }
            Err(e) => {
                self.notice(format!("script: {package}'s {id}: {e}; the disc's script runs"));
                ScriptRead::disc(disc)
            }
        }
    }

    fn stops<R>(&self, f: impl FnOnce(&mut Stops) -> R) -> R {
        let mut s = self.scripts.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let generation = self.generation();
        if s.generation != generation {
            *s = Stops { generation, ..Stops::default() };
        }
        f(&mut s)
    }

    pub fn script_dropped(&self, o: &Override) -> bool {
        ContentId::parse(&o.id).is_ok_and(|id| self.script_off(&o.package, &id))
    }

    fn script_off(&self, package: &str, id: &ContentId) -> bool {
        self.stops(|s| s.stopped.contains(package) || s.refused.contains(&(package.to_string(), id.to_string())))
    }

    pub fn refuse_script(&self, r: &Refusal) {
        let limit = match r.cause {
            Cause::Limit(limit) => limit,
            Cause::NoThread => {
                self.notice(format!(
                    "script: {}'s override of {} did not run: no thread for its batch could be had (the disc's \
                     script ran in that batch)",
                    r.package, r.id
                ));
                return;
            }
        };
        let new = self.stops(|s| {
            s.pending.insert(r.package.clone());
            s.refused.insert((r.package.clone(), r.id.clone()))
        });
        if new {
            self.notice(format!(
                "script: {}'s override of {} broke its {} limit and is refused (the disc's script runs); the \
                 package's other script overrides are off from the next level",
                r.package,
                r.id,
                limit.text()
            ));
        }
    }

    pub fn refuse_scripts(&self, refused: &[Refusal]) {
        for r in refused {
            self.refuse_script(r);
        }
    }

    pub fn begin_level_scripts(&self) {
        self.stops(|s| {
            let pending = std::mem::take(&mut s.pending);
            s.stopped.extend(pending);
        });
    }

    fn script_winners(&self) -> Vec<(ContentId, String, Arc<[u8]>)> {
        let keep_client = self.sim_policy() == ClientMods::Any;
        self.with_registry(|r| {
            let ids = r.list_above(Layer::Base, Kind::Script);
            ids.into_iter()
                .filter(|id| id.is_disc_script() && runs(id))
                .filter_map(|id| {
                    let (m, s) = r
                        .providers(&id)
                        .find(|(m, _)| m.layer != Layer::Base && (keep_client || m.layer != Layer::ClientMods))?;
                    match s.load(&id) {
                        Ok(Asset::Bytes(b)) => Some((id, m.layer.source_text(m.name), b)),
                        _ => None,
                    }
                })
                .collect()
        })
    }

    pub fn scripts_overridden(&self) -> bool {
        !self.script_winners().is_empty()
    }

    pub(in crate::content) fn script_rows(&self) -> Vec<ssx_content::data::SimRow> {
        self.script_winners()
            .into_iter()
            .map(|(id, layer, bytes)| ssx_content::data::SimRow {
                id: id.to_string(),
                class: "simulation".into(),
                hash: ssx_content::ContentHash(*blake3::hash(&bytes).as_bytes()),
                layer,
            })
            .collect()
    }

    pub fn stopped_script_packages(&self) -> BTreeSet<String> {
        self.stops(|s| s.stopped.clone())
    }

    fn frontend_winner(&self, id: &ContentId) -> Option<(String, Result<Asset, String>)> {
        let found = self.with_registry(|r| {
            let (m, s) = r.providers(id).find(|(m, _)| !matches!(m.layer, Layer::Base | Layer::Server))?;
            Some((m.name.to_string(), s.load(id).map_err(|e| e.to_string())))
        })?;
        (!self.script_off(&found.0, id)).then_some(found)
    }

    pub fn frontend_script(&self, path: &str, disc: Arc<[u8]>) -> ScriptRead {
        let Some(id) = script_id(path).filter(|id| frontend(id).is_some()) else { return ScriptRead::disc(disc) };
        let Some((package, loaded)) = self.frontend_winner(&id) else { return ScriptRead::disc(disc) };
        let over = Override { package: package.clone(), id: id.to_string(), disc: disc.clone() };
        match loaded {
            Ok(Asset::Bytes(b)) if b.len() <= Limits::SANDBOX.source && std::str::from_utf8(&b).is_ok() => {
                self.info(format!("script: {id} from {package} in the disc script's place (the front end)"));
                ScriptRead { source: b, over: Some(over) }
            }
            Ok(Asset::Bytes(b)) if b.len() <= Limits::SANDBOX.source => {
                self.notice(format!("script: {package}'s {id} is not UTF-8 text; the disc's script runs"));
                ScriptRead::disc(disc)
            }
            Ok(Asset::Bytes(_)) => {
                self.refuse_script(&Refusal { package, id: id.to_string(), cause: Cause::Limit(Limit::Source) });
                ScriptRead::disc(disc)
            }
            Ok(_) => {
                self.notice(format!("script: {package}'s {id} is not a Lua file; the disc's script runs"));
                ScriptRead::disc(disc)
            }
            Err(e) => {
                self.notice(format!("script: {package}'s {id}: {e}; the disc's script runs"));
                ScriptRead::disc(disc)
            }
        }
    }

    pub fn frontend_overridden(&self) -> bool {
        self.with_registry(|r| r.list_above(Layer::Base, Kind::Script))
            .into_iter()
            .any(|id| frontend(&id) == Some(FrontEnd::Runtime) && self.frontend_winner(&id).is_some())
    }

    pub fn refuse_frontend(&self, read: &[Override], why: &str) {
        let new = self.stops(|s| {
            let mut new = false;
            for o in read {
                s.pending.insert(o.package.clone());
                new |= s.refused.insert((o.package.clone(), o.id.clone()));
            }
            new
        });
        if new {
            let list: Vec<String> = read.iter().map(|o| format!("{}'s {}", o.package, o.id)).collect();
            self.notice(format!(
                "script: the front end's Lua stopped ({why}); refused: {} (the front end goes on with the port's nav; \
                 the packages' other script overrides are off from the next level)",
                list.join(", ")
            ));
        }
    }
}

pub(super) fn dev_problem(source: &ssx_content::PackageSource, id: &ContentId) -> Option<String> {
    use ssx_content::Source as _;
    let bytes = match source.load(id) {
        Ok(Asset::Bytes(b)) => b,
        Ok(_) => return Some(format!("{id}: not a Lua file")),
        Err(e) => return Some(e.to_string()),
    };
    if bytes.len() > Limits::SANDBOX.source {
        return Some(format!("{id}: {} bytes, a script override is at most {}", bytes.len(), Limits::SANDBOX.source));
    }
    if std::str::from_utf8(&bytes).is_err() {
        return Some(format!("{id}: a script override must be UTF-8 text"));
    }
    let name = format!("@{}.lua", id.path());
    match on_script_thread(|| ssx_lua::Lua::new().load(&bytes, &name).err().map(|e| e.message())) {
        Ok(error) => error.map(|e| format!("{id}: it does not compile: {e}")),
        Err(NoThread) => Some(format!("{id}: no thread to compile it could be had")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_ids_follow_the_disc_catalogue() {
        let id = |r: &str| script_id(r).map(|i| i.to_string());
        assert_eq!(id("scripts/stats\\Awards.lua").as_deref(), Some("ssx:script/scripts/stats/awards"));
        assert_eq!(id("scripts/x.luac"), None);
        assert_eq!(id("scripts/../x.lua"), None);
        assert!(!runs(&script_id("fe/lua/frontend.lua").expect("id")));
        assert!(runs(&script_id("scripts/default_track_objectives.lua").expect("id")));
    }

    #[test]
    fn a_refused_override_is_the_discs_and_its_package_stops_at_the_next_level() {
        let root = std::env::temp_dir().join(format!("ssx-script-overrides-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (big, pkg) = (root.join("big"), root.join("pkg"));
        std::fs::create_dir_all(&big).expect("big");
        std::fs::create_dir_all(&pkg).expect("pkg");
        let manifest = "[resource]\nname = \"luapack\"\nversion = \"1.0.0\"\napi = 1\n\n[override]\n\
                        \"ssx:script/scripts/a\" = \"a.lua\"\n\"ssx:script/scripts/b\" = \"b.lua\"\n";
        std::fs::write(pkg.join("resource.toml"), manifest).expect("manifest");
        std::fs::write(pkg.join("a.lua"), "x = 'pack a'").expect("a");
        std::fs::write(pkg.join("b.lua"), "x = 'pack b'").expect("b");
        let content = GameContent::of(&big);
        content.mount_folder(&pkg, &[]).expect("mounts");
        let disc: Arc<[u8]> = Arc::from(&b"x = 'disc'"[..]);
        let a = content.script("scripts/a.lua", disc.clone());
        assert_eq!(&*a.source, b"x = 'pack a'");
        let over = a.over.expect("an override");
        assert_eq!((over.id.as_str(), &*over.disc), ("ssx:script/scripts/a", &b"x = 'disc'"[..]));
        assert!(content.scripts_overridden());
        assert_eq!(content.script_rows().len(), 2);
        refused(&[Refusal { package: over.package.clone(), id: over.id.clone(), cause: Cause::NoThread }]);
        assert!(!content.script_dropped(&over));
        content.begin_level_scripts();
        assert!(content.stopped_script_packages().is_empty());
        let said = format!("{} did not run: no thread", over.id);
        assert!(content.take_notices().iter().any(|n| n.text.contains(&said)));
        let call_work = Cause::Limit(Limit::CallWork);
        refused(&[Refusal { package: over.package.clone(), id: over.id.clone(), cause: call_work }]);
        assert_eq!(content.script("scripts/a.lua", disc.clone()).over, None);
        assert!(content.script_dropped(&over));
        let b = content.script("scripts/b.lua", disc.clone());
        assert_eq!(&*b.source, b"x = 'pack b'");
        assert!(!content.script_dropped(b.over.as_ref().expect("b's override")));
        content.begin_level_scripts();
        assert_eq!(&*content.script("scripts/b.lua", disc.clone()).source, b"x = 'disc'");
        assert_eq!(content.stopped_script_packages().into_iter().collect::<Vec<_>>(), [over.package]);
        assert_eq!(content.script("scripts/c.lua", disc.clone()).over, None);
        assert_eq!(content.script("scripts/C D.lua", disc).over, None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
