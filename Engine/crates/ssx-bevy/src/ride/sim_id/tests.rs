use std::collections::BTreeMap;

use ssx_content::shader::{Accepted, Cost, HookFamily};

use super::*;
use crate::rider::look::LookHook;

const SHELL: &str = "shaders/shell.wgsl";

#[test]
fn the_loads_id_stands_while_no_look_moves_vertices() {
    assert_eq!(ResultSimId::loaded(None).id(), None);
    let modded = "ab".repeat(32);
    assert_eq!(ResultSimId::loaded(Some(modded.clone())).id(), Some(modded.as_str()));
}

#[test]
fn a_look_hook_that_moves_vertices_is_a_row_of_the_result() {
    let mut base = ResultSimId::loaded(None);
    assert!(base.add_look("suits", SHELL, 7));
    let id = base.id().expect("an id").to_string();
    assert_eq!(id.len(), 64, "{id}");
    assert!(base.has_look("suits", SHELL, 7));
    assert!(!base.add_look("suits", SHELL, 7));
    assert_eq!(base.id(), Some(id.as_str()));
    let mut again = ResultSimId::loaded(None);
    again.add_look("suits", SHELL, 7);
    assert_eq!(again.id(), base.id());
    let mut edited = base.clone();
    edited.add_look("suits", SHELL, 8);
    let mut other = ResultSimId::loaded(None);
    other.add_look("capes", SHELL, 7);
    let modded = "cd".repeat(32);
    let mut loaded = ResultSimId::loaded(Some(modded.clone()));
    loaded.add_look("suits", SHELL, 7);
    let ids = [base.id(), edited.id(), other.id(), loaded.id(), Some(modded.as_str())];
    for (i, a) in ids.iter().enumerate() {
        for b in &ids[i + 1..] {
            assert_ne!(a, b);
        }
    }
}

#[test]
fn a_restart_starts_from_the_loads_id() {
    let modded = "ef".repeat(32);
    let mut id = ResultSimId::loaded(Some(modded.clone()));
    id.add_look("suits", SHELL, 7);
    assert_ne!(id.id(), Some(modded.as_str()));
    id.reset();
    assert_eq!(id, ResultSimId::loaded(Some(modded.clone())));
    let mut over = ResultSimId::loaded(None);
    for hash in 0..=MAX_LOOK_ROWS as u64 {
        over.add_look("suits", SHELL, hash);
    }
    assert_eq!(over.id(), Some(UNKNOWN));
    over.reset();
    assert_eq!(over.id(), None);
    assert!(!over.has_look("suits", SHELL, 0));
}

#[test]
fn an_unknown_load_and_too_many_look_hooks_are_unknown() {
    let mut unknown = ResultSimId::loaded(Some(UNKNOWN.into()));
    unknown.add_look("suits", SHELL, 7);
    assert_eq!(unknown.id(), Some(UNKNOWN));
    let mut many = ResultSimId::loaded(None);
    for hash in 0..MAX_LOOK_ROWS as u64 {
        assert!(many.add_look("suits", SHELL, hash));
    }
    assert_ne!(many.id(), Some(UNKNOWN));
    assert!(many.add_look("suits", SHELL, u64::MAX));
    assert_eq!(many.id(), Some(UNKNOWN));
    assert!(!many.add_look("suits", SHELL, u64::MAX - 1), "nothing is kept past the cap");
    assert_eq!(many.looks.len(), MAX_LOOK_ROWS);
}

#[test]
fn only_a_drawn_vertex_hook_counts() {
    let cost = Some(Cost { operations: 1, texture_reads: 0, frame_bytes: 0 });
    let ready = |vertex| HookState::Ready {
        shaders: BTreeMap::new(),
        accepted: Accepted { family: HookFamily::Character, surface: cost, vertex },
    };
    assert!(draws_vertex_hook(Some(ready(cost))));
    assert!(!draws_vertex_hook(Some(ready(None))));
    assert!(!draws_vertex_hook(Some(HookState::Composing)));
    assert!(!draws_vertex_hook(Some(HookState::Refused("no".into()))));
    assert!(!draws_vertex_hook(None));
}

#[test]
fn the_drawn_looks_with_a_vertex_hook_are_added_once() {
    let cost = Some(Cost { operations: 1, texture_reads: 0, frame_bytes: 0 });
    let look = |hash, file: &str| LookHook { hash, file: file.into(), package: "suits".into(), needs_hook: false };
    let looks =
        [look(1, SHELL), look(2, "shaders/tint.wgsl"), look(3, "shaders/glow.wgsl"), look(4, "shaders/bad.wgsl")];
    let state = |composing: bool| {
        move |hash: u64| match hash {
            1 => Some(HookState::Ready {
                shaders: BTreeMap::new(),
                accepted: Accepted { family: HookFamily::Character, surface: cost, vertex: cost },
            }),
            2 => Some(HookState::Ready {
                shaders: BTreeMap::new(),
                accepted: Accepted { family: HookFamily::Character, surface: cost, vertex: None },
            }),
            3 if composing => Some(HookState::Composing),
            3 => Some(HookState::Ready {
                shaders: BTreeMap::new(),
                accepted: Accepted { family: HookFamily::Character, surface: None, vertex: cost },
            }),
            _ => Some(HookState::Refused("no `surface`".into())),
        }
    };
    let mut id = ResultSimId::loaded(None);
    assert_eq!(add_drawn(&mut id, &looks, state(true)), 1);
    assert!(id.has_look("suits", SHELL, 1) && !id.has_look("suits", "shaders/tint.wgsl", 2));
    let first = id.id().expect("a row").to_string();
    assert_eq!(add_drawn(&mut id, &looks, state(true)), 0, "nothing new");
    assert_eq!(add_drawn(&mut id, &looks, state(false)), 1, "the composed one");
    assert_ne!(id.id(), Some(first.as_str()));
    id.reset();
    assert_eq!(id.id(), None);
    assert_eq!(add_drawn(&mut id, &looks, state(false)), 2);
}

#[test]
fn the_level_app_runs_it() {
    use crate::shell::level::{Registration, headless_level_app, schedule_holds};
    let app = headless_level_app(Registration::default());
    assert!(schedule_holds(&app, bevy::prelude::Update, look_vertex_rows));
}
