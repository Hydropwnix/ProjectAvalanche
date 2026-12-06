use serde_json::{Map, Value as Json};

use super::caps;

pub(super) fn members<'a>(j: &'a Json, what: &str, allowed: &[&str]) -> Result<&'a Map<String, Json>, String> {
    let m = j.as_object().ok_or_else(|| format!("{what}: not an object"))?;
    if let Some(k) = m.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(format!("{what}: an unknown member `{k}` (it has {})", allowed.join(", ")));
    }
    Ok(m)
}

pub(super) fn string<'a>(m: &'a Map<String, Json>, key: &str, what: &str) -> Result<&'a str, String> {
    m.get(key).and_then(Json::as_str).ok_or_else(|| format!("{what}: `{key}` must be a string"))
}

pub(super) fn name<'a>(m: &'a Map<String, Json>, key: &str, what: &str) -> Result<&'a str, String> {
    let s = string(m, key, what)?;
    if !super::is_name(s) {
        return Err(format!(
            "{what}: `{key}` {s:?} is not a name (letters, digits and `_`, or `<package>:` and those)"
        ));
    }
    Ok(s)
}

pub(super) fn list<'a>(m: &'a Map<String, Json>, key: &str, what: &str, max: usize) -> Result<&'a [Json], String> {
    match m.get(key) {
        None => Ok(&[]),
        Some(Json::Array(a)) if a.len() <= max => Ok(a),
        Some(Json::Array(a)) => Err(format!("{what}: {} entries in `{key}` (at most {max})", a.len())),
        Some(_) => Err(format!("{what}: `{key}` must be an array")),
    }
}

fn flag(m: &Map<String, Json>, key: &str, what: &str) -> Result<bool, String> {
    match m.get(key) {
        None => Ok(false),
        Some(Json::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("{what}: `{key}` must be true or false")),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Popup {
    pub title: String,
    pub body: Option<String>,
    pub use_override: bool,
    pub custom: bool,
    pub show_objective: bool,
    pub default_button: u64,
    pub buttons: Vec<(String, String)>,
}

pub fn popup(j: &Json) -> Result<Popup, String> {
    let what = "the popup";
    let allowed = ["title", "body", "useoverride", "custom", "showobjective", "defaultButton", "buttons"];
    let m = members(j, what, &allowed)?;
    let title = string(m, "title", what)?.to_string();
    let body = m.contains_key("body").then(|| string(m, "body", what)).transpose()?.map(str::to_string);
    let use_override = flag(m, "useoverride", what)?;
    let custom = flag(m, "custom", what)?;
    let show_objective = flag(m, "showobjective", what)?;
    let mut buttons = Vec::new();
    for (i, b) in list(m, "buttons", what, caps::BUTTONS)?.iter().enumerate() {
        let w = format!("the popup's button {}", i + 1);
        let bm = members(b, &w, &["label", "event"])?;
        buttons.push((string(bm, "label", &w)?.to_string(), name(bm, "event", &w)?.to_string()));
    }
    let default_button = match m.get("defaultButton") {
        None => 0,
        Some(d) => d.as_u64().filter(|&d| d < buttons.len().max(1) as u64).ok_or_else(|| {
            format!("{what}: `defaultButton` must be a button's index (0 … {})", buttons.len().max(1) - 1)
        })?,
    };
    Ok(Popup { title, body, use_override, custom, show_objective, default_button, buttons })
}

#[derive(Clone, Debug, PartialEq)]
pub struct ViewModel {
    pub view: String,
    pub providers: Vec<String>,
}

pub fn view_model(j: &Json) -> Result<ViewModel, String> {
    let what = "the view model";
    let m = members(j, what, &["view", "dataproviders"])?;
    let view = name(m, "view", what)?.to_string();
    let mut providers = Vec::new();
    for p in list(m, "dataproviders", what, caps::PROVIDERS)? {
        let p = p.as_str().filter(|p| super::is_name(p)).ok_or_else(|| format!("{what}: a provider is not a name"))?;
        if providers.iter().any(|q| q == p) {
            return Err(format!("{what}: the provider {p} twice"));
        }
        providers.push(p.to_string());
    }
    Ok(ViewModel { view, providers })
}

#[derive(Clone, Debug, PartialEq)]
pub struct DefAction {
    pub view: String,
    pub action: String,
    pub argument: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Datum {
    pub view: String,
    pub kind: String,
    pub dp: String,
    pub deps: Vec<String>,
    pub actions: Vec<DefAction>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Definition {
    pub actions: Vec<DefAction>,
    pub data: Vec<Datum>,
    pub bindings: Vec<(String, String)>,
}

pub const ARGUMENT_TYPES: [&str; 5] = ["array", "bool", "float", "int", "object"];
pub const DATA_TYPES: [&str; 6] = ["array", "bool", "int", "number", "object", "string"];

fn def_actions(items: &[Json], what: &str) -> Result<Vec<DefAction>, String> {
    let mut out: Vec<DefAction> = Vec::new();
    for (i, a) in items.iter().enumerate() {
        let w = format!("{what} {}", i + 1);
        let m = members(a, &w, &["viewname", "actionname", "argumenttype"])?;
        let view = name(m, "viewname", &w)?.to_string();
        if out.iter().any(|o| o.view == view) {
            return Err(format!("{w}: the name {view} twice"));
        }
        let argument = match m.get("argumenttype") {
            None => None,
            Some(_) => {
                let t = string(m, "argumenttype", &w)?;
                if !ARGUMENT_TYPES.contains(&t) {
                    return Err(format!("{w}: `argumenttype` {t:?} is not one of {}", ARGUMENT_TYPES.join(", ")));
                }
                Some(t.to_string())
            }
        };
        out.push(DefAction { view, action: name(m, "actionname", &w)?.to_string(), argument });
    }
    Ok(out)
}

pub fn definition(j: &Json) -> Result<Definition, String> {
    let what = "the data definition";
    let m = members(j, what, &["actions", "data", "databindings"])?;
    let actions = def_actions(list(m, "actions", what, caps::DEF_ACTIONS)?, "the action")?;
    let mut data: Vec<Datum> = Vec::new();
    for (i, d) in list(m, "data", what, caps::DEF_DATA)?.iter().enumerate() {
        let w = format!("the datum {}", i + 1);
        let dm = members(d, &w, &["viewname", "type", "dpname", "deps", "actions"])?;
        let view = name(dm, "viewname", &w)?.to_string();
        if data.iter().any(|o| o.view == view) {
            return Err(format!("{w}: the name {view} twice"));
        }
        let kind = string(dm, "type", &w)?;
        if !DATA_TYPES.contains(&kind) {
            return Err(format!("{w}: `type` {kind:?} is not one of {}", DATA_TYPES.join(", ")));
        }
        let mut deps = Vec::new();
        for dep in list(dm, "deps", &w, caps::DEPS)? {
            deps.push(dep.as_str().filter(|d| super::is_name(d)).ok_or(format!("{w}: a dep is not a name"))?.into());
        }
        let actions = def_actions(list(dm, "actions", &w, caps::DATUM_ACTIONS)?, &format!("{w}'s action"))?;
        data.push(Datum { view, kind: kind.to_string(), dp: name(dm, "dpname", &w)?.to_string(), deps, actions });
    }
    let mut bindings: Vec<(String, String)> = Vec::new();
    for (i, b) in list(m, "databindings", what, caps::DEF_BINDINGS)?.iter().enumerate() {
        let w = format!("the binding {}", i + 1);
        let bm = members(b, &w, &["viewname", "bindingname"])?;
        let view = name(bm, "viewname", &w)?.to_string();
        let binding = name(bm, "bindingname", &w)?.to_string();
        if let Some((_, other)) = bindings.iter().find(|(v, b)| *v == view && *b != binding) {
            return Err(format!("{w}: the name {view} bound to {other} and to {binding}"));
        }
        bindings.push((view, binding));
    }
    Ok(Definition { actions, data, bindings })
}
