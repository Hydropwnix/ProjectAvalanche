use crate::limits::Limit;
use crate::value::Value;
use crate::{Lua, LuaError};

fn state() -> Lua {
    let mut l = Lua::new();
    crate::game::open_libs(&mut l, &crate::game::LIBS_ALL);
    l
}

fn world() -> Lua {
    let mut l = Lua::new();
    crate::game::open_libs(&mut l, &crate::game::LIBS_WORLD);
    crate::game::harden(&mut l);
    l
}

fn limit_of(l: &mut Lua, src: &str) -> Option<Limit> {
    match l.exec(src.as_bytes(), "=hostile") {
        Err(LuaError::Limit(k)) => Some(k),
        Err(e) => panic!("an ordinary error, not a limit: {}", e.message()),
        Ok(_) => None,
    }
}

fn printed(l: &Lua) -> String {
    l.printed.join("\n")
}

#[test]
fn runaway_loops_break_the_call_limit_and_no_pcall_catches_it() {
    let mut l = state();
    l.limits.call_work = 100_000;
    let src = "print(pcall(function() while true do end end)) print('after')";
    assert_eq!(limit_of(&mut l, src), Some(Limit::CallWork));
    assert_eq!(printed(&l), "", "nothing after the breach ran");
    for src in [
        "xpcall(function() while true do end end, function(e) print('handled', e) end) print('after')",
        "local co = coroutine.create(function() while true do end end) print(coroutine.resume(co)) print('after')",
        "print(pcall(string.gsub, 'aaa', 'a', function() while true do end end)) print('after')",
        "local t = {3, 2, 1} print(pcall(table.sort, t, function(a, b) while true do end end)) print('after')",
        "print(pcall(setmetatable({}, {__index = function() while true do end end}).x)) print('after')",
    ] {
        let mut l = state();
        l.limits.call_work = 100_000;
        assert_eq!(limit_of(&mut l, src), Some(Limit::CallWork), "{src}");
        assert_eq!(printed(&l), "", "{src}");
    }
}

#[test]
fn a_broken_state_refuses_every_later_call() {
    let mut l = state();
    l.limits.call_work = 10_000;
    assert_eq!(limit_of(&mut l, "while true do end"), Some(Limit::CallWork));
    assert!(matches!(l.exec(b"print(1)", "=later"), Err(LuaError::Limit(Limit::CallWork))));
    let f = l.get_global("print");
    assert!(matches!(l.call(f, &[Value::Num(1.0)]), Err(LuaError::Limit(Limit::CallWork))));
    assert_eq!(printed(&l), "");
}

#[test]
fn error_cannot_forge_a_limit() {
    let mut l = state();
    let msg = LuaError::Limit(Limit::CallWork).message();
    let src = format!("print(pcall(error, {msg:?})) error({msg:?}, 0)");
    match l.exec(src.as_bytes(), "=forge") {
        Err(LuaError::Error(Value::Str(s))) => assert_eq!(s.to_str_lossy(), msg),
        other => panic!("{:?}", other.map(|_| ())),
    }
    assert_eq!(printed(&l), format!("false\t{msg}"));
    assert!(l.exec(b"print('still')", "=next").is_ok());
}

#[test]
fn the_state_limit_counts_every_call() {
    let f = "for i = 1, 10000 do end";
    let mut l = state();
    assert_eq!(limit_of(&mut l, f), None);
    let one = l.work_done();
    assert!(one >= 10_000, "{one}");
    let mut l = state();
    l.limits.call_work = one + one / 2;
    l.limits.state_work = 2 * one + one / 2;
    assert_eq!(limit_of(&mut l, f), None);
    assert_eq!(limit_of(&mut l, f), None);
    assert_eq!(l.work_done(), 2 * one);
    assert_eq!(limit_of(&mut l, f), Some(Limit::StateWork));
}

#[test]
fn natives_pay_for_their_work() {
    for src in [
        "string.find(string.rep('a', 26), string.rep('a?', 26) .. string.rep('a', 26) .. 'b')",
        "string.find(string.rep('a', 2^16), string.rep('.-', 20) .. 'b')",
        "local s = string.rep('a', 2^20) for i = 1, 100 do string.find(s, string.rep('a', 2^12) .. 'b', 1, true) end",
        "local t = {} table.insert(t, -2^31 + 1, 1)",
        "local t = {1, 2, 3} for i = 1, 1e6 do table.sort(t) end",
        "local t = {} for i = 1, 1000 do t[i] = 'x' end for i = 1, 1e5 do table.concat(t) end",
    ] {
        let mut l = state();
        assert_eq!(limit_of(&mut l, src), Some(Limit::CallWork), "{src}");
    }
}

#[test]
fn memory_bombs_break_the_memory_limit() {
    for src in [
        "local t = {} for i = 1, 1e7 do t[i] = i end",
        "local t = {} for i = 1, 1e7 do t['k' .. i] = true end",
        "local s = string.rep('x', 2^30)",
        "local s = 'x' for i = 1, 40 do s = s .. s end",
        "local s = string.rep('x', 2^20) local u = string.gsub(s, 'x', s)",
        "local s = string.rep('x', 2^22) local u = string.format(string.rep('%s', 8), s, s, s, s, s, s, s, s)",
        "local s = string.rep('x', 2^22) local t = {s, s, s, s, s} local u = table.concat(t)",
        "local s = string.rep('x', 2^22) local a, b, c, d, e = string.match(s, '((((.*))))')",
        "local t = {} for i = 1, 1e6 do t[i] = {} end",
        "local t = {} for i = 1, 1e6 do t[i] = function() return i end end",
    ] {
        let mut l = state();
        l.limits.call_work = u64::MAX;
        l.limits.state_work = u64::MAX;
        assert_eq!(limit_of(&mut l, src), Some(Limit::Memory), "{src}");
    }
}

#[test]
fn garbage_does_not_count_against_the_memory_limit() {
    let mut l = state();
    l.limits.call_work = u64::MAX;
    l.limits.state_work = u64::MAX;
    let src = "local keep = string.rep('k', 2^23) \
               for i = 1, 100 do local s = string.rep('x', 2^21) .. i end \
               for i = 1, 40 do local t = {} for j = 1, 1e5 do t[j] = j end end \
               print(#keep)";
    assert_eq!(limit_of(&mut l, src), None);
    assert_eq!(printed(&l), "8388608");
}

#[test]
fn deep_recursion_with_big_frames_counts_its_stack() {
    let locals = (0..190).map(|i| format!("l{i}")).collect::<Vec<_>>().join(", ");
    let src = format!("local function f(n) local {locals} = n return f(n + 1) + 1 end f(1)");
    let mut l = state();
    l.limits.call_work = u64::MAX;
    l.limits.state_work = u64::MAX;
    assert_eq!(limit_of(&mut l, &src), Some(Limit::Memory));
}

#[test]
fn a_source_over_its_limit_is_refused_before_it_is_read() {
    let mut l = state();
    let src = format!("x = 1 --{}", "y".repeat(1 << 20));
    assert!(matches!(l.load(src.as_bytes(), "=big"), Err(LuaError::Limit(Limit::Source))));
    let mut l = state();
    let src = format!("x = 1 --{}", "y".repeat((1 << 20) - 9));
    assert!(l.load(src.as_bytes(), "=fits").is_ok());
}

#[test]
fn the_matcher_stops_at_200_levels() {
    let mut l = state();
    let src = "print(pcall(string.find, string.rep('a', 300), string.rep('a?', 300))) \
               print(string.find(string.rep('a', 150), string.rep('a?', 150)))";
    assert_eq!(limit_of(&mut l, src), None);
    assert_eq!(printed(&l), "false\tpattern too complex\n1\t150");
}

#[test]
fn the_call_depth_is_the_consoles() {
    let mut l = state();
    let src = "local n = 0 local function f() n = n + 1 return f() + 0 end \
               print(pcall(f)) print(n) n = 0 print(pcall(f)) print(n)";
    assert_eq!(limit_of(&mut l, src), None);
    assert_eq!(printed(&l), "false\thostile:1: stack overflow\n16381\nfalse\thostile:1: stack overflow\n19997");
}

#[test]
fn string_byte_checks_the_stack_as_the_console() {
    let mut l = state();
    let src = "print(pcall(string.byte, string.rep('x', 40000), 1, -1)) print(select('#', string.byte(string.rep('x', 30000), 1, -1)))";
    assert_eq!(limit_of(&mut l, src), None);
    assert_eq!(printed(&l), "false\tstack overflow (string slice too long)\n30000");
}

#[test]
fn every_state_draws_its_own_numbers_from_seed_1() {
    for _ in 0..2 {
        let mut l = state();
        assert_eq!(limit_of(&mut l, "print(math.random(1000), math.random(1000), math.random(1000))"), None);
        assert_eq!(printed(&l), "2\t564\t194");
    }
}

#[test]
fn a_world_state_has_no_loaders_environments_collector_or_os() {
    let mut l = world();
    let names = crate::game::UNSAFE_GLOBALS.iter().map(|n| format!("type({n})")).collect::<Vec<_>>().join(", ");
    let src = format!("print({names}) print(type(string.dump), type(('').dump))");
    assert_eq!(limit_of(&mut l, &src), None);
    let nils = vec!["nil"; crate::game::UNSAFE_GLOBALS.len()].join("\t");
    assert_eq!(printed(&l), format!("{nils}\nnil\tnil"));
}

#[test]
fn an_animation_state_has_no_debug_library() {
    let mut l = Lua::new();
    crate::game::open_libs(&mut l, &crate::game::LIBS_ANIM);
    crate::game::harden(&mut l);
    l.limits = crate::game::ANIM_LIMITS;
    let src = "print(type(debug), type(math.abs), type(string.format), type(table.getn))";
    assert_eq!(limit_of(&mut l, src), None);
    assert_eq!(printed(&l), "nil\tfunction\tfunction\tfunction");
    let Value::Table(loaded) = l.heap.table(l.registry).get_str("_LOADED") else { panic!("no _LOADED") };
    assert!(l.heap.table(loaded).get_str("debug").is_nil());
}

#[test]
fn print_keeps_1000_lines_of_4_kib() {
    let mut l = world();
    assert_eq!(limit_of(&mut l, "for i = 1, 1500 do print(i) end print(string.rep('x', 10000))"), None);
    assert_eq!(l.printed.len(), crate::vm::MAX_PRINTED);
    assert_eq!(l.printed_dropped, 501);
    let mut l = world();
    assert_eq!(limit_of(&mut l, "print(string.rep('x', 10000), 'y')"), None);
    assert_eq!(l.printed[0].len(), crate::vm::MAX_ERROR_TEXT);
}

#[test]
fn the_host_sees_at_most_4_kib_of_an_error() {
    let mut l = state();
    let e = l.exec(b"error(string.rep('\xc3\xa9', 5000))", "=big").unwrap_err();
    let m = e.message();
    assert!(m.len() <= crate::vm::MAX_ERROR_TEXT && m.len() > 4000, "{}", m.len());
}

#[test]
fn chunk_names_with_multibyte_text_do_not_panic() {
    let mut l = state();
    let name = "\u{e9}".repeat(40);
    let src = format!("print(loadstring('x = = 1', {name:?}))");
    assert_eq!(limit_of(&mut l, &src), None);
    assert!(printed(&l).starts_with("nil\t[string \""), "{}", printed(&l));
}

#[test]
fn the_deepest_nesting_fits_half_the_scripting_thread() {
    let parens = format!("local x = {}1{}", "(".repeat(190), ")".repeat(190));
    let tables = format!("local x = {}1{}", "{".repeat(190), "}".repeat(190));
    let funcs = format!("{}local x = 1{}", "local function f() ".repeat(190), " end".repeat(190));
    let scripts: Vec<String> = [
        "local t = setmetatable({}, {__index = function(t, k) return t[k] end}) print(pcall(function() return t.x end))",
        "local function f() return pcall(f) end print(select('#', f()))",
        "local s = setmetatable({}, {__concat = function(a, b) return a .. b end}) print(pcall(function() return s .. 'x' end))",
        "local function cmp(a, b) table.sort({3, 2, 1}, cmp) return a < b end print(pcall(table.sort, {3, 2, 1}, cmp))",
        "local function r(m) return (string.gsub('ab', '.', r)) end print(pcall(string.gsub, 'ab', '.', r))",
        "local o = setmetatable({}, {__tostring = function(o) return tostring(o) end}) print(pcall(tostring, o))",
        "local function c() return coroutine.wrap(c)() end print(pcall(c))",
        "local t = setmetatable({}, {__newindex = function(t, k, v) t[k] = v end}) print(pcall(function() t.x = 1 end))",
        "local f = setmetatable({}, {__call = function(f) return f() end}) print(pcall(f))",
        "local t t = setmetatable({}, {__index = function() return (string.gsub('a', '.', t)) end}) \
         print(pcall(string.gsub, 'a', '.', t))",
        "local s, p = string.rep('a', 300), string.rep('a?', 300) local t t = setmetatable({}, {__index = function() \
         pcall(string.find, s, p) return (string.gsub('a', '.', t)) end}) print(pcall(string.gsub, 'a', '.', t))",
        "local function h(e) return e end local function f() return xpcall(f, h) end print(select('#', f()))",
        "local function f() table.foreach({1}, f) end print(pcall(f))",
    ]
    .into_iter()
    .map(str::to_string)
    .chain([parens, tables, funcs])
    .collect();
    let run = move || {
        for src in &scripts {
            let mut l = state();
            assert_eq!(limit_of(&mut l, src), None, "{src}");
            assert_eq!(l.printed.len(), usize::from(src.contains("print(")), "{src}");
        }
    };
    let t = std::thread::Builder::new().stack_size(crate::game::batch::SCRIPT_STACK / 2).spawn(run).expect("thread");
    t.join().expect("no overflow");
}
