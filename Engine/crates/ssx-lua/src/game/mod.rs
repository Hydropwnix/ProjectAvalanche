pub mod batch;
pub mod bindings;
pub mod controllers;
pub mod events;
pub mod frontend;
pub mod graph;
pub mod objectives;
pub mod record;
pub mod scene;

use crate::limits::Limits;
use crate::stdlib;
use crate::value::Value;
use crate::vm::Lua;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Binder {
    Objectives,
    StateSets,
    Schemas,
    Scene,
    Badges,
}

impl Binder {
    pub const ALL: [Binder; 5] =
        [Binder::Objectives, Binder::StateSets, Binder::Schemas, Binder::Scene, Binder::Badges];

    pub fn name(self) -> &'static str {
        match self {
            Binder::Objectives => "objectives",
            Binder::StateSets => "state sets",
            Binder::Schemas => "schemas",
            Binder::Scene => "scene",
            Binder::Badges => "badges",
        }
    }

    pub fn register_addr(self) -> u32 {
        match self {
            Binder::Objectives => 0x823E_F800,
            Binder::StateSets => 0x823D_E620,
            Binder::Schemas => 0x823E_5C60,
            Binder::Scene => 0x823E_8A70,
            Binder::Badges => 0x823E_3D50,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lib {
    Base,
    Package,
    Table,
    String,
    Math,
    Os,
    Debug,
}

pub const LIBS_ALL: [Lib; 7] = [Lib::Base, Lib::Package, Lib::Table, Lib::String, Lib::Math, Lib::Os, Lib::Debug];
pub const LIBS_WORLD: [Lib; 5] = [Lib::Base, Lib::Table, Lib::String, Lib::Math, Lib::Os];
pub const LIBS_FRONTEND: [Lib; 5] = [Lib::Base, Lib::Package, Lib::Table, Lib::String, Lib::Math];
pub const LIBS_ANIM: [Lib; 5] = [Lib::Base, Lib::Table, Lib::String, Lib::Math, Lib::Debug];

pub fn open_libs(l: &mut Lua, libs: &[Lib]) {
    for lib in libs {
        match lib {
            Lib::Base => stdlib::base::open(l),
            Lib::Package => stdlib::package::open(l),
            Lib::Table => stdlib::tablib::open(l),
            Lib::String => stdlib::string::open(l),
            Lib::Math => stdlib::math::open(l),
            Lib::Os => stdlib::os::open(l),
            Lib::Debug => stdlib::debug::open(l),
        }
    }
}

// PORT(choice): an animation state has the sandbox's per-call work and memory limits but no limit over its life (it
// runs for the whole ride; the per-frame calls are at most 197 instructions, a top level 772); the console has none.
pub const ANIM_LIMITS: Limits = Limits { state_work: u64::MAX, ..Limits::SANDBOX };

// PORT(choice): what one batch may build through the bindings, over the disc's maxima (the event sweep's 6 851 world
// states and `lua_verify`): 65 536 binding calls (disc 2 783, awards.lua), 4 096 objectives (281) of 4 096 nodes each
// (282), AND / OR / NOT nested 64 deep (12), 4 096 state-set conditions (147) each testing at most 256 leaves when
// expanded (6) and 4 096 leaves over all of them (at most 147 × 6 = 882: what one entity's transitions can test in a
// frame), sub-transitions nested 16 deep (2). The console has no such caps: it runs only its own scripts (a deeper or
// larger build would exhaust its stack or its frame time).
pub const MAX_BINDING_CALLS: u64 = 1 << 16;
pub const MAX_OBJECTIVES: usize = 4096;
pub const MAX_NODES: usize = 4096;
pub const MAX_COMBINATOR_DEPTH: usize = 64;
pub const MAX_CONDITIONS: usize = 4096;
pub const MAX_CONDITION_SIZE: u64 = 256;
pub const MAX_CONDITION_LEAVES: u64 = 4096;
pub const MAX_SUB_TRANSITION_DEPTH: u32 = 16;

pub const UNSAFE_GLOBALS: [&str; 15] = [
    "os",
    "debug",
    "load",
    "loadstring",
    "dofile",
    "loadfile",
    "getfenv",
    "setfenv",
    "collectgarbage",
    "gcinfo",
    "newproxy",
    "coroutine",
    "module",
    "require",
    "package",
];

// PORT(choice): the world and animation states run without the functions listed in `UNSAFE_GLOBALS` and
// `string.dump`: none of the 160 world scripts (a scan of their text, and the event sweep: `string.format` is the
// only library function they call) nor the 15 animation scripts of the 92 `.cba` streams (their text: `math`'s
// `abs`, `acos`, `atan`, `deg`, `exp`, `floor`, `max`, `min`, `pi`, `sqrt`, `string.format`, `table.getn`; no
// `debug`) use them; the console opens the full libraries (world: base, table, string, math, os; animation: base,
// table, string, math, debug).
pub fn harden(l: &mut Lua) {
    for name in UNSAFE_GLOBALS {
        l.set_global(name, Value::Nil);
    }
    if let Value::Table(st) = l.get_global("string") {
        let _ = l.heap.table_mut(st).set(Value::str("dump"), Value::Nil);
    }
    let reg = l.registry;
    if let Value::Table(loaded) = l.heap.table(reg).get_str("_LOADED") {
        for name in ["os", "debug", "coroutine", "package"] {
            let _ = l.heap.table_mut(loaded).set(Value::str(name), Value::Nil);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Role {
    World(Binder),
    FrontEnd,
}

pub fn role(path: &str) -> Role {
    let p = path.replace('\\', "/").to_ascii_lowercase();
    let file = p.rsplit('/').next().unwrap_or(&p);
    if p.contains("/fe/lua/") {
        return Role::FrontEnd;
    }
    if p.contains("gameexplorer/scripts/") || file == "world_entity_controllers_default.lua" {
        return Role::World(Binder::StateSets);
    }
    if file == "world_entity_schemas_default.lua" {
        return Role::World(Binder::Schemas);
    }
    if file == "init_badges.lua" {
        return Role::World(Binder::Badges);
    }
    let avalanche_instances = p.contains("common/avalanche/") && !file.starts_with("avalanche_objective");
    if file == "default_scene.lua" || file.ends_with("instances.lua") || avalanche_instances {
        return Role::World(Binder::Scene);
    }
    Role::World(Binder::Objectives)
}
