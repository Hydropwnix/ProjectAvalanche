use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use super::driver::{Driver, HostAction};
use super::thread::{NavThread, Request};
use super::{Files, Json, state};
use crate::limits::{HostCap, Limit};
use crate::vm::Lua;

#[derive(Default)]
struct Mem {
    files: HashMap<String, Vec<u8>>,
    json: HashMap<String, Json>,
}

impl Files for Mem {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.files.get(path).cloned()
    }

    fn json(&self, path: &str) -> Option<Result<Json, String>> {
        match path {
            "bad.json" => Some(Err("expected value at line 1 column 1".into())),
            "top.json" => Some(Ok(Json::Num(1.0))),
            _ => self.json.get(path).cloned().map(Ok),
        }
    }
}

fn s(v: &str) -> Json {
    Json::Str(v.into())
}

fn obj(m: &[(&str, Json)]) -> Json {
    Json::Object(m.iter().map(|(k, v)| (k.to_string(), v.clone())).collect())
}

fn run(l: &mut Lua, src: &str) -> Vec<String> {
    let r = l.exec(src.as_bytes(), "=t").unwrap_or_else(|e| panic!("{src}: {e}"));
    r.iter().map(|v| l.default_tostring(v)).collect()
}

fn mem(files: &[(&str, &str)]) -> Mem {
    Mem { files: files.iter().map(|(k, v)| (k.to_string(), v.as_bytes().to_vec())).collect(), ..Mem::default() }
}

#[test]
fn the_host_functions_are_the_games() {
    let files = mem(&[("a.lua", "return 1, 2"), ("bad.lua", "x = = 1")]);
    let mut l = state(Rc::new(files), "lib/?.lua");
    assert_eq!(run(&mut l, "return dofile('a.lua')"), ["1", "2"]);
    assert_eq!(
        run(&mut l, "local f, e = loadfile('bad.lua') return f, e"),
        ["nil", "[string \"bad.lua\"]:1: unexpected symbol near '='"]
    );
    let e = l.exec(b"loadfile('none.lua')", "=t").unwrap_err().message();
    assert_eq!(e, "t:1: Could not find 'none.lua'");
    let e = l.exec(b"return loadfile()", "=t").unwrap_err().message();
    assert_eq!(e, "t:1: Could not find '(null)'");
    assert_eq!(run(&mut l, "return assert(false, 'no', 3)"), ["3"]);
    assert_eq!(run(&mut l, "return assert() == assert"), ["true"]);
    let e = l.exec(b"dofile('bad.lua')", "=t").unwrap_err().message();
    assert!(e.contains("attempt to call a string value"), "{e}");
    assert_eq!(run(&mut l, "return select('#', print('x')), select('#', logtelemetry('nav', 'x', 1))"), ["0", "0"]);
}

#[test]
fn require_reaches_packages_through_the_host_loader() {
    let files = mem(&[("lib/m.lua", "return {x = 7}"), ("lib/a/b.lua", "return 'ab'"), ("lib/bad.lua", "x = = 1")]);
    let mut l = state(Rc::new(files), "lib/?.lua");
    assert_eq!(run(&mut l, "return require('m').x, require('a.b')"), ["7", "ab"]);
    let e = l.exec(b"require 'bad'", "=t").unwrap_err().message();
    assert!(e.contains("module 'bad' not found:") && e.contains("unexpected symbol"), "{e}");
    let e = l.exec(b"require 'none'", "=t").unwrap_err().message();
    assert!(e.contains("no file 'lib/none.lua'"), "{e}");
}

#[test]
fn loadjsonfile_builds_the_handlers_tables() {
    let mut files = Mem::default();
    let arr = Json::Array(vec![s("a"), Json::Null, Json::Num(2.5), Json::Bool(true)]);
    files.json.insert("c.nav".into(), obj(&[("name", s("root")), ("list", arr), ("none", Json::Null)]));
    let mut l = state(Rc::new(files), "lib/?.lua");
    let src = "local t = loadjsonfile('c.nav') return t.name, t.list[1], t.list[2], t.list[3], t.list[4], #t.list, \
               t.none, next(t, nil) ~= nil";
    assert_eq!(run(&mut l, src), ["root", "a", "nil", "2.5", "true", "4", "nil", "true"]);
    for (file, msg) in [
        ("x.nav", "t:1: Could not find 'x.nav'"),
        ("bad.json", "t:1: 'bad.json': expected value at line 1 column 1"),
        ("top.json", "t:1: 'top.json': not a JSON object or array"),
    ] {
        assert_eq!(l.exec(format!("loadjsonfile('{file}')").as_bytes(), "=t").unwrap_err().message(), msg);
    }
}

#[test]
fn the_nav_libraries() {
    let mut l = state(Rc::new(Mem::default()), "lib/?.lua");
    super::open_nav_libs(&mut l);
    let src = "local w = luastopwatch.new() local a = w:isRunning() w:start() local b = w:isRunning() w:stop() \
               local t = w:getElapsedTime() w:restart() local c = w:isRunning() w:reset() \
               return a, b, t >= 0, c, w:isRunning(), w:getElapsedTime()";
    assert_eq!(run(&mut l, src), ["false", "true", "true", "true", "false", "0"]);
    let e = l.exec(b"luastopwatch.new().start({})", "=t").unwrap_err().message();
    assert_eq!(e, "t:1: bad argument #1 to 'start' (Luastopwatch expected, got table)");
    let src = "local f = function() end luagametalk.registerMessageHandler('UXNav', f) \
               luagametalk.sendMessage('tool.pc', 'UXNav', {1}) luagametalk.poll() \
               luagametalk.unregisterMessageHandler('UXNav', f) luagametalk.unregisterMessageHandler('none', f) \
               return 1";
    assert_eq!(run(&mut l, src), ["1"]);
    assert!(l.exec(b"luagametalk.registerMessageHandler(nil, 1)", "=t").is_err(), "a nil channel is an index error");
}

const NAV: &str = r#"
local P = {}
function P:new()
  local o = { interpreter = { actions = {}, configuration = {} } }
  function o.interpreter:setConfiguration(c, env) self.configuration = c self.env = env end
  setmetatable(o, self) self.__index = self
  return o
end
function P:addAction(name, h)
  local i = self.interpreter
  i.actions[name] = function(c, ...) h(i, c, name, ...) end
end
function P:load(file, dir) self.stateChart = loadjsonfile(file) self.dir = dir end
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
  if e == "spin" then while true do end end
  if e == "hoard" then hoard = hoard or {} hoard[#hoard + 1] = string.rep("x", 4194304 + #hoard) return done() end
  local load = self.interpreter.actions.loadView
  if e == "flood" then for i = 1, 2000 do load(function() end, "v") end return done() end
  if e == "wide" then local w = string.rep("w", 65536) for i = 1, 20 do load(function() end, w) end return done() end
  if e == "copies" then
    local c = self.interpreter.configuration
    local name = string.rep("n", 1048576)
    local st = { name = name }
    for i = 1, 50000 do c[i] = st end
    return done()
  end
  local cfg = self.interpreter.configuration
  local leaving = table.remove(cfg)
  run(self, leaving.onExit or {}, function()
    for _, s in ipairs(self.stateChart.states) do
      if s.name == e then return self:enter(s, done) end
    end
    done()
  end)
end
nav = P
return P
"#;

fn act(name: &str, args: &[&str]) -> Json {
    Json::Array(vec![s(name), Json::Array(args.iter().map(|a| s(a)).collect())])
}

fn nav_files() -> Mem {
    let mut m = mem(&[
        (super::HARELNAV, "require 'nav' local n = nav:new() return n"),
        ("data\\common\\fe\\lua\\packages/nav.lua", NAV),
    ]);
    let a = obj(&[
        ("name", s("A")),
        ("onEnter", Json::Array(vec![act("loadView", &["a"]), act("print", &["x"])])),
        ("onExit", Json::Array(vec![act("unloadView", &["a"])])),
    ]);
    let b = obj(&[("name", s("B")), ("onEnter", Json::Array(vec![act("loadView", &["b"])]))]);
    m.json.insert(super::CHART.into(), obj(&[("name", s("root")), ("states", Json::Array(vec![a, b]))]));
    m
}

fn h(name: &str, arg: &str) -> HostAction {
    HostAction { name: name.into(), args: vec![arg.into()] }
}

#[test]
fn the_driver_hands_actions_and_waits_for_their_continuations() {
    let names = ["loadView".to_string(), "unloadView".to_string()];
    let mut d = Driver::new(Rc::new(nav_files()), &names).expect("driver");
    let st = d.start().unwrap();
    assert_eq!((st.handed, st.done), (vec![h("loadView", "a")], 0));
    assert_eq!(d.waiting(), 1);
    let st = d.complete().unwrap();
    assert_eq!((st.handed.len(), st.done), (0, 1), "print is no host action: it went on at once");
    assert_eq!(d.configuration().unwrap(), ["root", "A"]);
    let st = d.event("B").unwrap();
    assert_eq!(st.handed, [h("unloadView", "a")]);
    assert_eq!(d.complete().unwrap().handed, [h("loadView", "b")]);
    assert_eq!(d.complete().unwrap().done, 1);
    assert_eq!(d.configuration().unwrap(), ["root", "B"]);
    d.set_configuration(&["A".to_string(), "root".to_string()]).unwrap();
    assert_eq!(d.configuration().unwrap(), ["root", "A"]);
    assert!(d.set_configuration(&["Z".to_string()]).is_err());
}

#[test]
fn errors_and_limits_are_breaches_and_end_the_thread() {
    let names = vec!["loadView".to_string(), "unloadView".to_string()];
    let mut d = Driver::new(Rc::new(nav_files()), &names).expect("driver");
    d.start().unwrap();
    d.complete().unwrap();
    let b = d.event("boom").unwrap_err();
    assert_eq!((b.limit, b.message.contains("boom")), (None, true), "{b:?}");
    let mut d = Driver::new(Rc::new(nav_files()), &names).expect("driver");
    let b = d.event("spin").unwrap_err();
    assert_eq!(b.limit, Some(Limit::CallWork));
    let mut d = Driver::new(Rc::new(nav_files()), &names).expect("driver");
    let kept = (1..=8).find_map(|i| d.event("hoard").err().map(|b| (i, b))).expect("a breach");
    assert_eq!((kept.0, kept.1.limit), (4, Some(Limit::Memory)), "{kept:?}");
    let (mut t, first) = NavThread::spawn(Arc::new(nav_files()), names).expect("thread");
    assert!(first.step.is_ok());
    let r = t.call(Request::Start);
    assert_eq!(r.step.unwrap().handed, [h("loadView", "a")]);
    assert_eq!(r.waiting, 1);
    let r = t.call(Request::Complete);
    assert_eq!((r.step.unwrap().done, r.configuration.unwrap()), (1, vec!["root".to_string(), "A".to_string()]));
    assert!(t.call(Request::Event("boom".into())).step.is_err());
    assert!(t.call(Request::Event("B".into())).step.is_err(), "the thread has ended");
}

#[test]
fn the_hosts_copies_are_capped() {
    let names = vec!["loadView".to_string(), "unloadView".to_string()];
    let mut d = Driver::new(Rc::new(nav_files()), &names).expect("driver");
    let b = d.event("flood").unwrap_err();
    assert_eq!(b.limit, Some(Limit::Host(HostCap::NavActions)), "{b:?}");
    let mut d = Driver::new(Rc::new(nav_files()), &names).expect("driver");
    let b = d.event("wide").unwrap_err();
    assert_eq!(b.limit, Some(Limit::Host(HostCap::NavActionText)), "{b:?}");
    let mut d = Driver::new(Rc::new(nav_files()), &names).expect("driver");
    d.start().unwrap();
    d.complete().unwrap();
    assert_eq!((d.waiting(), d.waiting_text()), (0, 0));
    d.event("copies").unwrap();
    let config = d.configuration().unwrap();
    assert_eq!((config.len(), config[0].len()), (1, 1 << 20));
}

#[test]
fn a_broken_harelnav_is_a_breach_at_once() {
    let mut f = nav_files();
    f.files.insert(super::HARELNAV.into(), b"return = 1".to_vec());
    let e = Driver::new(Rc::new(f), &[]).err().expect("breach");
    assert!(e.message.contains("attempt to call a string value"), "{e:?}");
    let mut f = nav_files();
    f.json.clear();
    let e = Driver::new(Rc::new(f), &[]).err().expect("breach");
    assert!(e.message.contains("Could not find 'data\\common\\fe\\ssxgame.nav'"), "{e:?}");
    let (_, first) = NavThread::spawn(Arc::new(Mem::default()), Vec::new()).expect("thread");
    assert!(first.step.is_err());
}

#[test]
fn loadfileasync_completes_after_the_call() {
    let mut f = nav_files();
    f.files.insert("x.lua".into(), b"return 5".to_vec());
    f.files.insert("y.lua".into(), b"return = 5".to_vec());
    let start = "function P:start(done) local i = self.interpreter \
                 loadfileasync(function(c, e) i.actions.loadView(function() end, tostring(c())) end, 'x.lua') \
                 loadfileasync(function(c, e) i.actions.loadView(function() end, e) end, 'y.lua') done() end\n";
    let nav = NAV.replace("nav = P\n", &format!("{start}nav = P\n"));
    f.files.insert("data\\common\\fe\\lua\\packages/nav.lua".into(), nav.into_bytes());
    let mut d = Driver::new(Rc::new(f), &["loadView".to_string()]).expect("driver");
    let st = d.start().unwrap();
    assert_eq!(st.done, 1);
    assert_eq!(st.handed, [h("loadView", "5"), h("loadView", "[string \"y.lua\"]:1: unexpected symbol near '='")]);
    assert!(!d.async_pending());
}
