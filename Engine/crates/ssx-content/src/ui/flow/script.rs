use super::files::{self, Definition};
use super::{Flow, caps as flow_caps, json, owner};
use crate::id::{BASE_NAMESPACE, ContentId, PORT_NAMESPACE};

pub mod caps {
    // PORT(choice): a package serves at most 16 providers (own data definitions); a value it publishes is at most 64 KiB
    // as `NetValue` encodes it, nested 16 deep, 4 096 table entries (the movie bridge's caps, `avm1::bridge::caps`); it
    // holds 1 MiB of values in all; it publishes and raises 64 times a frame; 64 actions are handed to it a frame (each
    // an outermost call under the frame bound), 256 wait in the host and 1 024 in all in the game, past which an action
    // is dropped and counted; a provider's bare name is at most 64 bytes. The console's providers are the game's C++,
    // with no caps.
    pub const PROVIDERS: usize = 16;
    pub const VALUE_BYTES: usize = 64 << 10;
    pub const DEPTH: usize = 16;
    pub const ENTRIES: usize = 4096;
    pub const HELD_BYTES: usize = 1 << 20;
    pub const CALLS_PER_FRAME: u32 = 64;
    pub const EVENTS_PER_FRAME: usize = 64;
    pub const HOST_WAITING: usize = 256;
    pub const GAME_WAITING: usize = 1024;
    pub const NAME: usize = 64;
}

pub fn bare_name(id: &ContentId) -> Option<&str> {
    let ns = id.namespace();
    if Flow::of(id) != Some(Flow::Definition) || ns == BASE_NAMESPACE || ns == PORT_NAMESPACE {
        return None;
    }
    id.path().strip_prefix("viewmodels/datadefinitions/")
}

pub fn is_bare(name: &str) -> bool {
    !name.is_empty() && name.len() <= caps::NAME && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub fn definition_id(package: &str, name: &str) -> Option<ContentId> {
    ContentId::parse(&format!("{package}:ui/viewmodels/datadefinitions/{name}")).ok()
}

pub fn check(d: &Definition, ns: &str) -> Result<(), String> {
    let own = |name: &str, what: &str| -> Result<(), String> {
        match owner(name) {
            Some(o) if o == ns => Ok(()),
            Some(o) => Err(format!("{what} {name} is the package {o}'s")),
            None => Err(format!("{what} {name}: a package's provider names its movies' names `{ns}:<name>`")),
        }
    };
    for a in &d.actions {
        own(&a.view, "the action's viewname")?;
        own(&a.action, "the actionname")?;
    }
    for x in &d.data {
        own(&x.view, "the datum's viewname")?;
        if owner(&x.dp).is_some_and(|o| o != ns) {
            return Err(format!("the datum {}: its dpname {} is another package's", x.view, x.dp));
        }
        for dep in &x.deps {
            if !d.data.iter().any(|y| y.dp == *dep) {
                return Err(format!("the datum {}: it depends on {dep}, no data object of the provider", x.view));
            }
        }
        for a in &x.actions {
            own(&a.view, &format!("the datum {}'s action viewname", x.view))?;
            own(&a.action, &format!("the datum {}'s actionname", x.view))?;
        }
    }
    if let Some((v, _)) = d.bindings.first() {
        return Err(format!(
            "the binding {v}: a binding is one of the game's components; a package's provider serves data and actions"
        ));
    }
    Ok(())
}

pub fn read(id: &ContentId, bytes: &[u8], source: &str) -> Result<(String, Definition), String> {
    let name = bare_name(id).ok_or("not a package's own data definition")?;
    if id.namespace() != source {
        return Err(format!(
            "a package's provider is its own: {source} cannot replace the data definition of {}'s",
            id.namespace()
        ));
    }
    if !is_bare(name) {
        return Err(format!("{name:?}: a provider's name is [A-Za-z0-9_], at most {} bytes", caps::NAME));
    }
    let root = json::read(bytes, &flow_caps::DEFINITION, json::Read::Strict)?.root;
    let d = files::definition(&root)?;
    check(&d, source)?;
    Ok((format!("{source}:{name}"), d))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Top {
    Nil,
    Bool,
    Number(f64),
    String,
    List(usize),
    Map,
}

pub fn accepts(kind: &str, top: Top) -> Result<(), String> {
    let ok = match (kind, top) {
        ("bool", Top::Bool) | ("string", Top::String) | ("array", Top::List(_)) => true,
        ("object", Top::Map | Top::List(0)) => true,
        ("number", Top::Number(n)) => n.is_finite(),
        ("int", Top::Number(n)) => n.fract() == 0.0 && (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&n),
        _ => false,
    };
    if ok {
        return Ok(());
    }
    let got = match top {
        Top::Nil => "nil".to_string(),
        Top::Bool => "a boolean".into(),
        Top::Number(n) if !n.is_finite() => "a number that is not finite".into(),
        Top::Number(n) if kind == "int" => format!("{n} (not a whole number within 32 bits)"),
        Top::Number(_) => "a number".into(),
        Top::String => "a string".into(),
        Top::List(_) => "a list".into(),
        Top::Map => "a table keyed by strings".into(),
    };
    Err(format!("a data object of type {kind} does not take {got}"))
}
