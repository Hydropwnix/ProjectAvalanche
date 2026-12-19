use std::collections::{BTreeMap, HashMap};

use anyhow::{Context, Result};
use serde_json::Value as Json;

use crate::fs::FileSource;

#[derive(Clone, Debug, Default)]
pub struct ViewModel {
    pub name: String,
    pub view: String,
    pub providers: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct DataDefinition {
    pub actions: Vec<(String, String)>,
    pub data: Vec<(String, String, String)>,
    pub bindings: Vec<(String, String)>,
    pub data_actions: Vec<(String, String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subscriber {
    pub path: String,
    pub name: String,
    pub dp: String,
    pub provider: String,
    pub served: bool,
    pub worded: bool,
}

#[derive(Clone, Debug, Default)]
pub struct DataStore {
    pub view_models: BTreeMap<String, ViewModel>,
    pub definitions: BTreeMap<String, DataDefinition>,
    pub active: Vec<String>,
    pub loaded_view_models: Vec<String>,
    pub subscribers: Vec<Subscriber>,
    pub lenient: Vec<String>,
    pub unresolved: BTreeMap<String, u32>,
}

const VM_DIR: &str = "data/common/fe/viewmodels/";

impl DataStore {
    pub fn load(files: &dyn FileSource, vm_paths: &[String], dd_paths: &[String]) -> Result<Self> {
        let mut s = DataStore::default();
        for p in vm_paths {
            let j = s.read_json(files, p)?;
            let name = p.rsplit('/').next().unwrap_or(p).trim_end_matches(".vm").to_string();
            s.view_models.insert(name.clone(), view_model(&name, &j));
        }
        for p in dd_paths {
            let j = s.read_json(files, p)?;
            let name = p.rsplit('/').next().unwrap_or(p).trim_end_matches(".dd").to_string();
            s.definitions.insert(name, definition(&j));
        }
        Ok(s)
    }

    pub fn add_view_model(&mut self, name: &str, text: &str) -> Result<()> {
        if self.view_models.contains_key(name) {
            anyhow::bail!("the view model {name} exists on the disc");
        }
        let j: Json = serde_json::from_str(text).with_context(|| format!("parsing {name}.vm"))?;
        self.view_models.insert(name.to_string(), view_model(name, &j));
        Ok(())
    }

    pub fn add_definition(&mut self, name: &str, text: &str) -> Result<()> {
        if self.definitions.contains_key(name) {
            anyhow::bail!("the data definition {name} exists on the disc");
        }
        let j: Json = serde_json::from_str(text).with_context(|| format!("parsing {name}.dd"))?;
        self.definitions.insert(name.to_string(), definition(&j));
        Ok(())
    }

    pub fn extend_view_model(&mut self, view_model: &str, provider: &str) -> Result<()> {
        if !self.definitions.contains_key(provider) {
            anyhow::bail!("the provider {provider} has no data definition");
        }
        let vm = self.view_models.get_mut(view_model).with_context(|| format!("no view model {view_model}"))?;
        if vm.providers.iter().any(|p| p == provider) {
            anyhow::bail!("the view model {view_model} names {provider} already");
        }
        vm.providers.push(provider.to_string());
        Ok(())
    }

    pub fn load_files(files: &dyn FileSource) -> Result<Self> {
        let vms = files.list(VM_DIR, "vm");
        let dds = files.list(&format!("{VM_DIR}datadefinitions/"), "dd");
        Self::load(files, &vms, &dds)
    }

    fn read_json(&mut self, files: &dyn FileSource, path: &str) -> Result<Json> {
        let data = files.read(path).with_context(|| format!("{path} not found"))?;
        let (j, stopped) = read_disc(path, &data)?;
        if let Some(why) = stopped {
            self.lenient.push(format!("{path}: {why}"));
        }
        Ok(j)
    }

    pub fn put_view_model(&mut self, name: &str, vm: &ssx_content::ui::flow::files::ViewModel) {
        let v = ViewModel { name: name.to_string(), view: vm.view.clone(), providers: vm.providers.clone() };
        self.view_models.insert(name.to_string(), v);
    }

    pub fn put_definition(&mut self, provider: &str, d: &ssx_content::ui::flow::files::Definition) {
        let def = DataDefinition {
            actions: d.actions.iter().map(|a| (a.view.clone(), a.action.clone())).collect(),
            data: d.data.iter().map(|x| (x.view.clone(), x.dp.clone(), x.kind.clone())).collect(),
            bindings: d.bindings.clone(),
            data_actions: d
                .data
                .iter()
                .flat_map(|x| x.actions.iter().map(|a| (x.view.clone(), a.view.clone(), a.action.clone())))
                .collect(),
        };
        self.definitions.insert(provider.to_string(), def);
    }

    pub fn constructs(&self, view_model: &str) -> Vec<String> {
        if self.loaded_view_models.iter().any(|v| v == view_model) {
            return Vec::new();
        }
        let Some(vm) = self.view_models.get(view_model) else { return Vec::new() };
        vm.providers.iter().filter(|p| !self.active.contains(p)).cloned().collect()
    }

    pub fn activate(&mut self, view_model: &str) -> Option<&ViewModel> {
        let vm = self.view_models.get(view_model)?;
        if !self.loaded_view_models.iter().any(|v| v == view_model) {
            self.loaded_view_models.push(view_model.to_string());
            for p in &vm.providers {
                if !self.active.contains(p) {
                    self.active.push(p.clone());
                }
            }
        }
        self.view_models.get(view_model)
    }

    pub fn deactivate(&mut self, view_model: &str) {
        self.loaded_view_models.retain(|v| v != view_model);
        let still: Vec<String> = self
            .loaded_view_models
            .iter()
            .filter_map(|v| self.view_models.get(v))
            .flat_map(|vm| vm.providers.iter().cloned())
            .collect();
        self.active.retain(|p| still.contains(p));
    }

    pub fn binding(&mut self, name: &str) -> Option<String> {
        let found = self
            .active
            .iter()
            .find_map(|p| self.definitions.get(p)?.bindings.iter().find(|(v, _)| v == name).map(|(_, b)| b.clone()));
        if found.is_none() {
            *self.unresolved.entry(format!("binding {name}")).or_default() += 1;
        }
        found
    }

    pub fn binding_any(&self, name: &str) -> Option<String> {
        self.definitions.values().find_map(|d| d.bindings.iter().find(|(v, _)| v == name).map(|(_, b)| b.clone()))
    }

    pub fn subscribe(&mut self, path: &str, name: &str) -> bool {
        let found = self
            .active
            .iter()
            .find_map(|p| {
                let d = self.definitions.get(p)?;
                d.data.iter().find(|(v, _, _)| v == name).map(|(_, dp, _)| (p.clone(), dp.clone()))
            })
            .or_else(|| (name == super::fe::popup::DP_POPUP).then(|| ("popup".to_string(), name.to_string())));
        match found {
            Some((provider, dp)) => {
                if !self.subscribers.iter().any(|s| s.path == path && s.name == name) {
                    self.subscribers.push(Subscriber {
                        path: path.to_string(),
                        name: name.to_string(),
                        dp,
                        provider,
                        served: false,
                        worded: false,
                    });
                }
                true
            }
            None => {
                *self.unresolved.entry(format!("data {name}")).or_default() += 1;
                false
            }
        }
    }

    pub fn unsubscribe(&mut self, path: &str, name: &str) {
        self.subscribers.retain(|s| !(s.path == path && s.name == name));
    }

    pub fn action(&self, name: &str) -> Option<&str> {
        self.active
            .iter()
            .find_map(|p| self.definitions.get(p)?.actions.iter().find(|(v, _)| v == name).map(|(_, a)| a.as_str()))
    }

    pub fn data_action(&self, data: &str, action: &str) -> Option<(String, String, String)> {
        self.active.iter().find_map(|p| {
            let d = self.definitions.get(p)?;
            let act = d.data_actions.iter().find(|(v, a, _)| v == data && a == action).map(|(_, _, n)| n)?;
            let dp = d.data.iter().find(|(v, _, _)| v == data).map(|(_, dp, _)| dp.clone())?;
            Some((p.clone(), dp, act.clone()))
        })
    }

    pub fn action_provider(&self, name: &str) -> Option<(String, String)> {
        self.active.iter().find_map(|p| {
            let d = self.definitions.get(p)?;
            d.actions.iter().find(|(v, _)| v == name).map(|(_, a)| (p.clone(), a.clone()))
        })
    }

    pub fn active_bindings(&self) -> HashMap<String, String> {
        let mut out = HashMap::new();
        for p in &self.active {
            if let Some(d) = self.definitions.get(p) {
                for (v, b) in &d.bindings {
                    out.entry(v.clone()).or_insert_with(|| b.clone());
                }
            }
        }
        out
    }
}

fn view_model(name: &str, j: &Json) -> ViewModel {
    let view = j.get("view").and_then(Json::as_str).unwrap_or_default().to_string();
    let providers = j
        .get("dataproviders")
        .and_then(Json::as_array)
        .map(|a| a.iter().filter_map(Json::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    ViewModel { name: name.to_string(), view, providers }
}

fn definition(j: &Json) -> DataDefinition {
    let list = |k: &str| j.get(k).and_then(Json::as_array).cloned().unwrap_or_default();
    let field = |o: &Json, k: &str| o.get(k).and_then(Json::as_str).unwrap_or_default().to_string();
    DataDefinition {
        actions: list("actions").iter().map(|o| (field(o, "viewname"), field(o, "actionname"))).collect(),
        data: list("data").iter().map(|o| (field(o, "viewname"), field(o, "dpname"), field(o, "type"))).collect(),
        bindings: list("databindings").iter().map(|o| (field(o, "viewname"), field(o, "bindingname"))).collect(),
        data_actions: list("data")
            .iter()
            .flat_map(|d| {
                let data = field(d, "viewname");
                d.get("actions")
                    .and_then(Json::as_array)
                    .into_iter()
                    .flatten()
                    .map(move |a| (data.clone(), field(a, "viewname"), field(a, "actionname")))
                    .collect::<Vec<_>>()
            })
            .collect(),
    }
}

pub(crate) fn read_disc(path: &str, bytes: &[u8]) -> Result<(Json, Option<String>)> {
    use ssx_content::ui::flow::{caps, json};
    let lim = match path.rsplit_once('.').map(|(_, e)| e) {
        Some("pop") => &caps::POPUP,
        Some("vm") => &caps::VIEW_MODEL,
        Some("dd") => &caps::DEFINITION,
        _ => &caps::NAV,
    };
    let p = json::read(bytes, lim, json::Read::Disc).map_err(|e| anyhow::anyhow!("parsing {path}: {e}"))?;
    Ok((p.root, p.stopped))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_provider_extends_a_disc_view_model_once() {
        let mut s = DataStore::default();
        s.view_models.insert(
            "mainmenu".into(),
            view_model(
                "mainmenu",
                &serde_json::json!({"view": "mainmenu",
            "dataproviders": ["menuhub"]}),
            ),
        );
        assert!(s.extend_view_model("mainmenu", "avamainmenu").is_err(), "a provider without a definition");
        s.add_definition("avamainmenu", r#"{"actions": [{"viewname": "A_X", "actionname": "A_X"}], "data": []}"#)
            .unwrap();
        assert!(s.add_definition("avamainmenu", "{}").is_err(), "a definition's name is taken once");
        assert!(s.extend_view_model("nomenu", "avamainmenu").is_err());
        s.extend_view_model("mainmenu", "avamainmenu").unwrap();
        assert!(s.extend_view_model("mainmenu", "avamainmenu").is_err());
        assert!(s.extend_view_model("mainmenu", "menuhub").is_err());
        assert_eq!(
            s.activate("mainmenu").map(|v| v.providers.clone()),
            Some(vec!["menuhub".into(), "avamainmenu".into()])
        );
        assert_eq!(s.action_provider("A_X"), Some(("avamainmenu".into(), "A_X".into())));
    }

    #[test]
    fn a_provider_is_constructed_once_while_a_loaded_view_model_names_it() {
        let mut s = DataStore::default();
        for (name, providers) in [("hint", &["hint"][..]), ("equipment", &["equipment", "hint"][..])] {
            let j = serde_json::json!({"view": name, "dataproviders": providers});
            s.view_models.insert(name.into(), view_model(name, &j));
        }
        assert_eq!(s.constructs("equipment"), ["equipment", "hint"]);
        s.activate("equipment");
        assert!(s.constructs("hint").is_empty(), "the equipment's hint provider is the hint's");
        s.activate("hint");
        assert!(s.constructs("hint").is_empty(), "a loaded view model");
        s.deactivate("equipment");
        assert_eq!(s.active, ["hint"]);
        assert_eq!(s.constructs("equipment"), ["equipment"]);
        s.deactivate("hint");
        assert_eq!(s.constructs("hint"), ["hint"]);
        s.activate("hint");
        assert_eq!(s.constructs("equipment"), ["equipment"]);
    }

    #[test]
    fn a_comma_after_the_last_datum_keeps_the_data() {
        let (j, stopped) =
            read_disc("b.dd", br#"{"actions": [], "data": [{"viewname": "x"}, {"viewname": "y", "dpname": "z"}, ]}"#)
                .unwrap();
        assert!(stopped.is_some());
        assert_eq!(definition(&j).data.len(), 2);
        assert!(read_disc("b.dd", b"nothing").is_err());
    }
}
