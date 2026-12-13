use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use ssx_content::policy::ClientMods;
use ssx_lua::game::Binder;
use ssx_lua::game::controllers::{StateSets, Track};

use super::super::script_overrides::{self, ScriptRoot};
use super::super::store::GameContent;

const FOG_CALL: &str = "DO_SurviveUntilYouDieFog";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Roles {
    Switched(BTreeSet<u32>),
    Every(String),
}

impl Roles {
    pub fn holds(&self, key: u32, night: bool) -> bool {
        night
            || match self {
                Roles::Switched(keys) => keys.contains(&key),
                Roles::Every(_) => true,
            }
    }
}

pub fn night(record: &toml::Table) -> bool {
    match record.get("isNightCondition") {
        Some(toml::Value::Float(f)) => *f > 0.0,
        Some(toml::Value::Integer(i)) => *i > 0,
        _ => false,
    }
}

#[derive(Default)]
pub struct RoleCache(Mutex<Option<(u64, ClientMods, Arc<Roles>)>>);

impl GameContent {
    pub fn role_presets(&self) -> Arc<Roles> {
        let key = (self.generation(), self.sim_policy());
        let cache = &self.view.roles.0;
        if let Some((g, p, r)) = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            && (*g, *p) == key
        {
            return r.clone();
        }
        let roles = match switched_presets(self) {
            Ok(keys) => Roles::Switched(keys),
            Err(why) => {
                self.notice(format!(
                    "content: the presets the scripts switch the lighting to cannot be read ({why}); every lighting \
                     preset's view fields count as view content"
                ));
                Roles::Every(why)
            }
        };
        let roles = Arc::new(roles);
        *cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((key.0, key.1, roles.clone()));
        roles
    }
}

fn switched_presets(content: &GameContent) -> Result<BTreeSet<u32>, String> {
    let big = content.big_root();
    let mut keys = BTreeSet::new();
    let controllers =
        super::super::files::members(big, "data/xenon/gameexplorer", "lua").map_err(|e| format!("{e:#}"))?;
    if controllers.is_empty() {
        return Err("the disc has no controller scripts".into());
    }
    for stem in controllers.keys() {
        let path = format!("{stem}.lua");
        let read = script_overrides::read(big, ScriptRoot::GameExplorer, &path)
            .ok_or_else(|| format!("the controller script {path} cannot be read"))?;
        let graph = run_alone(Binder::StateSets, read.batch_script(&path), &path)?;
        keys.extend(lighting_conditions(&graph));
    }
    for name in event_scripts(big)? {
        let rel = name.replace('\\', "/");
        let read = script_overrides::read(big, ScriptRoot::Common, &format!("scripts/{rel}"))
            .ok_or_else(|| format!("the event script {rel} cannot be read"))?;
        let graph = run_alone(Binder::Objectives, read.batch_script(&name), &rel)?;
        keys.extend(fog_presets(&graph).map_err(|e| format!("{rel}: {e}"))?);
    }
    Ok(keys)
}

pub fn lighting_conditions(graph: &ssx_lua::game::graph::Graph) -> Vec<u32> {
    let sets = StateSets::from_graph(graph);
    sets.kinds
        .iter()
        .filter_map(|t| match t {
            Track::GlobalLighting { condition, .. } => Some(condition.hash),
            _ => None,
        })
        .collect()
}

pub fn fog_presets(graph: &ssx_lua::game::graph::Graph) -> Result<Vec<u32>, String> {
    let mut out = Vec::new();
    for call in graph.calls.iter().filter(|c| c.name() == FOG_CALL) {
        for i in [1, 2] {
            let preset = call.arg(i).str().ok_or_else(|| format!("{FOG_CALL} names no preset"))?;
            out.push(ssx_formats::attrib::fnv1(preset.as_bytes()));
        }
    }
    Ok(out)
}

pub(super) fn run_alone(
    binder: Binder,
    script: ssx_lua::game::batch::BatchScript,
    shown: &str,
) -> Result<ssx_lua::game::graph::Graph, String> {
    let graph = ssx_lua::game::graph::run_batch_guarded(binder, &[script]).out;
    match graph.scripts.first() {
        Some((_, None)) => Ok(graph),
        Some((_, Some(e))) => Err(format!("{shown}: {e}")),
        None => Err(format!("{shown}: did not run")),
    }
}

fn event_scripts(big: &std::path::Path) -> Result<BTreeSet<String>, String> {
    let (cols, decoded, index) = super::super::data::events::read_attribdb(big).map_err(|e| format!("{e:#}"))?;
    let records = ssx_rules::events::ui_drop_records(&cols, &decoded, &index).map_err(|e| format!("{e:#}"))?;
    Ok(records.into_iter().flat_map(|r| r.scripts).collect())
}
