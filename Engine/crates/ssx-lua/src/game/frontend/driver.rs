use std::cell::RefCell;
use std::collections::{BTreeSet, VecDeque};
use std::rc::Rc;

use super::{CHART, CHART_DIR, Files, HARELNAV, PACKAGES, libs, natives, registry_table};
use crate::limits::{HostCap, Limit};
use crate::value::{GcRef, Value};
use crate::vm::{Lua, LuaError, LuaResult};

const CALLBACK: &str = "Naveventcallback";
const DRIVER: &str = "nav.driver";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostAction {
    pub name: String,
    pub args: Vec<String>,
}

impl HostAction {
    pub fn text_len(&self) -> usize {
        self.name.len() + self.args.iter().map(String::len).sum::<usize>()
    }
}

// PORT(choice): the host copies an action's name and arguments out of the state (work at 16 bytes a unit, as a native
// building a string pays), and holds at most 1 024 actions waiting with at most 1 MiB of text; one more is a breach
// (`Limit::Host`). The disc's nav measured against them (`ssx-ui`'s `nav_lua_verify`): at most 1 action waiting, with
// 108 bytes. The console's closure (0x82F9AA98) hands variants to its C++ handlers with no cap: only its own
// scripts call it.
pub const MAX_WAITING: usize = 1024;
pub const MAX_WAITING_TEXT: usize = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Breach {
    pub limit: Option<Limit>,
    pub message: String,
}

impl Breach {
    fn of(e: &LuaError) -> Breach {
        Breach { limit: e.limit(), message: e.message() }
    }

    pub(super) fn new(message: String) -> Breach {
        Breach { limit: None, message }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Step {
    pub handed: Vec<HostAction>,
    pub done: u32,
}

#[derive(Default)]
struct Host {
    names: BTreeSet<String>,
    handed: VecDeque<(HostAction, Value)>,
    text: usize,
    new: Vec<HostAction>,
    next_key: f64,
    done: u32,
}

struct Callback;

// PORT(choice): the port's actions carry text: a string as it is, a number as Lua writes it, `true` / `false`, `nil`,
// else the value's type name; the console's closure hands variants (0x82FA5428). The disc's chart and a package's
// chart (its fragments are checked: strings only) hand only strings.
fn arg_text(v: &Value) -> String {
    match v {
        Value::Str(s) => s.to_str_lossy(),
        Value::Num(n) => crate::number::tostring(*n),
        Value::Bool(b) => b.to_string(),
        Value::Nil => "nil".into(),
        other => other.type_name().into(),
    }
}

pub struct Driver {
    l: Lua,
    files: Rc<dyn Files>,
    host: Rc<RefCell<Host>>,
    driver: GcRef,
    invoke: Value,
    async_done: Value,
}

impl Driver {
    pub fn new(files: Rc<dyn Files>, actions: &[String]) -> Result<Driver, Breach> {
        let mut l = super::state(files.clone(), PACKAGES);
        libs::open(&mut l);
        let host = Rc::new(RefCell::new(Host { next_key: 1.0, ..Host::default() }));
        let cb_mt = registry_table(&mut l, CALLBACK);
        let _ = l.heap.table_mut(cb_mt).set(Value::str("__index"), Value::Table(cb_mt));
        let h = host.clone();
        l.lib_fn(cb_mt, "__call", move |l, a| {
            let mt = registry_table(l, CALLBACK);
            match a.first() {
                Some(Value::UserData(u)) if l.heap.userdata(*u).meta == Some(mt) => {
                    if l.heap.userdata(*u).data.is::<Callback>() {
                        h.borrow_mut().done += 1;
                    }
                    Ok(Vec::new())
                }
                v => Err(l.tag_error(1, CALLBACK, v)),
            }
        });
        l.lib_fn(cb_mt, "__gc", |_, _| Ok(Vec::new()));
        let driver = registry_table(&mut l, DRIVER);
        let invoke = l.create_function("nav", |l, a| {
            let nav = a.first().cloned().unwrap_or_default();
            let method = l.index(&nav, &a.get(1).cloned().unwrap_or_default(), None)?;
            let mut args = vec![nav];
            args.extend_from_slice(a.get(2..).unwrap_or_default());
            l.call(method, &args)
        });
        let f = files.clone();
        let async_done = l.create_function("loadfileasync", move |l, a| {
            let (key, name) = (a.first().cloned().unwrap_or_default(), a.get(1).cloned().unwrap_or_default());
            natives::complete_async(l, &*f, key, name)
        });
        let _ = l.heap.table_mut(driver).set(Value::str("invoke"), invoke.clone());
        let _ = l.heap.table_mut(driver).set(Value::str("async"), async_done.clone());
        let mut d = Driver { l, files, host, driver, invoke, async_done };
        let nav = d.top(|l, _| {
            let dofile = l.index(&Value::Table(l.globals), &Value::str("dofile"), None)?;
            l.call(dofile, &[Value::str(HARELNAV)])
        })?;
        d.l.raw_set(d.driver, Value::str("nav"), nav).map_err(|e| Breach::of(&e))?;
        let closure = d.action_closure();
        d.l.raw_set(d.driver, Value::str("action"), closure).map_err(|e| Breach::of(&e))?;
        d.load(actions)?;
        Ok(d)
    }

    // PORT(choice): a statechart the packages' flow changes between events (`ssx_ui`'s `port::flow`) is loaded into the
    // running nav again (`nav:load` builds `nav.stateChart` anew; the interpreter keeps its configuration, which the
    // host then sets on the new chart's states, `Driver::set_configuration`), so the scripts' own state lives on; the
    // console loads its chart once (0x82575E88).
    pub fn reload(&mut self, actions: &[String]) -> Result<Step, Breach> {
        self.load(actions)?;
        self.settle()
    }

    fn load(&mut self, actions: &[String]) -> Result<(), Breach> {
        let closure = self.l.heap.table(self.driver).get_str("action");
        let defined = raw(&self.l, &raw(&self.l, &self.nav(), "interpreter"), "actions");
        for name in actions {
            if self.host.borrow().names.contains(name) || !raw(&self.l, &defined, name).is_nil() {
                continue;
            }
            self.host.borrow_mut().names.insert(name.clone());
            self.method("addAction", &[Value::str(name), closure.clone()])?;
        }
        self.method("load", &[Value::str(CHART), Value::str(CHART_DIR)])
    }

    fn action_closure(&mut self) -> Value {
        let host = self.host.clone();
        let driver = self.driver;
        self.l.create_function("action", move |l, a| {
            let cont = a.get(1).cloned().unwrap_or_default();
            let name = a.get(2).and_then(Value::to_str_coerce).map(|s| s.to_str_lossy());
            let Some(name) = name.filter(|n| host.borrow().names.contains(n)) else {
                l.call(cont, &[])?;
                return Ok(Vec::new());
            };
            let rest = a.get(3..).unwrap_or_default();
            let text = rest.iter().fold(name.len(), |n, v| {
                n.saturating_add(match v {
                    Value::Str(s) => s.bytes().len(),
                    _ => 24,
                })
            });
            l.charge((text / 16) as u64)?;
            let action = HostAction { name, args: rest.iter().map(arg_text).collect() };
            {
                let h = host.borrow();
                if h.handed.len() >= MAX_WAITING {
                    return Err(l.breach(Limit::Host(HostCap::NavActions)));
                }
                if h.text.saturating_add(action.text_len()) > MAX_WAITING_TEXT {
                    return Err(l.breach(Limit::Host(HostCap::NavActionText)));
                }
            }
            let key = {
                let mut h = host.borrow_mut();
                h.next_key += 1.0;
                Value::Num(h.next_key)
            };
            let conts = match l.heap.table(driver).get_str("continuations") {
                Value::Table(t) => t,
                _ => {
                    let t = l.new_table(0, 0);
                    l.raw_set(driver, Value::str("continuations"), Value::Table(t))?;
                    t
                }
            };
            l.raw_set(conts, key.clone(), cont)?;
            let mut h = host.borrow_mut();
            h.text += action.text_len();
            h.new.push(action.clone());
            h.handed.push_back((action, key));
            Ok(Vec::new())
        })
    }

    fn top(&mut self, f: impl Fn(&mut Lua, &[Value]) -> LuaResult<Vec<Value>> + 'static) -> Result<Value, Breach> {
        let g = self.l.create_function("host", f);
        let r = self.l.call(g, &[]).map_err(|e| Breach::of(&e))?;
        Ok(r.into_iter().next().unwrap_or_default())
    }

    fn nav(&self) -> Value {
        self.l.heap.table(self.driver).get_str("nav")
    }

    fn method(&mut self, name: &str, args: &[Value]) -> Result<(), Breach> {
        let mut all = vec![self.nav(), Value::str(name)];
        all.extend_from_slice(args);
        self.l.call(self.invoke.clone(), &all).map_err(|e| Breach::of(&e))?;
        Ok(())
    }

    fn callback(&mut self) -> Value {
        let mt = registry_table(&mut self.l, CALLBACK);
        self.l.create_userdata(Box::new(Callback), Some(mt))
    }

    pub fn start(&mut self) -> Result<Step, Breach> {
        let cb = self.callback();
        self.method("start", &[cb])?;
        self.settle()
    }

    pub fn event(&mut self, name: &str) -> Result<Step, Breach> {
        let cb = self.callback();
        self.method("event", &[cb, Value::str(name), Value::Nil])?;
        self.settle()
    }

    pub fn complete(&mut self) -> Result<Step, Breach> {
        let first = {
            let mut h = self.host.borrow_mut();
            let first = h.handed.pop_front();
            if let Some((a, _)) = &first {
                h.text = h.text.saturating_sub(a.text_len());
            }
            first
        };
        let Some((_, key)) = first else { return self.settle() };
        let cont = match self.l.heap.table(self.driver).get_str("continuations") {
            Value::Table(t) => {
                let c = self.l.heap.table(t).get(&key);
                let _ = self.l.heap.table_mut(t).set(key, Value::Nil);
                c
            }
            _ => Value::Nil,
        };
        self.l.call(cont, &[]).map_err(|e| Breach::of(&e))?;
        self.settle()
    }

    pub fn settle(&mut self) -> Result<Step, Breach> {
        for (key, name) in natives::take_async(&mut self.l) {
            let f = self.async_done.clone();
            self.l.call(f, &[key, name]).map_err(|e| Breach::of(&e))?;
        }
        let mut h = self.host.borrow_mut();
        Ok(Step { handed: std::mem::take(&mut h.new), done: std::mem::take(&mut h.done) })
    }

    pub fn async_pending(&mut self) -> bool {
        let q = registry_table(&mut self.l, natives::ASYNC_QUEUE);
        self.l.heap.table(q).length() > 0
    }

    pub fn waiting(&self) -> usize {
        self.host.borrow().handed.len()
    }

    pub fn waiting_text(&self) -> usize {
        self.host.borrow().text
    }

    pub fn usage(&self) -> (usize, u64) {
        (self.l.mem_in_use(), self.l.meter.state_used)
    }

    pub fn files(&self) -> &Rc<dyn Files> {
        &self.files
    }
}

fn raw(l: &Lua, t: &Value, k: &str) -> Value {
    match t {
        Value::Table(t) => l.heap.table(*t).get_str(k),
        _ => Value::Nil,
    }
}

impl Driver {
    pub fn configuration(&self) -> Result<Vec<String>, String> {
        let config = raw(&self.l, &raw(&self.l, &self.nav(), "interpreter"), "configuration");
        let Value::Table(c) = config else { return Err("the nav has no interpreter.configuration table".into()) };
        let n = self.l.heap.table(c).length();
        let mut out = Vec::new();
        let mut copied = std::collections::HashSet::new();
        for i in 1..=n {
            match raw(&self.l, &self.l.heap.table(c).get_int(i), "name") {
                Value::Str(s) => {
                    if copied.insert(Rc::as_ptr(&s.0)) {
                        out.push(s.to_str_lossy());
                    }
                }
                _ => return Err(format!("configuration[{i}] is not a state with a name")),
            }
        }
        Ok(out)
    }

    fn built_states(&self) -> Result<Vec<(String, Value, Option<usize>)>, String> {
        let mut out: Vec<(String, Value, Option<usize>)> = Vec::new();
        let mut todo = vec![(raw(&self.l, &self.nav(), "stateChart"), None)];
        while let Some((st, parent)) = todo.pop() {
            let Value::Str(name) = raw(&self.l, &st, "name") else {
                return Err("a built state has no name".into());
            };
            let me = out.len();
            out.push((name.to_str_lossy(), st.clone(), parent));
            if let Value::Table(children) = raw(&self.l, &st, "states") {
                let n = self.l.heap.table(children).length();
                for i in (1..=n).rev() {
                    todo.push((self.l.heap.table(children).get_int(i), Some(me)));
                }
            }
            if out.len() > 1 << 16 {
                return Err("the chart has more than 65 536 states".into());
            }
        }
        Ok(out)
    }

    pub fn set_configuration(&mut self, names: &[String]) -> Result<Step, Breach> {
        let built = self.built_states().map_err(Breach::new)?;
        let mut envs: Vec<Option<Value>> = vec![None; built.len()];
        let config = self.l.new_table(0, 0);
        let env = self.l.new_table(0, 0);
        let mut n = 0;
        for (i, (name, st, parent)) in built.iter().enumerate() {
            if !names.contains(name) {
                continue;
            }
            let e = self.l.new_table(0, 1);
            if let Some(p) = *parent {
                let Some(pe) = envs[p].clone() else {
                    return Err(Breach::new(format!("{name} is active and its parent {} is not", built[p].0)));
                };
                self.l.raw_set(e, Value::str(&built[p].0), pe).map_err(|e| Breach::of(&e))?;
            }
            envs[i] = Some(Value::Table(e));
            n += 1;
            self.l.raw_set(config, Value::Num(f64::from(n)), st.clone()).map_err(|e| Breach::of(&e))?;
            self.l.raw_set(env, st.clone(), Value::Table(e)).map_err(|e| Breach::of(&e))?;
        }
        if let Some(missing) = names.iter().find(|m| !built.iter().any(|(b, ..)| b == *m)) {
            return Err(Breach::new(format!("{missing} is active and the nav's chart has no such state")));
        }
        let interpreter = raw(&self.l, &self.nav(), "interpreter");
        let f = self.invoke.clone();
        let args = [interpreter, Value::str("setConfiguration"), Value::Table(config), Value::Table(env)];
        self.l.call(f, &args).map_err(|e| Breach::of(&e))?;
        self.settle()
    }
}
