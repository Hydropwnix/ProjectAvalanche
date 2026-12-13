use crate::vm::{Lua, LuaError, LuaResult};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Limit {
    CallWork,
    StateWork,
    Memory,
    Source,
    Host(HostCap),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HostCap {
    BindingCalls,
    Objectives,
    Nodes,
    CombinatorDepth,
    Conditions,
    ConditionSize,
    ConditionLeaves,
    SubTransitionDepth,
    NavActions,
    NavActionText,
}

impl Limit {
    pub fn text(self) -> &'static str {
        match self {
            Limit::CallWork => "call work",
            Limit::StateWork => "batch work",
            Limit::Memory => "memory",
            Limit::Source => "source size",
            Limit::Host(HostCap::BindingCalls) => "binding calls",
            Limit::Host(HostCap::Objectives) => "objectives",
            Limit::Host(HostCap::Nodes) => "objective nodes",
            Limit::Host(HostCap::CombinatorDepth) => "AND / OR / NOT nesting",
            Limit::Host(HostCap::Conditions) => "conditions",
            Limit::Host(HostCap::ConditionSize) => "condition size",
            Limit::Host(HostCap::ConditionLeaves) => "condition leaves",
            Limit::Host(HostCap::SubTransitionDepth) => "sub-transition nesting",
            Limit::Host(HostCap::NavActions) => "actions waiting",
            Limit::Host(HostCap::NavActionText) => "waiting actions' text",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub call_work: u64,
    pub state_work: u64,
    pub memory: usize,
    pub source: usize,
}

impl Limits {
    // PORT(choice): a call from the host may do 2^20 work units, a state over its life (one batch) 2^22, a state may
    // hold 16 MiB, a chunk's source 1 MiB. The disc measured against them (the event sweep's 6 851 world states and
    // 748 animation states, `lua_verify`'s 192): a world call at most 12 820 instructions and a batch 12 821
    // (awards.lua), an animation call 772, a front-end call 15 936 (lua2json); a world state at most 121 362 bytes
    // reachable, an animation state 2 374 766; the largest script 123 307 bytes (awards.lua). The console runs only
    // its own scripts: its Lua allocates from the game's heap and counts no instructions.
    pub const SANDBOX: Limits = Limits { call_work: 1 << 20, state_work: 1 << 22, memory: 16 << 20, source: 1 << 20 };
    pub const NONE: Limits =
        Limits { call_work: u64::MAX, state_work: u64::MAX, memory: usize::MAX, source: usize::MAX };
}

impl Default for Limits {
    fn default() -> Self {
        Limits::SANDBOX
    }
}

#[derive(Debug, Default)]
pub struct Meter {
    pub fuel: u64,
    pub(crate) fuel_start: u64,
    pub(crate) state_used: u64,
    pub(crate) live: usize,
    pub(crate) since: usize,
    pub(crate) code: usize,
    pub(crate) stack_charged: usize,
    pub broken: Option<Limit>,
    pub binding_calls: u64,
}

pub const SLOT_BYTES: usize = 24;
const GC_MIN_STEP: usize = 1 << 20;

const GC_NEAR_STEP_DIV: usize = 8;

impl Lua {
    pub fn fuel(&self) -> u64 {
        self.meter.fuel
    }

    pub fn work_done(&self) -> u64 {
        self.meter.state_used + (self.meter.fuel_start - self.meter.fuel)
    }

    pub fn breach(&mut self, limit: Limit) -> LuaError {
        self.meter.broken.get_or_insert(limit);
        self.meter.fuel = 0;
        LuaError::Limit(limit)
    }

    pub fn out_of_work(&mut self) -> LuaError {
        let state_left = self.limits.state_work.saturating_sub(self.meter.state_used);
        let k = if state_left <= self.limits.call_work { Limit::StateWork } else { Limit::CallWork };
        self.breach(k)
    }

    pub fn charge(&mut self, n: u64) -> LuaResult<()> {
        if self.meter.fuel < n {
            return Err(self.out_of_work());
        }
        self.meter.fuel -= n;
        Ok(())
    }

    #[inline]
    pub(crate) fn step(&mut self) -> LuaResult<()> {
        if self.meter.fuel == 0 {
            return Err(self.out_of_work());
        }
        self.meter.fuel -= 1;
        Ok(())
    }

    pub(crate) fn enter_outer(&mut self) -> Result<(), LuaError> {
        if let Some(k) = self.meter.broken {
            return Err(LuaError::Limit(k));
        }
        if self.ccalls == 0 {
            let state_left = self.limits.state_work.saturating_sub(self.meter.state_used);
            self.meter.fuel = self.limits.call_work.min(state_left);
            self.meter.fuel_start = self.meter.fuel;
        }
        Ok(())
    }

    pub(crate) fn leave_outer(&mut self) {
        if self.ccalls == 0 {
            self.meter.state_used = self.meter.state_used.saturating_add(self.meter.fuel_start - self.meter.fuel);
            self.meter.fuel_start = self.meter.fuel;
        }
    }

    pub fn mem_in_use(&self) -> usize {
        self.meter.live.saturating_add(self.meter.since).saturating_add(self.meter.code)
    }

    pub fn charge_mem(&mut self, n: usize) -> LuaResult<()> {
        if self.mem_in_use().saturating_add(n) > self.limits.memory {
            return Err(self.breach(Limit::Memory));
        }
        self.meter.since += n;
        Ok(())
    }

    pub fn reserve_str(&mut self, n: usize) -> LuaResult<()> {
        self.charge((n / 16) as u64)?;
        if !self.gc_stopped && self.mem_wants_collect() {
            self.collect_garbage();
        }
        self.check_room(n)?;
        self.charge_mem(n)
    }

    pub fn check_room(&mut self, n: usize) -> LuaResult<()> {
        if self.mem_in_use().saturating_add(n) > self.limits.memory {
            if !self.gc_stopped {
                self.collect_garbage();
            }
            if self.mem_in_use().saturating_add(n) > self.limits.memory {
                return Err(self.breach(Limit::Memory));
            }
        }
        Ok(())
    }

    pub(crate) fn charge_stack(&mut self, slots: usize) -> LuaResult<()> {
        if slots > self.meter.stack_charged {
            self.charge_mem((slots - self.meter.stack_charged) * SLOT_BYTES)?;
            self.meter.stack_charged = slots;
        }
        Ok(())
    }

    pub(crate) fn charge_code(&mut self, n: usize) -> LuaResult<()> {
        if self.mem_in_use().saturating_add(n) > self.limits.memory {
            return Err(self.breach(Limit::Memory));
        }
        self.meter.code += n;
        Ok(())
    }

    pub(crate) fn mem_wants_collect(&self) -> bool {
        let m = &self.meter;
        m.since >= m.live.max(GC_MIN_STEP)
            || (self.mem_in_use() > self.limits.memory / 4 * 3 && m.since >= self.limits.memory / GC_NEAR_STEP_DIV)
    }

    pub(crate) fn mem_collected(&mut self, live: usize) {
        self.meter.live = live;
        self.meter.since = 0;
        self.meter.stack_charged = self.th.stack.len();
    }
}
