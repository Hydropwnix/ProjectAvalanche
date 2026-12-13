use std::time::{Duration, Instant};

use super::registry_table;
use crate::value::Value;
use crate::vm::{Lua, LuaResult};

const STOPWATCH: &str = "Luastopwatch";
const GAMETALK: &str = "luagametalk.handlers";

struct Stopwatch {
    started: Option<Instant>,
    before: Duration,
}

impl Stopwatch {
    fn elapsed(&self) -> Duration {
        self.before + self.started.map_or(Duration::ZERO, |s| s.elapsed())
    }
}

pub(super) fn open(l: &mut Lua) {
    open_stopwatch(l);
    open_gametalk(l);
}

fn with<R>(l: &mut Lua, a: &[Value], f: impl FnOnce(&mut Stopwatch) -> R) -> LuaResult<R> {
    let mt = registry_table(l, STOPWATCH);
    if let Some(Value::UserData(u)) = a.first()
        && l.heap.userdata(*u).meta == Some(mt)
        && let Some(sw) = l.heap.userdata_mut(*u).data.downcast_mut::<Stopwatch>()
    {
        return Ok(f(sw));
    }
    Err(l.tag_error(1, STOPWATCH, a.first()))
}

fn open_stopwatch(l: &mut Lua) {
    let mt = registry_table(l, STOPWATCH);
    let _ = l.heap.table_mut(mt).set(Value::str("__index"), Value::Table(mt));
    l.lib_fn(mt, "start", |l, a| {
        with(l, a, |s| s.started = s.started.or_else(|| Some(Instant::now())))?;
        Ok(Vec::new())
    });
    l.lib_fn(mt, "stop", |l, a| {
        with(l, a, |s| {
            if let Some(t) = s.started.take() {
                s.before += t.elapsed();
            }
        })?;
        Ok(Vec::new())
    });
    l.lib_fn(mt, "reset", |l, a| {
        with(l, a, |s| *s = Stopwatch { started: None, before: Duration::ZERO })?;
        Ok(Vec::new())
    });
    l.lib_fn(mt, "restart", |l, a| {
        with(l, a, |s| *s = Stopwatch { started: Some(Instant::now()), before: Duration::ZERO })?;
        Ok(Vec::new())
    });
    l.lib_fn(mt, "isRunning", |l, a| Ok(vec![Value::Bool(with(l, a, |s| s.started.is_some())?)]));
    // PORT(choice): the time is the PC's monotonic clock in nanoseconds times 1e-6 (as 32-bit floats), in place of the
    // console's time base register (TBLr) times 1000 / its frequency (0x82FEDF48: 0x83910D94).
    l.lib_fn(mt, "getElapsedTime", |l, a| {
        let ns = with(l, a, |s| s.elapsed().as_nanos())?;
        Ok(vec![Value::Num(f64::from(ns as f32 * 1e-6_f32))])
    });
    l.lib_fn(mt, "__gc", |_, _| Ok(Vec::new()));
    let lib = l.lib_table("luastopwatch");
    l.lib_fn(lib, "new", move |l, _| {
        let w = Stopwatch { started: None, before: Duration::ZERO };
        Ok(vec![l.create_userdata(Box::new(w), Some(mt))])
    });
}

fn open_gametalk(l: &mut Lua) {
    let lib = l.lib_table("luagametalk");
    l.lib_fn(lib, "registerMessageHandler", |l, a| {
        let reg = registry_table(l, GAMETALK);
        let t = Value::Table(reg);
        let channel = a.first().cloned().unwrap_or_default();
        let set = match l.heap.table(reg).get(&channel) {
            Value::Nil => {
                let s = l.create_table();
                l.set_index(&t, channel, s.clone(), None)?;
                s
            }
            s => s,
        };
        l.set_index(&set, a.get(1).cloned().unwrap_or_default(), Value::Bool(true), None)?;
        Ok(Vec::new())
    });
    l.lib_fn(lib, "unregisterMessageHandler", |l, a| {
        let reg = registry_table(l, GAMETALK);
        let t = Value::Table(reg);
        let channel = a.first().cloned().unwrap_or_default();
        let set = l.heap.table(reg).get(&channel);
        if set.is_nil() {
            return Ok(Vec::new());
        }
        l.set_index(&set, a.get(1).cloned().unwrap_or_default(), Value::Nil, None)?;
        let empty = match &set {
            Value::Table(s) => matches!(l.heap.table(*s).next(&Value::Nil), Ok(None)),
            _ => false,
        };
        if empty {
            l.set_index(&t, channel, Value::Nil, None)?;
        }
        Ok(Vec::new())
    });
    // PORT(choice): `sendMessage` sends nothing and `poll` receives nothing: the console's (0x835C4748, 0x835C3DB0)
    // serialise to and pump EA's GameTalk link to a tool PC (0x83578B48) when the game has one; the port has no such
    // link, so no handler is ever called.
    l.lib_fn(lib, "sendMessage", |_, _| Ok(Vec::new()));
    l.lib_fn(lib, "poll", |_, _| Ok(Vec::new()));
}
