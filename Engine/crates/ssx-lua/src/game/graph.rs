use std::cell::RefCell;
use std::rc::Rc;

use super::Binder;
use super::batch::{BatchScript, Guarded};
use super::bindings::Binding;
use super::record::{Hook, Rec, Recorder, world_state_hooked};
use super::{MAX_CONDITION_LEAVES, MAX_CONDITION_SIZE, MAX_CONDITIONS, MAX_SUB_TRANSITION_DEPTH};
use crate::limits::{HostCap, Limit};
use crate::value::Value;
use crate::vm::{Lua, LuaResult};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjId(pub u32);

#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    Nil,
    Bool(bool),
    Num(f64),
    Str(String),
    Obj(ObjId),
    Other(&'static str),
}

impl Arg {
    pub fn str(&self) -> Option<&str> {
        match self {
            Arg::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn num(&self) -> Option<f64> {
        match self {
            Arg::Num(n) => Some(*n),
            Arg::Str(s) => crate::number::str2d(s.as_bytes()),
            _ => None,
        }
    }

    pub fn obj(&self) -> Option<ObjId> {
        match self {
            Arg::Obj(o) => Some(*o),
            _ => None,
        }
    }

    pub fn truthy(&self) -> bool {
        !matches!(self, Arg::Nil | Arg::Bool(false))
    }
}

#[derive(Clone, Debug)]
pub struct Call {
    pub binding: &'static Binding,
    pub args: Vec<Arg>,
    pub ret: Option<ObjId>,
    pub script: usize,
}

impl Call {
    pub fn name(&self) -> &'static str {
        self.binding.name
    }

    pub fn arg(&self, i: usize) -> &Arg {
        self.args.get(i - 1).unwrap_or(&Arg::Nil)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Graph {
    pub calls: Vec<Call>,
    pub scripts: Vec<(String, Option<String>)>,
    pub breach: Option<(usize, Limit)>,
}

impl Graph {
    pub fn methods(&self, o: ObjId) -> impl Iterator<Item = &Call> {
        self.calls.iter().filter(move |c| !c.binding.recv.is_empty() && c.args.first() == Some(&Arg::Obj(o)))
    }

    pub fn creator(&self, o: ObjId) -> Option<&Call> {
        self.calls.iter().find(|c| c.ret == Some(o))
    }
}

fn arg(l: &Lua, v: &Value) -> Arg {
    match v {
        Value::Nil => Arg::Nil,
        Value::Bool(b) => Arg::Bool(*b),
        Value::Num(n) => Arg::Num(*n),
        Value::Str(s) => Arg::Str(s.to_str_lossy()),
        Value::UserData(r) => match crate::heap::downcast::<ObjId>(l.heap.userdata(*r)) {
            Some(o) => Arg::Obj(*o),
            None => Arg::Other("userdata"),
        },
        other => Arg::Other(other.type_name()),
    }
}

#[derive(Clone, Copy)]
enum Made {
    Condition(u64),
    Transition(u32),
    Other,
}

#[derive(Default)]
struct Caps {
    conditions: usize,
    leaves: u64,
    objects: std::collections::HashMap<ObjId, Made>,
}

impl Caps {
    fn made(&mut self, o: ObjId, m: Made) {
        if !matches!(m, Made::Other) {
            self.objects.insert(o, m);
        }
    }

    fn check(&mut self, l: &mut Lua, b: &'static Binding, args: &[Arg]) -> LuaResult<Made> {
        let obj = |i: usize| match args.get(i) {
            Some(Arg::Obj(o)) => Some(*o),
            _ => None,
        };
        let size =
            |objects: &std::collections::HashMap<ObjId, Made>, i: usize| match obj(i).and_then(|o| objects.get(&o)) {
                Some(Made::Condition(n)) => Some(*n),
                _ => None,
            };
        match b.name {
            "AND" | "OR" | "NOT" => {
                let operands = if b.name == "NOT" { 1 } else { 2 };
                let mut total = 0u64;
                for i in 0..operands {
                    // PORT(choice): a combinator of something that is not a condition is refused (`bad argument`);
                    // the console stores the NULL it gets and its test calls through it.
                    let Some(n) = size(&self.objects, i) else {
                        return Err(l.arg_error(i + 1, "condition expected"));
                    };
                    total = total.saturating_add(n);
                }
                self.condition(l, total)
            }
            name if name.ends_with("Condition") && b.recv.is_empty() => self.condition(l, 1),
            "AddTransition" => Ok(Made::Transition(0)),
            "AddSubTransition" => {
                let d = match obj(0).and_then(|o| self.objects.get(&o)) {
                    Some(Made::Transition(d)) => *d + 1,
                    _ => 1,
                };
                if d > MAX_SUB_TRANSITION_DEPTH {
                    return Err(l.breach(Limit::Host(HostCap::SubTransitionDepth)));
                }
                Ok(Made::Transition(d))
            }
            _ => Ok(Made::Other),
        }
    }

    fn condition(&mut self, l: &mut Lua, size: u64) -> LuaResult<Made> {
        self.conditions += 1;
        if self.conditions > MAX_CONDITIONS {
            return Err(l.breach(Limit::Host(HostCap::Conditions)));
        }
        if size > MAX_CONDITION_SIZE {
            return Err(l.breach(Limit::Host(HostCap::ConditionSize)));
        }
        self.leaves += size;
        if self.leaves > MAX_CONDITION_LEAVES {
            return Err(l.breach(Limit::Host(HostCap::ConditionLeaves)));
        }
        Ok(Made::Condition(size))
    }
}

pub fn run_batch_guarded(binder: Binder, scripts: &[BatchScript]) -> Guarded<Graph> {
    super::batch::run_guarded(scripts, |list| {
        let g = run_batch(binder, list, None);
        let breach = g.breach;
        (g, breach)
    })
}

pub fn run_batch(binder: Binder, scripts: &[(String, Vec<u8>)], rec: Option<&Rec>) -> Graph {
    run_batch_with(binder, scripts, rec, &|_| {})
}

pub fn run_batch_with(
    binder: Binder,
    scripts: &[(String, Vec<u8>)],
    rec: Option<&Rec>,
    setup: &dyn Fn(&mut Lua),
) -> Graph {
    let g = Rc::new(RefCell::new(Graph::default()));
    let next = Rc::new(RefCell::new(0u32));
    let caps = Rc::new(RefCell::new(Caps::default()));
    let (hg, hn) = (g.clone(), next.clone());
    let hook: Hook = Rc::new(move |l, b: &'static Binding, a| {
        let args: Vec<Arg> = a.iter().map(|v| arg(l, v)).collect();
        let made = if binder == Binder::StateSets { caps.borrow_mut().check(l, b, &args)? } else { Made::Other };
        let ret = (!b.ret.is_empty() || b.nret > 0).then(|| {
            let mut n = hn.borrow_mut();
            *n += 1;
            ObjId(*n)
        });
        if let Some(o) = ret {
            caps.borrow_mut().made(o, made);
        }
        let mut g = hg.borrow_mut();
        let script = g.scripts.len();
        g.calls.push(Call { binding: b, args, ret, script });
        Ok(ret.map(|o| Box::new(o) as Box<dyn std::any::Any>))
    });
    let own: Rec = Rc::new(RefCell::new(Recorder::default()));
    let mut l = world_state_hooked(binder, rec.unwrap_or(&own), true, Some(hook));
    setup(&mut l);
    for (i, (name, src)) in scripts.iter().enumerate() {
        let r = l.exec(src, name).err();
        let limit = r.as_ref().and_then(crate::vm::LuaError::limit);
        let mut gm = g.borrow_mut();
        gm.scripts.push((name.clone(), r.map(|e| e.message())));
        if let Some(k) = limit {
            gm.breach = Some((i, k));
            break;
        }
    }
    drop(l);
    let Ok(cell) = Rc::try_unwrap(g) else { unreachable!("the Lua state that held the graph is gone") };
    cell.into_inner()
}
