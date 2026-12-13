use std::collections::{BTreeMap, BTreeSet, VecDeque};

use ssx_content::ui::flow::owner;
use ssx_content::ui::flow::script::{Top, accepts, caps};

use super::GameUi;
use super::store::DataStore;
use crate::avm1::Ctx;
use crate::avm1::bridge::{self, BridgeValue};
use crate::avm1::value::Value;

#[derive(Clone, Debug, PartialEq)]
pub enum ScriptEvent {
    Activate { provider: String, view_model: String },
    Deactivate { provider: String, view_model: String },
    Action { provider: String, action: String, value: BridgeValue, datum: Option<String> },
}

impl ScriptEvent {
    pub fn provider(&self) -> &str {
        match self {
            ScriptEvent::Activate { provider, .. }
            | ScriptEvent::Deactivate { provider, .. }
            | ScriptEvent::Action { provider, .. } => provider,
        }
    }
}

#[derive(Debug, Default)]
pub struct ScriptProviders {
    registered: BTreeMap<String, String>,
    values: BTreeMap<(String, String), BridgeValue>,
    changed: BTreeSet<(String, String)>,
    events: VecDeque<ScriptEvent>,
    pub dropped: u64,
    told: BTreeMap<String, u32>,
    told_lines: BTreeSet<String>,
}

// PORT(choice): the log tells a package's first 64 distinct refusals of its providers (an action of a provider its
// script does not serve, a data object it cannot show), then once that more are counted only, so a package refused each
// frame cannot fill the log; the console's providers are the game's own.
const TOLD: u32 = 64;

pub fn is_scripted(provider: &str) -> bool {
    owner(provider).is_some()
}

fn top(v: &BridgeValue) -> Top {
    match v {
        BridgeValue::Nil => Top::Nil,
        BridgeValue::Bool(_) => Top::Bool,
        BridgeValue::Number(n) => Top::Number(*n),
        BridgeValue::String(_) => Top::String,
        BridgeValue::List(l) => Top::List(l.len()),
        BridgeValue::Map(_) => Top::Map,
    }
}

impl ScriptProviders {
    fn held(&self, package: &str) -> usize {
        let theirs = |p: &str| self.registered.get(p).is_some_and(|q| q == package);
        self.values.iter().filter(|((p, _), _)| theirs(p)).map(|(_, v)| v.size()).sum()
    }

    fn forget(&mut self, provider: &str) {
        self.registered.remove(provider);
        self.values.retain(|(p, _), _| p != provider);
        self.changed.retain(|(p, _)| p != provider);
        self.events.retain(|e| e.provider() != provider);
    }

    pub fn register(&mut self, provider: &str, package: &str) -> Result<(), String> {
        if owner(provider) != Some(package) {
            return Err(format!("{provider} is not a provider of {package}'s"));
        }
        self.registered.insert(provider.to_string(), package.to_string());
        Ok(())
    }

    pub fn publish(&mut self, store: &DataStore, provider: &str, dp: &str, value: BridgeValue) -> Result<(), String> {
        let package = self.registered.get(provider).ok_or("the provider is not registered")?;
        let def = store.definitions.get(provider).ok_or("the front end took no data definition of it")?;
        let kind = def.data.iter().find(|(_, d, _)| d == dp).map(|(_, _, k)| k.as_str());
        let kind = kind.ok_or_else(|| format!("its data definition has no data object {dp}"))?;
        accepts(kind, top(&value))?;
        value.check()?;
        let size = value.size();
        if size > caps::VALUE_BYTES {
            return Err(format!("a value of {size} bytes (at most {})", caps::VALUE_BYTES));
        }
        let key = (provider.to_string(), dp.to_string());
        let before = self.values.get(&key).map_or(0, BridgeValue::size);
        let held = self.held(package) - before + size;
        if held > caps::HELD_BYTES {
            return Err(format!("{held} bytes of values held (at most {})", caps::HELD_BYTES));
        }
        self.values.insert(key.clone(), value);
        self.changed.insert(key);
        Ok(())
    }

    pub fn may_raise(&self, store: &DataStore, provider: &str, event: &str) -> Result<(), String> {
        let package = self.registered.get(provider).ok_or("the provider is not registered")?;
        if !ssx_content::ui::flow::is_name(event) || owner(event) != Some(package.as_str()) {
            return Err(format!("{event} is not a nav event of {package}'s own (`{package}:<name>`)"));
        }
        if !store.active.iter().any(|p| p == provider) {
            return Err("the provider is not active (no loaded view model names it)".into());
        }
        Ok(())
    }

    pub fn action(
        &mut self,
        provider: &str,
        action: &str,
        value: BridgeValue,
        datum: Option<String>,
    ) -> Result<Option<u64>, String> {
        if !self.registered.contains_key(provider) {
            return Err(format!(
                "content: {action} of {provider} not served: its package's script has not registered the provider \
                 (not running, stopped, or no ui.provider)"
            ));
        }
        Ok(self.push(ScriptEvent::Action { provider: provider.into(), action: action.into(), value, datum }))
    }

    pub fn nav_provider(store: &DataStore, name: &str) -> Option<String> {
        let takes = |p: &String| {
            store.definitions.get(p).is_some_and(|d| {
                d.actions.iter().any(|(_, a)| a == name) || d.data_actions.iter().any(|(_, _, a)| a == name)
            })
        };
        store.active.iter().find(|p| is_scripted(p) && owner(p) == owner(name) && takes(p)).cloned()
    }

    pub fn push(&mut self, e: ScriptEvent) -> Option<u64> {
        if self.events.len() >= caps::GAME_WAITING {
            self.dropped += 1;
            return self.dropped.is_power_of_two().then_some(self.dropped);
        }
        self.events.push_back(e);
        None
    }

    pub fn told(&mut self, package: &str, line: String) -> Option<String> {
        if self.told_lines.contains(&line) {
            return None;
        }
        let n = self.told.entry(package.to_string()).or_default();
        *n = n.saturating_add(1);
        match *n {
            n if n <= TOLD => {
                self.told_lines.insert(line.clone());
                Some(line)
            }
            n if n == TOLD + 1 => Some(format!("content: more refusals of {package}'s providers are counted")),
            _ => None,
        }
    }
}

impl GameUi {
    pub fn script_provider_registered(&mut self, provider: &str, package: &str) -> Result<(), String> {
        self.scripted.register(provider, package)
    }

    pub fn script_provider_ended(&mut self, provider: &str) {
        self.scripted.forget(provider);
    }

    pub fn script_providers_cleared(&mut self) {
        let dropped = self.scripted.dropped;
        self.scripted = ScriptProviders { dropped, ..ScriptProviders::default() };
    }

    pub fn script_providers_active(&self) -> BTreeSet<String> {
        self.store.active.iter().filter(|p| is_scripted(p)).cloned().collect()
    }

    pub fn take_script_events(&mut self) -> Vec<ScriptEvent> {
        self.scripted.events.drain(..).collect()
    }

    pub fn script_publish(&mut self, provider: &str, dp: &str, value: BridgeValue) -> Result<(), String> {
        self.scripted.publish(&self.store, provider, dp, value)
    }

    pub fn script_raise(&mut self, provider: &str, event: &str) -> Result<(), String> {
        self.scripted.may_raise(&self.store, provider, event)?;
        self.nav.raise(event);
        Ok(())
    }

    pub(super) fn script_action(&mut self, provider: &str, action: &str, value: BridgeValue, datum: Option<String>) {
        match self.scripted.action(provider, action, value, datum) {
            Err(line) => self.script_tell(owner(provider).unwrap_or_default(), line),
            Ok(told) => self.script_told_dropped(told),
        }
    }

    pub(super) fn script_activated(&mut self, provider: &str, view_model: &str, on: bool) {
        if !self.scripted.registered.contains_key(provider) {
            return;
        }
        let (provider, view_model) = (provider.to_string(), view_model.to_string());
        let told = self.scripted.push(match on {
            true => ScriptEvent::Activate { provider, view_model },
            false => ScriptEvent::Deactivate { provider, view_model },
        });
        self.script_told_dropped(told);
    }

    pub(super) fn script_nav_action(&mut self, name: &str, args: &[String]) {
        let Some(provider) = ScriptProviders::nav_provider(&self.store, name) else {
            let package = owner(name).unwrap_or_default();
            let line = format!("content: the nav action {name} not served: no active provider of {package} takes it");
            return self.script_tell(package, line);
        };
        let value = BridgeValue::List(args.iter().map(|a| BridgeValue::String(a.clone())).collect());
        self.script_action(&provider, name, value, None);
    }

    fn script_tell(&mut self, package: &str, line: String) {
        if let Some(line) = self.scripted.told(package, line) {
            self.flow_note(line);
        }
    }

    fn script_told_dropped(&mut self, n: Option<u64>) {
        if let Some(n) = n {
            self.flow_note(format!("content: {n} events of the packages' providers dropped (their scripts behind)"));
        }
    }

    pub(super) fn script_changed(&mut self) -> BTreeSet<(String, String)> {
        std::mem::take(&mut self.scripted.changed)
    }

    pub(super) fn script_value(&mut self, cx: &mut Ctx, provider: &str, dp: &str) -> Option<Value> {
        let v = self.scripted.values.get(&(provider.to_string(), dp.to_string()))?;
        let object = |d: &super::store::DataDefinition| d.data.iter().any(|x| x.1 == dp && x.2 == "object");
        let object = self.store.definitions.get(provider).is_some_and(object);
        let made = match v {
            BridgeValue::List(l) if l.is_empty() && object => Ok(Value::Object(cx.new_object())),
            v => bridge::copy_out(cx, v),
        };
        match made {
            Ok(v) => Some(v),
            Err(why) => {
                let line = format!("content: the data object {dp} of {provider} not shown: {why}");
                self.script_tell(owner(provider).unwrap_or_default(), line);
                None
            }
        }
    }

    pub(super) fn script_definitions_changed(&mut self) {
        let defs = &self.store.definitions;
        let kept = |(p, dp): &(String, String)| defs.get(p).is_some_and(|d| d.data.iter().any(|x| x.1 == *dp));
        self.scripted.values.retain(|k, _| kept(k));
        self.scripted.changed.retain(kept);
    }
}

#[cfg(test)]
mod tests;
