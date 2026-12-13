use std::sync::Arc;

use super::*;
use crate::game::Binder;
use crate::game::graph::{run_batch, run_batch_guarded};
use crate::game::objectives::binder::{load_batch, load_batch_guarded};
use crate::game::objectives::{Effect, Name, Runner, SetId, World};
use crate::limits::HostCap;

fn graph_breach(binder: Binder, src: &str) -> Option<(usize, Limit)> {
    run_batch(binder, &[("t.lua".into(), src.as_bytes().to_vec())], None).breach
}

fn objectives_breach(src: &str) -> Option<(usize, Limit)> {
    load_batch(Runner::default(), SetId::Level, &[("t.lua".into(), src.as_bytes().to_vec())], NoFx::default(), None)
        .2
        .breach
}

#[derive(Clone, Debug, Default)]
struct NoFx(Vec<String>);

impl World for NoFx {
    fn effect(&mut self, objective: &Name, _e: &Effect) {
        self.0.push(objective.text.to_string());
    }
}

#[test]
fn a_batch_makes_at_most_65536_binding_calls() {
    let src = "for i = 1, 65537 do CreateStateSet('s') end";
    assert_eq!(graph_breach(Binder::StateSets, src), Some((0, Limit::Host(HostCap::BindingCalls))));
    assert_eq!(graph_breach(Binder::StateSets, "for i = 1, 65536 do CreateStateSet('s') end"), None);
}

#[test]
fn state_set_conditions_are_capped_in_number_size_and_operands() {
    let doubling = |n: usize| format!("local c = NamedFlagCondition('f') for i = 1, {n} do c = AND(c, c) end");
    assert_eq!(graph_breach(Binder::StateSets, &doubling(8)), None);
    assert_eq!(graph_breach(Binder::StateSets, &doubling(9)), Some((0, Limit::Host(HostCap::ConditionSize))));
    let many = "for i = 1, 4097 do NamedFlagCondition('f') end";
    assert_eq!(graph_breach(Binder::StateSets, many), Some((0, Limit::Host(HostCap::Conditions))));
    let wide = |n: usize| format!("for k = 1, {n} do {} end", doubling(8));
    assert_eq!(graph_breach(Binder::StateSets, &wide(8)), None);
    assert_eq!(graph_breach(Binder::StateSets, &wide(9)), Some((0, Limit::Host(HostCap::ConditionLeaves))));
    let g = run_batch(
        Binder::StateSets,
        &[("t.lua".into(), b"AND(CreateStateSet('a'), CreateStateSet('b'))".to_vec())],
        None,
    );
    let e = g.scripts[0].1.as_deref().unwrap_or("");
    assert!(e.contains("bad argument #1 to 'AND' (condition expected)"), "{e}");
    assert_eq!(g.calls.iter().filter(|c| c.binding.name == "AND").count(), 0);
}

#[test]
fn sub_transitions_nest_16_deep() {
    let nest = |n: usize| {
        format!(
            "local s = CreateStateSet('s'):AddState('a') local t = s:AddTransition('b') \
             for i = 1, {n} do t = t:AddSubTransition('c') end"
        )
    };
    assert_eq!(graph_breach(Binder::StateSets, &nest(16)), None);
    assert_eq!(graph_breach(Binder::StateSets, &nest(17)), Some((0, Limit::Host(HostCap::SubTransitionDepth))));
}

#[test]
fn objectives_are_capped_in_number_nodes_and_nesting() {
    let many = "for i = 1, 4097 do BeginObjective('o' .. i) WAIT_Time(1) EndObjective() end";
    assert_eq!(objectives_breach(many), Some((0, Limit::Host(HostCap::Objectives))));
    let nodes = "BeginObjective('o') for i = 1, 4097 do WAIT_Time(1) end EndObjective()";
    assert_eq!(objectives_breach(nodes), Some((0, Limit::Host(HostCap::Nodes))));
    let left =
        |n: usize| format!("BeginObjective('o') WAIT_Time(1) for i = 1, {n} do AND() WAIT_Time(1) end EndObjective()");
    assert_eq!(objectives_breach(&left(63)), None);
    assert_eq!(objectives_breach(&left(64)), Some((0, Limit::Host(HostCap::CombinatorDepth))));
    let runaway = "BeginObjective('o') WAIT_Time(1) for i = 1, 10000 do AND() WAIT_Time(1) end EndObjective()";
    assert_eq!(objectives_breach(runaway), Some((0, Limit::Host(HostCap::CombinatorDepth))));
}

fn over(name: &str, src: &str, disc: &str) -> BatchScript {
    BatchScript {
        name: name.into(),
        source: Arc::from(src.as_bytes()),
        over: Some(Override {
            package: "pack".into(),
            id: format!("ssx:script/{name}"),
            disc: Arc::from(disc.as_bytes()),
        }),
    }
}

#[test]
fn a_breached_graph_batch_runs_again_with_the_disc_script() {
    let disc = BatchScript::disc("a", Arc::from(&b"CreateStateSet('disc')"[..]));
    let scripts = [disc.clone(), over("b", "CreateStateSet('pack') while true do end", "CreateStateSet('b')")];
    let g = run_batch_guarded(Binder::StateSets, &scripts);
    let refusal = Refusal { package: "pack".into(), id: "ssx:script/b".into(), cause: Cause::Limit(Limit::CallWork) };
    assert_eq!(g.refused, vec![refusal]);
    assert_eq!(g.out.breach, None);
    let names: Vec<String> =
        g.out.calls.iter().filter_map(|c| c.args.first().and_then(|a| a.str().map(str::to_string))).collect();
    assert_eq!(names, ["disc", "b"]);
    assert_eq!(g.scripts[1].over, None);
}

#[test]
fn a_breached_objective_batch_leaves_no_effect_on_the_world() {
    let fx = "BeginObjective('pack') IMMEDIATE_LoadPostFXOverlayTexture('t') WAIT_Time(1) EndObjective() \
              local s = '' while true do s = s .. 'x' end";
    let scripts = [over("o", fx, "BeginObjective('disc') WAIT_Time(1) EndObjective()")];
    let g = load_batch_guarded(&Runner::default(), SetId::Level, &scripts, &NoFx::default());
    let (runner, world, report) = &g.out;
    assert_eq!(g.refused.len(), 1);
    assert!(world.0.is_empty(), "{:?}", world.0);
    assert_eq!(report.breach, None);
    let names: Vec<&str> = runner.sets.iter().flatten().map(|o| &*o.name.text).collect();
    assert_eq!(names, ["disc"]);
}

#[test]
fn a_disc_script_that_runs_out_after_an_override_refuses_every_override() {
    let hog = "keep = string.rep('x', 15 * 2^20)";
    let scripts = [
        over("a", hog, "CreateStateSet('a')"),
        over("b", "CreateStateSet('pb')", "CreateStateSet('b')"),
        BatchScript::disc("c", Arc::from(&b"local s = string.rep('y', 2^20) CreateStateSet('c')"[..])),
    ];
    let g = run_batch_guarded(Binder::StateSets, &scripts);
    let refused: Vec<(&str, Cause)> = g.refused.iter().map(|r| (&*r.id, r.cause)).collect();
    let memory = Cause::Limit(Limit::Memory);
    assert_eq!(refused, [("ssx:script/a", memory), ("ssx:script/b", memory)]);
    assert_eq!(g.disc_breach, None);
    assert_eq!(g.out.calls.len(), 3);
}

#[test]
fn at_most_script_threads_batches_run_at_once_and_a_nested_one_runs_in_place() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (now, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
    std::thread::scope(|s| {
        for _ in 0..3 * SCRIPT_THREADS {
            s.spawn(|| {
                on_script_thread(|| {
                    let n = now.fetch_add(1, Ordering::SeqCst) + 1;
                    most.fetch_max(n, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    now.fetch_sub(1, Ordering::SeqCst);
                })
                .expect("a thread")
            });
        }
    });
    assert!(most.load(Ordering::SeqCst) <= SCRIPT_THREADS);
    let names = on_script_thread(|| {
        let outer = std::thread::current().name().map(str::to_string);
        (outer, on_script_thread(|| std::thread::current().name().map(str::to_string)))
    });
    assert_eq!(names, Ok((Some("lua-batch".into()), Ok(Some("lua-batch".into())))));
}

const DEEP: &str = "local s, p, d = string.rep('a', 300), string.rep('a?', 300), 0 \
    local t t = setmetatable({}, {__index = function() d = d + 1 pcall(string.find, s, p) \
    return (string.gsub('a', '.', t)) end}) pcall(string.gsub, 'a', '.', t) CreateStateSet('pack' .. d)";

const SMALL_STACK: usize = 256 << 10;

fn set_names(g: &crate::game::graph::Graph) -> Vec<String> {
    g.calls.iter().filter_map(|c| c.args.first().and_then(|a| a.str().map(str::to_string))).collect()
}

#[test]
fn the_deepest_override_runs_on_a_batch_thread() {
    let scripts = [BatchScript::disc("a", Arc::from(&b"CreateStateSet('disc')"[..])), over("b", DEEP, "")];
    let g = run_batch_guarded(Binder::StateSets, &scripts);
    assert_eq!(g.refused, []);
    assert_eq!(set_names(&g.out), ["disc", "pack198"]);
}

#[test]
fn without_a_thread_every_override_is_refused_and_the_disc_scripts_run_on_the_caller() {
    let t = std::thread::Builder::new().stack_size(SMALL_STACK).spawn(|| {
        NO_THREADS.with(|n| n.set(true));
        let scripts = [
            BatchScript::disc("a", Arc::from(&b"CreateStateSet('disc')"[..])),
            over("b", DEEP, "CreateStateSet('b')"),
            over("c", "CreateStateSet('pc')", "CreateStateSet('c')"),
        ];
        let g = run_batch_guarded(Binder::StateSets, &scripts);
        (g.refused, set_names(&g.out), g.scripts.iter().all(|s| s.over.is_none()), g.disc_breach)
    });
    let (refused, names, all_disc, disc_breach) = t.expect("thread").join().expect("no panic");
    let no_thread = |id: &str| Refusal { package: "pack".into(), id: id.into(), cause: Cause::NoThread };
    assert_eq!(refused, [no_thread("ssx:script/b"), no_thread("ssx:script/c")]);
    assert_eq!(names, ["disc", "b", "c"]);
    assert!(all_disc);
    assert_eq!(disc_breach, None);
}

#[test]
fn a_batch_started_from_one_on_its_callers_stack_gets_no_thread() {
    let t = std::thread::spawn(|| {
        NO_THREADS.with(|n| n.set(true));
        let g = run_guarded(&[BatchScript::disc("a", Arc::from(&b""[..]))], |_| {
            NO_THREADS.with(|n| n.set(false));
            (on_script_thread(|| ()), None)
        });
        (g.out, HERE.with(std::cell::Cell::get))
    });
    assert_eq!(t.join().expect("thread"), (Err(NoThread), Here::Outside));
}
