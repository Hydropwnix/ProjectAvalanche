mod compile;
pub mod game;
mod runtime;
pub mod stdlib;

pub use compile::{ast, bytecode, compiler, lexer, parser};
pub use runtime::{exec, heap, limits, meta, number, table, value, vm};

#[cfg(test)]
mod sandbox_tests;
#[cfg(test)]
mod tests;

use std::rc::Rc;

pub use limits::{HostCap, Limit, Limits};
pub use value::{GcRef, Str, Value};
pub use vm::{Lua, LuaError, LuaResult};

impl Lua {
    pub fn load(&mut self, src: &[u8], chunkname: &str) -> LuaResult<Value> {
        if let Some(k) = self.meter.broken {
            return Err(LuaError::Limit(k));
        }
        if src.len() > self.limits.source {
            return Err(self.breach(limits::Limit::Source));
        }
        let body = parser::parse_at(src, chunkname, self.ccalls).map_err(|e| LuaError::Error(Value::str(&e.0)))?;
        let proto = compiler::compile(&body, Rc::from(chunkname));
        drop(body);
        self.charge_code(proto.bytes())?;
        let g = self.globals;
        Ok(self.new_closure(proto, Vec::new(), g))
    }

    pub fn exec(&mut self, src: &[u8], chunkname: &str) -> LuaResult<Vec<Value>> {
        let f = self.load(src, chunkname)?;
        self.call(f, &[])
    }
}
