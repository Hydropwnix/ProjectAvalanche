use std::any::Any;
use std::rc::Rc;

use crate::bytecode::{Proto, VarDesc};
use crate::heap::{Cell, Function, Heap, LuaClosure, NativeClosure, NativeFn, Obj, UserData};
use crate::limits::{Limits, Meter};
use crate::table::Table;
use crate::value::{GcRef, Value};

pub const MAXCCALLS: u32 = 200;
pub const MAXCALLS: usize = 20000;
pub const BASIC_CI_SIZE: usize = 8;
// PORT(choice): the host sees at most 4 KiB of an error's text (a notice, a log line); the console prints the whole
// string to its debug output.
pub const MAX_ERROR_TEXT: usize = 4096;
pub const MAXCSTACK: i32 = 0x7FFF;

#[derive(Clone, Debug)]
pub enum LuaError {
    Error(Value),
    Yield(Vec<Value>),
    Limit(crate::limits::Limit),
}

impl LuaError {
    pub fn message(&self) -> String {
        match self {
            LuaError::Error(Value::Str(s)) => {
                let b = s.bytes();
                let mut t = String::from_utf8_lossy(&b[..b.len().min(MAX_ERROR_TEXT)]).into_owned();
                if t.len() > MAX_ERROR_TEXT {
                    t.truncate(t.floor_char_boundary(MAX_ERROR_TEXT));
                }
                t
            }
            LuaError::Error(Value::Num(n)) => crate::number::tostring(*n),
            LuaError::Error(v) => format!("(error object is a {} value)", v.type_name()),
            LuaError::Yield(_) => "attempt to yield across metamethod/C-call boundary".into(),
            LuaError::Limit(k) => format!("script stopped: its {} limit is used up", k.text()),
        }
    }

    pub fn limit(&self) -> Option<crate::limits::Limit> {
        match self {
            LuaError::Limit(k) => Some(*k),
            _ => None,
        }
    }
}

impl std::fmt::Display for LuaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for LuaError {}

pub type LuaResult<T> = Result<T, LuaError>;

// PORT(choice): a state keeps its first 1 000 `print` lines of at most 4 KiB each (the disc's world scripts print
// nothing); the console writes every line to its debug output.
pub const MAX_PRINTED: usize = 1000;

pub type FileReader = Rc<dyn Fn(&str) -> Option<Vec<u8>>>;

pub struct Frame {
    pub func: GcRef,
    pub lua: bool,
    pub pc: usize,
    pub base: usize,
    pub varargs: Vec<Value>,
    pub ret: usize,
    pub results: i32,
    pub boundary: bool,
    pub tail: bool,
    pub name: Option<VarDesc>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CoStatus {
    Suspended,
    Running,
    Normal,
    Dead,
}

#[derive(Clone, Copy, Debug)]
pub struct Pending {
    pub func: usize,
    pub results: i32,
    pub tail: bool,
}

#[derive(Default)]
pub struct ThreadState {
    pub stack: Vec<Value>,
    pub cells: Vec<Option<Cell>>,
    pub frames: Vec<Frame>,
    pub status: Option<CoStatus>,
    pub multret: usize,
    pub nny: u32,
    pub pending: Option<Pending>,
    pub start: Option<Value>,
    pub size_ci: usize,
}

impl ThreadState {
    pub fn grow_ci(&mut self) -> Result<(), bool> {
        let size = self.size_ci.max(BASIC_CI_SIZE);
        if self.frames.len() + 1 < size {
            self.size_ci = size;
            return Ok(());
        }
        if size > MAXCALLS {
            return Err(false);
        }
        self.size_ci = size * 2;
        if self.size_ci > MAXCALLS {
            return Err(true);
        }
        Ok(())
    }

    pub fn restore_ci(&mut self) {
        if self.size_ci > MAXCALLS && self.frames.len() + 1 < MAXCALLS {
            self.size_ci = MAXCALLS;
        }
    }
}

impl ThreadState {
    pub fn for_each_ref(&self, f: &mut impl FnMut(&Value)) {
        self.stack.iter().for_each(&mut *f);
        for c in self.cells.iter().flatten() {
            f(&c.borrow());
        }
        for fr in &self.frames {
            f(&Value::Func(fr.func));
            fr.varargs.iter().for_each(&mut *f);
        }
        if let Some(s) = &self.start {
            f(s);
        }
    }
}

pub struct Lua {
    pub heap: Heap,
    pub th: ThreadState,
    pub cur: GcRef,
    pub main: GcRef,
    pub globals: GcRef,
    pub registry: GcRef,
    pub type_meta: Vec<(&'static str, GcRef)>,
    resumers: Vec<GcRef>,
    pub ccalls: u32,
    pinned: Vec<Value>,
    pub host: Option<Box<dyn Any>>,
    pub limits: Limits,
    pub meter: Meter,
    pub printed: Vec<String>,
    pub printed_dropped: u64,
    pub file_reader: Option<FileReader>,
    pub gc_stopped: bool,
    // PORT(choice): each state draws from a generator of its own, seeded 1 as the C runtime's `holdrand` starts
    // (0x823553A4); the console's `rand` 0x833DA9D8 keeps one per thread, shared with its other callers 0x82A5F4F0
    // (1 draw) and 0x82A74038 (64 draws), so its draws depend on what ran on that thread before. No disc script calls
    // `math.random`.
    pub rand: crate::stdlib::math::CRand,
}

impl Default for Lua {
    fn default() -> Self {
        Self::new()
    }
}

impl Lua {
    pub fn new() -> Lua {
        let mut heap = Heap::default();
        heap.threshold = 10_000;
        let main = heap.alloc(Obj::Thread(Box::default()));
        let globals = heap.alloc(Obj::Table(Table::new(0, 0)));
        let registry = heap.alloc(Obj::Table(Table::new(0, 0)));
        let th = ThreadState { status: Some(CoStatus::Running), ..Default::default() };
        Lua {
            heap,
            th,
            cur: main,
            main,
            globals,
            registry,
            type_meta: Vec::new(),
            resumers: Vec::new(),
            ccalls: 0,
            pinned: Vec::new(),
            host: None,
            limits: Limits::SANDBOX,
            meter: Meter::default(),
            printed: Vec::new(),
            printed_dropped: 0,
            file_reader: None,
            gc_stopped: false,
            rand: crate::stdlib::math::CRand(1),
        }
    }

    pub fn pin(&mut self, v: Value) {
        if v.gc().is_some() {
            self.pinned.push(v);
        }
    }

    pub fn unpin_all(&mut self) {
        self.pinned.clear();
    }

    pub fn collect_garbage(&mut self) -> usize {
        let mut roots = vec![Value::Table(self.globals), Value::Table(self.registry), Value::Thread(self.main)];
        roots.extend(self.type_meta.iter().map(|(_, m)| Value::Table(*m)));
        roots.extend(self.resumers.iter().map(|r| Value::Thread(*r)));
        roots.push(Value::Thread(self.cur));
        roots.extend(self.pinned.iter().cloned());
        self.th.for_each_ref(&mut |v| roots.push(v.clone()));
        let freed = self.heap.collect(&roots);
        let running = self.th.stack.len() * crate::limits::SLOT_BYTES + self.th.frames.len() * 96;
        self.mem_collected(self.heap.live_bytes + running);
        freed
    }

    pub fn maybe_collect(&mut self) -> LuaResult<()> {
        if !self.gc_stopped && (self.heap.debt > self.heap.threshold || self.mem_wants_collect()) {
            self.collect_garbage();
        }
        if self.mem_in_use() > self.limits.memory {
            if !self.gc_stopped {
                self.collect_garbage();
            }
            if self.mem_in_use() > self.limits.memory {
                return Err(self.breach(crate::limits::Limit::Memory));
            }
        }
        Ok(())
    }

    pub(crate) fn note_mem(&mut self, n: usize) {
        self.meter.since = self.meter.since.saturating_add(n);
    }

    pub fn new_table(&mut self, narray: usize, nhash: usize) -> GcRef {
        let t = Table::new(narray, nhash);
        self.note_mem(t.bytes());
        self.heap.alloc(Obj::Table(t))
    }

    pub fn create_table(&mut self) -> Value {
        Value::Table(self.new_table(0, 0))
    }

    pub fn create_function(
        &mut self,
        name: &str,
        f: impl Fn(&mut Lua, &[Value]) -> LuaResult<Vec<Value>> + 'static,
    ) -> Value {
        self.create_function_with(name, Rc::new(f), Vec::new())
    }

    pub fn create_function_with(&mut self, name: &str, f: NativeFn, upvals: Vec<Value>) -> Value {
        let c = Obj::Func(Function::Native(NativeClosure { name: name.into(), f, upvals, env: self.globals }));
        self.note_mem(c.bytes());
        Value::Func(self.heap.alloc(c))
    }

    pub fn create_userdata(&mut self, data: Box<dyn Any>, meta: Option<GcRef>) -> Value {
        let u = Obj::UserData(UserData { data, meta, env: None });
        self.note_mem(u.bytes());
        Value::UserData(self.heap.alloc(u))
    }

    pub fn new_closure(&mut self, proto: Rc<Proto>, upvals: Vec<Cell>, env: GcRef) -> Value {
        let c = Obj::Func(Function::Lua(LuaClosure { proto, upvals, env }));
        self.note_mem(c.bytes());
        Value::Func(self.heap.alloc(c))
    }

    pub fn set_global(&mut self, name: &str, v: Value) {
        let g = self.globals;
        let _ = self.heap.table_mut(g).set(Value::str(name), v);
    }

    pub fn get_global(&self, name: &str) -> Value {
        self.heap.table(self.globals).get_str(name)
    }

    pub fn register(&mut self, name: &str, f: impl Fn(&mut Lua, &[Value]) -> LuaResult<Vec<Value>> + 'static) {
        let v = self.create_function(name, f);
        self.set_global(name, v);
    }

    pub fn raw_get(&self, t: GcRef, k: &Value) -> Value {
        self.heap.table(t).get(k)
    }

    pub fn raw_set(&mut self, t: GcRef, k: Value, v: Value) -> LuaResult<()> {
        let tab = self.heap.table_mut(t);
        let before = tab.bytes();
        let r = tab.set(k, v);
        let after = tab.bytes();
        r.map_err(|e| match e {
            crate::table::KeyError::Nil => self.rt_error("table index is nil"),
            crate::table::KeyError::NaN => self.rt_error("table index is NaN"),
        })?;
        if after > before {
            self.charge_mem(after - before)?;
        }
        Ok(())
    }

    pub fn upvalue(&self, i: usize) -> Value {
        match self.th.frames.last() {
            Some(fr) if !fr.lua => match self.heap.func(fr.func) {
                Function::Native(c) => c.upvals.get(i).cloned().unwrap_or_default(),
                Function::Lua(_) => Value::Nil,
            },
            _ => Value::Nil,
        }
    }

    pub fn metatable(&self, v: &Value) -> Option<GcRef> {
        match v {
            Value::Table(t) => self.heap.table(*t).meta,
            Value::UserData(u) => self.heap.userdata(*u).meta,
            _ => {
                let tn = v.type_name();
                self.type_meta.iter().find(|(n, _)| *n == tn).map(|(_, m)| *m)
            }
        }
    }

    pub fn metamethod(&self, v: &Value, event: &str) -> Value {
        match self.metatable(v) {
            Some(m) => self.heap.table(m).get_str(event),
            None => Value::Nil,
        }
    }

    pub fn where_(&self, level: usize) -> String {
        let mut n = 0;
        for fr in self.th.frames.iter().rev() {
            n += 1;
            if n == level {
                if !fr.lua {
                    return String::new();
                }
                if let Function::Lua(c) = self.heap.func(fr.func) {
                    let line = c.proto.lines.get(fr.pc.saturating_sub(1)).copied().unwrap_or(0);
                    return format!("{}:{}: ", crate::parser::chunkid(&c.proto.source), line);
                }
            }
        }
        String::new()
    }

    pub fn rt_error(&self, msg: &str) -> LuaError {
        let level = if self.th.frames.last().is_some_and(|f| !f.lua) { 2 } else { 1 };
        LuaError::Error(Value::str(&format!("{}{}", self.where_(level), msg)))
    }

    fn native_name(&self) -> (String, bool) {
        match self.th.frames.last().and_then(|f| f.name.as_ref()) {
            Some(VarDesc::Method(n)) => (n.to_str_lossy(), true),
            Some(d) => (d.name().to_str_lossy(), false),
            None => ("?".into(), false),
        }
    }

    pub fn arg_error(&self, narg: usize, msg: &str) -> LuaError {
        let (name, method) = self.native_name();
        if method {
            if narg == 1 {
                return self.rt_error(&format!("calling '{name}' on bad self ({msg})"));
            }
            return self.rt_error(&format!("bad argument #{} to '{name}' ({msg})", narg - 1));
        }
        self.rt_error(&format!("bad argument #{narg} to '{name}' ({msg})"))
    }

    pub fn new_thread(&mut self, body: Value) -> GcRef {
        let st = Obj::Thread(Box::new(ThreadState {
            status: Some(CoStatus::Suspended),
            start: Some(body),
            ..Default::default()
        }));
        self.note_mem(st.bytes());
        self.heap.alloc(st)
    }

    pub fn is_main(&self) -> bool {
        self.cur == self.main
    }

    pub(crate) fn push_resumer(&mut self, r: GcRef) {
        self.resumers.push(r);
    }

    pub(crate) fn pop_resumer(&mut self) -> Option<GcRef> {
        self.resumers.pop()
    }
}
