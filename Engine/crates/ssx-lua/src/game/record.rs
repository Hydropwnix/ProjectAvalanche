use std::any::Any;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use super::bindings::{BINDINGS, Binding, CONSTANTS, GAME_STATE, GAME_STATE_BINDERS, TYPES};
use super::frontend::{self, Files, Json};
use super::{Binder, LIBS_WORLD, open_libs};
use crate::limits::{HostCap, Limit};
use crate::value::{GcRef, Value};
use crate::vm::{FileReader, Lua, LuaResult};

#[derive(Debug, Default)]
pub struct Recorder {
    pub calls: BTreeMap<String, usize>,
    pub log: Vec<String>,
    pub keep_log: bool,
    pub undefined_reads: BTreeMap<String, usize>,
    pub host_calls: BTreeMap<String, usize>,
}

#[derive(Debug)]
pub struct StubObject {
    pub ty: &'static str,
    pub id: u32,
}

pub type Rec = Rc<RefCell<Recorder>>;

fn describe(v: &Value) -> String {
    match v {
        Value::Str(s) => format!("\"{}\"", s.to_str_lossy()),
        Value::Num(n) => crate::number::tostring(*n),
        Value::Bool(b) => b.to_string(),
        Value::Nil => "nil".into(),
        other => other.type_name().into(),
    }
}

fn check_args(l: &Lua, b: &Binding, args: &[Value]) -> LuaResult<()> {
    for (i, letter) in b.args.split(',').enumerate().filter(|(_, s)| !s.is_empty()) {
        let n = i + 1;
        let present = !matches!(args.get(i), None | Some(Value::Nil));
        match letter {
            "S" => {
                l.check_str(args, n)?;
            }
            "N" => {
                l.check_num(args, n)?;
            }
            "I" => {
                l.check_int(args, n)?;
            }
            "T5" => {
                l.check_table(args, n)?;
            }
            "S?" if present => {
                l.check_str(args, n)?;
            }
            "N?" if present => {
                l.check_num(args, n)?;
            }
            _ => {}
        }
    }
    Ok(())
}

pub type Hook = Rc<dyn Fn(&mut Lua, &'static Binding, &[Value]) -> LuaResult<Option<Box<dyn Any>>>>;

fn new_object(l: &mut Lua, ty: &'static str, serial: &Rc<RefCell<u32>>, payload: Option<Box<dyn Any>>) -> Value {
    let mut s = serial.borrow_mut();
    *s += 1;
    let reg = l.registry;
    let key = if ty.is_empty() { "__untyped" } else { ty };
    let meta = match l.heap.table(reg).get_str(key) {
        Value::Table(m) => Some(m),
        _ => match l.heap.table(reg).get_str("__untyped") {
            Value::Table(m) => Some(m),
            _ => None,
        },
    };
    let data = payload.unwrap_or_else(|| Box::new(StubObject { ty, id: *s }));
    l.create_userdata(data, meta)
}

fn stub(
    l: &mut Lua,
    b: &'static Binding,
    rec: &Rec,
    serial: &Rc<RefCell<u32>>,
    checked: bool,
    hook: Option<Hook>,
) -> Value {
    let rec = rec.clone();
    let serial = serial.clone();
    l.create_function(b.name, move |l, args| {
        l.meter.binding_calls += 1;
        if l.meter.binding_calls > super::MAX_BINDING_CALLS {
            return Err(l.breach(Limit::Host(HostCap::BindingCalls)));
        }
        if checked {
            check_args(l, b, args)?;
        }
        let key = if b.recv.is_empty() { b.name.to_string() } else { format!("{}:{}", b.recv, b.name) };
        {
            let mut r = rec.borrow_mut();
            *r.calls.entry(key.clone()).or_default() += 1;
            if r.keep_log {
                let a: Vec<String> = args.iter().skip(usize::from(!b.recv.is_empty())).map(describe).collect();
                r.log.push(format!("{key}({})", a.join(", ")));
            }
        }
        let payload = match &hook {
            Some(h) => h(l, b, args)?,
            None => None,
        };
        if !b.ret.is_empty() || b.nret > 0 {
            return Ok(vec![new_object(l, b.ret, &serial, payload)]);
        }
        Ok(Vec::new())
    })
}

pub fn world_state(binder: Binder, rec: &Rec, checked: bool) -> Lua {
    world_state_hooked(binder, rec, checked, None)
}

pub fn world_state_hooked(binder: Binder, rec: &Rec, checked: bool, hook: Option<Hook>) -> Lua {
    let mut l = Lua::new();
    open_libs(&mut l, &LIBS_WORLD);
    super::harden(&mut l);
    let serial = Rc::new(RefCell::new(0u32));
    let reg = l.registry;
    let all_methods = l.new_table(0, 0);
    for &(_, ty) in TYPES.iter().filter(|(b, _)| *b == binder) {
        let mt = match l.heap.table(reg).get_str(ty) {
            Value::Table(m) => m,
            _ => l.new_table(0, 0),
        };
        let _ = l.heap.table_mut(mt).set(Value::str("__index"), Value::Table(mt));
        let _ = l.heap.table_mut(reg).set(Value::str(ty), Value::Table(mt));
    }
    for b in BINDINGS.iter().filter(|b| b.binder == binder) {
        let f = stub(&mut l, b, rec, &serial, checked, hook.clone());
        if b.recv.is_empty() {
            l.set_global(b.name, f);
        } else {
            if let Value::Table(mt) = l.heap.table(reg).get_str(b.recv) {
                let _ = l.heap.table_mut(mt).set(Value::str(b.name), f.clone());
            }
            let _ = l.heap.table_mut(all_methods).set(Value::str(b.name), f);
        }
    }
    let untyped = l.new_table(0, 1);
    let _ = l.heap.table_mut(untyped).set(Value::str("__index"), Value::Table(all_methods));
    let _ = l.heap.table_mut(reg).set(Value::str("__untyped"), Value::Table(untyped));
    for &(_, name, v) in CONSTANTS.iter().filter(|(b, _, _)| *b == binder) {
        l.set_global(name, Value::Num(v));
    }
    if GAME_STATE_BINDERS.contains(&binder) {
        for (id, name) in GAME_STATE.iter().enumerate().skip(1) {
            l.set_global(name, Value::Num(id as f64));
        }
    }
    watch_globals(&mut l, rec);
    l
}

fn watch_globals(l: &mut Lua, rec: &Rec) {
    let rec = rec.clone();
    let f = l.create_function("__index", move |_, a| {
        if let Some(Value::Str(k)) = a.get(1) {
            *rec.borrow_mut().undefined_reads.entry(k.to_str_lossy()).or_default() += 1;
        }
        Ok(vec![Value::Nil])
    });
    let mt = l.new_table(0, 1);
    let _ = l.heap.table_mut(mt).set(Value::str("__index"), f);
    let g = l.globals;
    l.heap.table_mut(g).meta = Some(mt);
}

struct RecFiles {
    read: FileReader,
    rec: Rec,
}

impl Files for RecFiles {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        (self.read)(path)
    }

    fn json(&self, _: &str) -> Option<Result<Json, String>> {
        *self.rec.borrow_mut().host_calls.entry("loadjsonfile".into()).or_default() += 1;
        None
    }
}

fn counted(l: &mut Lua, rec: &Rec, t: GcRef, name: &'static str) {
    let orig = l.heap.table(t).get_str(name);
    let rec = rec.clone();
    let f = l.create_function_with(
        name,
        Rc::new(move |l: &mut Lua, a: &[Value]| {
            *rec.borrow_mut().host_calls.entry(name.to_string()).or_default() += 1;
            let o = l.upvalue(0);
            l.call(o, a)
        }),
        vec![orig],
    );
    let _ = l.heap.table_mut(t).set(Value::str(name), f);
}

pub fn frontend_state(rec: &Rec, read: FileReader, packages_dir: &str) -> Lua {
    let files: Rc<dyn Files> = Rc::new(RecFiles { read, rec: rec.clone() });
    let mut l = frontend::state(files, &format!("{packages_dir}/?.lua"));
    frontend::open_nav_libs(&mut l);
    let g = l.globals;
    for name in ["loadfileasync", "logtelemetry"] {
        counted(&mut l, rec, g, name);
    }
    if let Value::Table(gt) = l.get_global("luagametalk") {
        for name in ["registerMessageHandler", "unregisterMessageHandler", "sendMessage", "poll"] {
            counted(&mut l, rec, gt, name);
        }
    }
    let sw = frontend::registry_table(&mut l, "Luastopwatch");
    for name in ["start", "stop", "reset", "restart"] {
        counted(&mut l, rec, sw, name);
    }
    watch_globals(&mut l, rec);
    l
}
