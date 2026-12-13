use std::collections::{BTreeMap, BTreeSet, VecDeque};

use ssx_content::ui::flow::script::{self, Top, caps};

use crate::host::ScriptHost;
use crate::host::call::{Errors, call_function, enter};
use crate::host::events::Callback;
use crate::host::game::Catalog;
use crate::value::NetValue;

#[derive(Clone, Debug, PartialEq)]
pub enum ProviderEvent {
    Activate { provider: String, view_model: String },
    Deactivate { provider: String, view_model: String },
    Action { provider: String, action: String, value: NetValue, datum: Option<String> },
}

impl ProviderEvent {
    pub fn provider(&self) -> &str {
        match self {
            ProviderEvent::Activate { provider, .. }
            | ProviderEvent::Deactivate { provider, .. }
            | ProviderEvent::Action { provider, .. } => provider,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ProviderFrame {
    pub events: Vec<ProviderEvent>,
    pub active: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProviderOrder {
    Register { provider: String, package: String },
    End { provider: String },
    Publish { provider: String, dp: String, value: NetValue },
    Raise { provider: String, event: String },
}

#[derive(Clone, Default)]
pub struct Handlers {
    pub action: Option<Callback>,
    pub activate: Option<Callback>,
    pub deactivate: Option<Callback>,
}

struct Registration {
    package: String,
    handlers: Handlers,
}

#[derive(Default)]
pub(crate) struct ProviderState {
    regs: BTreeMap<String, Registration>,
    queues: BTreeMap<String, VecDeque<ProviderEvent>>,
    pub dropped: u64,
    calls: BTreeMap<String, u32>,
    held: BTreeMap<(String, String), usize>,
    ended: Vec<String>,
}

pub fn shape(v: &NetValue) -> Result<Top, String> {
    fn walk(v: &NetValue, entries: &mut usize) -> Result<Top, String> {
        Ok(match v {
            NetValue::Nil => Top::Nil,
            NetValue::Bool(_) => Top::Bool,
            NetValue::Number(n) => Top::Number(*n),
            NetValue::String(b) => {
                std::str::from_utf8(b).map_err(|_| "a string that is not UTF-8 (a movie's strings are text)")?;
                Top::String
            }
            NetValue::Element(_) => return Err("an element (a movie has none)".into()),
            NetValue::Table(t) => {
                *entries += t.len();
                if *entries > caps::ENTRIES {
                    return Err(format!("more than {} table entries", caps::ENTRIES));
                }
                let n = t.len() as f64;
                let index =
                    |k: &NetValue| matches!(k, NetValue::Number(i) if i.fract() == 0.0 && (1.0..=n).contains(i));
                let list = t.iter().all(|(k, _)| index(k));
                if !list && !t.iter().all(|(k, _)| matches!(k, NetValue::String(_))) {
                    return Err("a table keyed by neither 1 … n nor strings".into());
                }
                for (k, x) in t {
                    walk(k, entries)?;
                    if let NetValue::Number(f) = x
                        && !f.is_finite()
                    {
                        return Err("a number that is not finite".into());
                    }
                    walk(x, entries)?;
                }
                if list { Top::List(t.len()) } else { Top::Map }
            }
        })
    }
    walk(v, &mut 0)
}

impl ProviderState {
    fn registered(&self, package: &str, name: &str) -> Result<String, String> {
        let provider = format!("{package}:{name}");
        match self.regs.get(&provider) {
            Some(r) if r.package == package => Ok(provider),
            _ => Err(format!("the package registered no provider {name}")),
        }
    }

    fn count(&mut self, package: &str) -> Result<(), String> {
        let n = self.calls.entry(package.to_string()).or_default();
        if *n >= caps::CALLS_PER_FRAME {
            return Err(format!("{} publishes and raises a frame at most", caps::CALLS_PER_FRAME));
        }
        *n += 1;
        Ok(())
    }

    pub(crate) fn register(
        &mut self,
        package: &str,
        name: &str,
        handlers: Handlers,
        catalog: &Catalog,
        orders: &mut Vec<ProviderOrder>,
    ) -> Result<(), String> {
        if !script::is_bare(name) {
            return Err(format!("{name:?}: a provider's name is [A-Za-z0-9_], at most {} bytes", caps::NAME));
        }
        let provider = format!("{package}:{name}");
        if !catalog.providers.contains_key(&provider) {
            return Err(format!(
                "the package has no data definition {package}:ui/viewmodels/datadefinitions/{name} the front end takes"
            ));
        }
        if self.regs.contains_key(&provider) {
            return Err(format!("the provider {name} is registered already"));
        }
        if self.regs.values().filter(|r| r.package == package).count() >= caps::PROVIDERS {
            return Err(format!("{} providers a package at most", caps::PROVIDERS));
        }
        self.regs.insert(provider.clone(), Registration { package: package.to_string(), handlers });
        self.ended.retain(|p| *p != provider);
        orders.push(ProviderOrder::Register { provider, package: package.to_string() });
        Ok(())
    }

    pub(crate) fn publish(
        &mut self,
        package: &str,
        (name, dp): (&str, &str),
        value: NetValue,
        catalog: &Catalog,
        orders: &mut Vec<ProviderOrder>,
    ) -> Result<(), String> {
        let provider = self.registered(package, name)?;
        let def = catalog.providers.get(&provider).ok_or("its data definition is no longer the front end's")?;
        let kind = def.data.iter().find(|x| x.dp == dp).map(|x| x.kind.as_str());
        let kind = kind.ok_or_else(|| format!("the data definition {name} has no data object {dp}"))?;
        script::accepts(kind, shape(&value)?)?;
        let size = value.encoded_len();
        if size > caps::VALUE_BYTES {
            return Err(format!("a value of {size} bytes (at most {})", caps::VALUE_BYTES));
        }
        let key = (provider.clone(), dp.to_string());
        let theirs = |p: &str| self.regs.get(p).is_some_and(|r| r.package == package);
        let held: usize = self.held.iter().filter(|((p, _), _)| theirs(p)).map(|(_, n)| n).sum();
        let held = held - self.held.get(&key).copied().unwrap_or(0) + size;
        if held > caps::HELD_BYTES {
            return Err(format!("{held} bytes of values held (at most {})", caps::HELD_BYTES));
        }
        self.count(package)?;
        self.held.insert(key, size);
        orders.push(ProviderOrder::Publish { provider, dp: dp.to_string(), value });
        Ok(())
    }

    pub(crate) fn raise(
        &mut self,
        package: &str,
        (name, event): (&str, &str),
        active: &BTreeSet<String>,
        orders: &mut Vec<ProviderOrder>,
    ) -> Result<(), String> {
        let provider = self.registered(package, name)?;
        let flow = ssx_content::ui::flow::is_name(event) && ssx_content::ui::flow::owner(event) == Some(package);
        if !flow {
            return Err(format!("{event} is no nav event of the package's own (`{package}:<name>`)"));
        }
        if !active.contains(&provider) {
            return Err(format!("the provider {name} is not active (no loaded view model names it)"));
        }
        self.count(package)?;
        orders.push(ProviderOrder::Raise { provider, event: event.to_string() });
        Ok(())
    }

    pub(crate) fn forget(&mut self, package: &str) {
        let gone: Vec<String> =
            self.regs.iter().filter(|(_, r)| r.package == package).map(|(p, _)| p.clone()).collect();
        for p in gone {
            self.regs.remove(&p);
            self.held.retain(|(q, _), _| *q != p);
            self.ended.push(p);
        }
        self.queues.remove(package);
        self.calls.remove(package);
    }
}

fn text(s: &str) -> NetValue {
    NetValue::String(s.as_bytes().to_vec())
}

impl ScriptHost {
    fn provider_over_bound(&self) -> bool {
        let w = self.shared.lock();
        w.game.bound.is_some_and(|b| w.calls.is_empty() && w.side_tick_time >= b)
    }

    pub(crate) fn provider_step(&self) {
        let packages: Vec<String> = {
            let mut guard = self.shared.lock();
            let g = &mut guard.game;
            let events = std::mem::take(&mut g.frame.ui.providers.events);
            let st = &mut g.ui.providers;
            st.calls.clear();
            g.orders.ui.providers.extend(st.ended.drain(..).map(|provider| ProviderOrder::End { provider }));
            for e in events {
                let Some(package) = st.regs.get(e.provider()).map(|r| r.package.clone()) else { continue };
                let q = st.queues.entry(package).or_default();
                if q.len() >= caps::HOST_WAITING {
                    st.dropped += 1;
                    continue;
                }
                q.push_back(e);
            }
            st.queues.retain(|_, q| !q.is_empty());
            st.queues.keys().cloned().collect()
        };
        for package in packages {
            for _ in 0..caps::EVENTS_PER_FRAME {
                if self.provider_over_bound() {
                    self.shared.lock().game.skipped += 1;
                    return;
                }
                let next = {
                    let mut w = self.shared.lock();
                    let st = &mut w.game.ui.providers;
                    let Some(e) = st.queues.get_mut(&package).and_then(VecDeque::pop_front) else { break };
                    let Some(r) = st.regs.get(e.provider()) else { continue };
                    let (cb, what, args) = match e {
                        ProviderEvent::Activate { ref view_model, .. } => {
                            (&r.handlers.activate, "activate", vec![text(view_model)])
                        }
                        ProviderEvent::Deactivate { ref view_model, .. } => {
                            (&r.handlers.deactivate, "deactivate", vec![text(view_model)])
                        }
                        ProviderEvent::Action { ref action, ref value, ref datum, .. } => {
                            let datum = datum.as_deref().map_or(NetValue::Nil, text);
                            (&r.handlers.action, "action", vec![text(action), value.clone(), datum])
                        }
                    };
                    cb.clone().map(|cb| (format!("the provider {}'s {what} ({})", e.provider(), cb.at), cb, args))
                };
                let Some((during, cb, args)) = next else { continue };
                let _ =
                    enter(&self.shared, &package, &during, Errors::Note, |vm| call_function(vm, &cb.key, None, &args));
                self.settle();
            }
        }
    }
}

#[cfg(test)]
mod tests;
