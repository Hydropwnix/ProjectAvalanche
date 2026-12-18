use std::rc::Rc;

use super::{Files, Json, registry_table};
use crate::value::{GcRef, Str, Value};
use crate::vm::{Lua, LuaError, LuaResult};

pub(super) const ASYNC: &str = "uxlua.async";
pub(super) const ASYNC_QUEUE: &str = "uxlua.async.queue";

fn none() -> LuaResult<Vec<Value>> {
    Ok(Vec::new())
}

fn tolstring(a: &[Value], i: usize) -> Option<Str> {
    a.get(i - 1).and_then(Value::to_str_coerce)
}

fn shown(s: &Option<Str>) -> String {
    s.as_ref().map_or_else(|| "(null)".to_string(), Str::to_str_lossy)
}

fn load(l: &mut Lua, files: &dyn Files, name: &Option<Str>) -> LuaResult<Result<Value, Value>> {
    let src = name.as_ref().and_then(|n| files.read(&n.to_str_lossy()));
    let Some(src) = src else {
        return Err(l.rt_error(&format!("Could not find '{}'", shown(name))));
    };
    match l.load(&src, &shown(name)) {
        Ok(f) => Ok(Ok(f)),
        Err(LuaError::Error(e)) => Ok(Err(e)),
        Err(e) => Err(e),
    }
}

pub fn push_json(l: &mut Lua, j: &Json) -> LuaResult<Value> {
    Ok(match j {
        Json::Null => Value::Nil,
        Json::Bool(b) => Value::Bool(*b),
        Json::Num(n) => Value::Num(*n),
        Json::Str(s) => Value::str(s),
        Json::Array(items) => {
            let t = l.new_table(0, 0);
            for (i, v) in items.iter().enumerate() {
                let v = push_json(l, v)?;
                l.raw_set(t, Value::Num((i + 1) as f64), v)?;
            }
            Value::Table(t)
        }
        Json::Object(members) => {
            let t = l.new_table(0, 0);
            for (k, v) in members {
                let v = push_json(l, v)?;
                l.raw_set(t, Value::str(k), v)?;
            }
            Value::Table(t)
        }
    })
}

pub(super) fn open(l: &mut Lua, files: Rc<dyn Files>, packages: &str) {
    let f = files.clone();
    l.register("loadfile", move |l, a| match load(l, &*f, &tolstring(a, 1))? {
        Ok(chunk) => Ok(vec![chunk]),
        Err(e) => Ok(vec![Value::Nil, e]),
    });
    l.register("loadfileasync", |l, a| {
        let key = async_ref(l, a.first().cloned().unwrap_or_default())?;
        let name = tolstring(a, 2).map_or(Value::Nil, Value::Str);
        let queue = registry_table(l, ASYNC_QUEUE);
        let n = l.heap.table(queue).length();
        let entry = l.new_table(2, 0);
        l.raw_set(entry, Value::Num(1.0), key)?;
        l.raw_set(entry, Value::Num(2.0), name)?;
        l.raw_set(queue, Value::Num((n + 1) as f64), Value::Table(entry))?;
        none()
    });
    l.register("dofile", |l, a| {
        let g = Value::Table(l.globals);
        let loadfile = l.index(&g, &Value::str("loadfile"), None)?;
        let loaded = l.call(loadfile, &[a.first().cloned().unwrap_or_default()])?;
        let assert = l.index(&g, &Value::str("assert"), None)?;
        let asserted = l.call(assert, &loaded)?;
        let top = asserted.last().or(a.first()).cloned().unwrap_or_default();
        l.call(top, &[])
    });
    l.register("print", |_, _| none());
    l.register("assert", |l, a| match a.last() {
        Some(v) => Ok(vec![v.clone()]),
        None => Ok(l.th.frames.last().map(|f| Value::Func(f.func)).into_iter().collect()),
    });
    let f = files.clone();
    l.register("loadjsonfile", move |l, a| {
        let name = tolstring(a, 1);
        match name.as_ref().and_then(|n| f.json(&n.to_str_lossy())) {
            None => Err(l.rt_error(&format!("Could not find '{}'", shown(&name)))),
            Some(Ok(j @ (Json::Object(_) | Json::Array(_)))) => Ok(vec![push_json(l, &j)?]),
            // PORT(choice): a file that is not JSON, or whose top is not an object or an array, is an error naming
            // the file; the console's handler leaves what it built before the reader stopped on the stack, or calls
            // `lua_settable` with no table under a top-level value (0x835D1CC8 … 0x835D1ED8).
            Some(Ok(_)) => Err(l.rt_error(&format!("'{}': not a JSON object or array", shown(&name)))),
            Some(Err(e)) => Err(l.rt_error(&format!("'{}': {e}", shown(&name)))),
        }
    });
    // PORT(choice): `logtelemetry` returns nothing and sends nothing: the console's (0x8312F340) hands its arguments
    // to the telemetry sink (0x835D1BB8, its vt+4) when the game has one; the port reports no telemetry.
    l.register("logtelemetry", |_, _| none());
    open_loader(l, files, packages);
}

fn open_loader(l: &mut Lua, files: Rc<dyn Files>, packages: &str) {
    let templates = packages.to_string();
    let loader = l.create_function("loader_host", move |l, a| {
        let name = tolstring(a, 1).map(|s| s.to_str_lossy().replace('.', "/")).unwrap_or_default();
        let mut msg = String::new();
        for t in templates.split(';').filter(|t| !t.is_empty()) {
            let file = t.replace('?', &name);
            if files.read(&file).is_some() {
                let loadfile = l.index(&Value::Table(l.globals), &Value::str("loadfile"), None)?;
                let r = l.call(loadfile, &[Value::str(&file)])?;
                return Ok(vec![r.last().cloned().unwrap_or_else(|| Value::str(&file))]);
            }
            msg.push_str(&format!("\n\tno file '{file}'"));
        }
        Ok(vec![Value::str(&msg)])
    });
    if let Value::Table(p) = l.get_global("package")
        && let Value::Table(ld) = l.heap.table(p).get_str("loaders")
    {
        let n = l.heap.table(ld).length();
        let _ = l.heap.table_mut(ld).set(Value::Num((n + 1) as f64), loader);
    }
}

fn async_ref(l: &mut Lua, cb: Value) -> LuaResult<Value> {
    if cb.is_nil() {
        return Ok(Value::Nil);
    }
    let t = registry_table(l, ASYNC);
    let key = Value::Num((l.heap.table(t).length() + 1) as f64);
    l.raw_set(t, key.clone(), cb)?;
    Ok(key)
}

pub(super) fn take_async(l: &mut Lua) -> Vec<(Value, Value)> {
    let queue: GcRef = registry_table(l, ASYNC_QUEUE);
    let n = l.heap.table(queue).length();
    let mut out = Vec::new();
    for i in 1..=n {
        if let Value::Table(e) = l.heap.table(queue).get_int(i) {
            out.push((l.heap.table(e).get_int(1), l.heap.table(e).get_int(2)));
        }
        let _ = l.heap.table_mut(queue).set(Value::Num(i as f64), Value::Nil);
    }
    out
}

pub(super) fn complete_async(l: &mut Lua, files: &dyn Files, key: Value, name: Value) -> LuaResult<Vec<Value>> {
    let name = name.to_str_coerce();
    let loaded = load(l, files, &name);
    let t = registry_table(l, ASYNC);
    let cb = if key.is_nil() { Value::Nil } else { l.heap.table(t).get(&key) };
    if !key.is_nil() {
        l.raw_set(t, key, Value::Nil)?;
    }
    match loaded? {
        Ok(chunk) => l.call(cb, &[chunk]),
        Err(e) => l.call(cb, &[Value::Nil, e]),
    }
}
