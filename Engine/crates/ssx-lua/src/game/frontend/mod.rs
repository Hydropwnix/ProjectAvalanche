pub mod driver;
mod libs;
mod natives;
pub mod thread;

#[cfg(test)]
mod tests;

use std::rc::Rc;

use super::{LIBS_FRONTEND, open_libs};
use crate::limits::Limits;
use crate::value::Value;
use crate::vm::Lua;

pub const PACKAGES: &str = "data\\common\\fe\\lua\\packages/?.lua";
pub const HARELNAV: &str = "data\\common\\fe\\lua\\nav\\harelnav.lua";
pub const CHART: &str = "data\\common\\fe\\ssxgame.nav";
pub const CHART_DIR: &str = "data\\common\\fe";

pub const RUNTIME: [&str; 9] = [
    "nav/harelnav",
    "packages/nav",
    "packages/harel",
    "packages/hareltableparser",
    "packages/harelintrospection",
    "packages/cps",
    "packages/tableutil",
    "packages/remotetable",
    "packages/serializer",
];

pub const LIBRARIES: [&str; 8] = [
    "packages/json",
    "packages/lua2json",
    "packages/navtester",
    "packages/navpathfinder",
    "packages/harelpathfinding",
    "packages/osdkeventhandler",
    "packages/adaptorenums",
    "packages/navmessages",
];

// PORT(choice): the front end's state lives for the session and runs a package's scripts: the sandbox's work per
// call from the host (2^20 units) and memory (16 MiB), no limit over its life. The disc's nav measured against them
// (`ssx-ui`'s `nav_lua_verify`: every state of the chart reached, every event raised at rest, while one runs and while
// the start runs): at most 225 289 units in one request from the host, 1 165 694 bytes in use. The console runs only
// its own scripts: its Lua allocates from the front end's allocator and counts no instructions.
pub const LIMITS: Limits = Limits { state_work: u64::MAX, ..Limits::SANDBOX };

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

pub trait Files {
    fn read(&self, path: &str) -> Option<Vec<u8>>;
    fn json(&self, path: &str) -> Option<Result<Json, String>>;
}

pub fn state(files: Rc<dyn Files>, packages: &str) -> Lua {
    let mut l = Lua::new();
    l.limits = LIMITS;
    open_libs(&mut l, &LIBS_FRONTEND);
    natives::open(&mut l, files, packages);
    l
}

pub fn open_nav_libs(l: &mut Lua) {
    libs::open(l);
}

pub(crate) fn registry_table(l: &mut Lua, key: &str) -> crate::value::GcRef {
    let reg = l.registry;
    if let Value::Table(t) = l.heap.table(reg).get_str(key) {
        return t;
    }
    let t = l.new_table(0, 0);
    let _ = l.heap.table_mut(reg).set(Value::str(key), Value::Table(t));
    t
}
