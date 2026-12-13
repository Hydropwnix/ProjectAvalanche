use std::sync::Arc;

use super::FrontScripts;
use crate::game::nav::Nav;

const NAV: &str = r#"
local P = {}
function P:new()
  local o = { interpreter = { actions = {}, configuration = {} } }
  function o.interpreter:setConfiguration(c, env) self.configuration = c end
  setmetatable(o, self) self.__index = self
  return o
end
function P:addAction(name, h)
  local i = self.interpreter
  i.actions[name] = function(c, ...) h(i, c, name, ...) end
end
function P:load(file, dir) self.stateChart = loadjsonfile(file) end
local function run(self, acts, k, i)
  i = i or 1
  local a = acts[i]
  if a == nil then return k() end
  local h = self.interpreter.actions[a[1]]
  local c = function() run(self, acts, k, i + 1) end
  if h then h(c, unpack(a[2] or {})) else c() end
end
function P:enter(st, k) table.insert(self.interpreter.configuration, st) run(self, st.onEnter or {}, k) end
function P:start(done)
  self:enter(self.stateChart, function() self:enter(self.stateChart.states[1], function() done() end) end)
end
function P:event(done, e)
  if e == "boom" then error("boom") end
  local cfg = self.interpreter.configuration
  local leaf = cfg[#cfg]
  for _, t in ipairs(leaf.transitions or {}) do
    if t.event == e then
      table.remove(cfg)
      return run(self, leaf.onExit or {}, function()
        for _, s in ipairs(self.stateChart.states) do
          if s.name == t.targets[1] then return self:enter(s, done) end
        end
      end)
    end
  end
  done()
end
nav = P
return P
"#;

fn scripts() -> Arc<FrontScripts> {
    Arc::new(FrontScripts::of(&[
        ("data/common/fe/lua/nav/harelnav.lua", "require 'nav' return nav:new()"),
        ("data/common/fe/lua/packages/nav.lua", NAV),
    ]))
}

fn chart() -> serde_json::Value {
    serde_json::json!({"name": "root", "states": [
        {"name": "A", "onEnter": [["loadView", ["a"]]], "onExit": [["unloadView", ["a"]]],
         "transitions": [{"event": "go", "targets": ["B"]}, {"event": "boom", "targets": ["B"]}]},
        {"name": "B", "onEnter": [["loadView", ["b"]]], "transitions": [{"event": "back", "targets": ["A"]}]}]})
}

fn names(v: Vec<super::Action>) -> Vec<String> {
    v.into_iter().map(|a| a.to_string()).collect()
}

#[test]
fn the_scripts_run_the_chart() {
    let mut n = Nav::from_json(&chart()).unwrap();
    n.use_scripts(Some(scripts())).unwrap();
    n.raise("go");
    assert_eq!(n.next_action().map(|a| a.to_string()), Some("loadView(a)".into()));
    assert!(n.lua_runs() && n.busy());
    assert_eq!(n.next_action(), None, "waits for the continuation");
    n.complete();
    assert_eq!(names(n.run()), ["unloadView(a)", "loadView(b)"]);
    assert_eq!(n.configuration(), ["root", "B"]);
    assert!(n.idle() && n.is_active("B") && n.take_breach().is_none());
    n.raise("back");
    assert_eq!(names(n.run()), ["loadView(a)"]);
    assert_eq!(n.active_leaves(), ["A"]);
}

#[test]
fn a_breach_hands_the_chart_to_the_ports_interpreter() {
    let mut n = Nav::from_json(&chart()).unwrap();
    n.use_scripts(Some(scripts())).unwrap();
    assert_eq!(names(n.run()), ["loadView(a)"]);
    n.raise("boom");
    assert!(!n.lua_runs() && n.scripts().is_none());
    let line = n.take_breach().expect("told");
    assert!(line.contains("boom") && line.contains("the port's interpreter goes on"), "{line}");
    assert_eq!(n.take_breach(), None);
    assert_eq!(names(n.run()), ["unloadView(a)", "loadView(b)"], "boom raised again in the port's interpreter");
    assert!(n.is_active("B") && n.idle());
}

#[test]
fn a_new_chart_and_no_scripts_between_events() {
    let mut n = Nav::from_json(&chart()).unwrap();
    n.use_scripts(Some(scripts())).unwrap();
    n.run();
    let mut more = chart();
    more["states"].as_array_mut().unwrap().push(serde_json::json!({"name": "C", "onEnter": [["loadView", ["c"]]]}));
    more["states"][0]["transitions"].as_array_mut().unwrap().push(serde_json::json!({"event": "c", "targets": ["C"]}));
    n.rebase(&Nav::from_json(&more).unwrap()).unwrap();
    assert!(n.lua_runs() && n.is_active("A"));
    n.raise("c");
    assert_eq!(names(n.run()), ["unloadView(a)", "loadView(c)"]);
    assert_eq!(n.configuration(), ["root", "C"]);
    n.use_scripts(None).unwrap();
    assert!(!n.lua_runs() && n.is_active("C"));
    n.set_configuration(&["A".to_string()]).unwrap();
    n.raise("go");
    assert_eq!(names(n.run()), ["unloadView(a)", "loadView(b)"]);
}
