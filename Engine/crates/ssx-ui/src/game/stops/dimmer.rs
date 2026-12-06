use crate::avm1::Vm;
use crate::avm1::value::Value;
use crate::display::Player;
use crate::library::Library;

const NONE: &str = "none";
const SET: i32 = 0;
const PUSH: i32 = 1;
const POP: i32 = 2;

const LABELS: [(&str, &str); 8] = [
    ("none", "left"),
    ("left", "full"),
    ("full", "left"),
    ("left", "none"),
    ("none", "full"),
    ("full", "none"),
    ("none", "hud"),
    ("hud", "none"),
];

const STATES: [&str; 4] = ["none", "left", "full", "hud"];

fn valid(state: &str) -> bool {
    STATES.contains(&state)
}

fn labelled(from: &str, to: &str) -> bool {
    LABELS.iter().any(|&(a, b)| a == from && b == to)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::game) struct Shown {
    pub stack: Vec<String>,
    pub current: String,
    pub label: Option<(String, String)>,
}

impl Default for Shown {
    fn default() -> Self {
        Shown { stack: vec![NONE.to_string()], current: NONE.to_string(), label: None }
    }
}

impl Shown {
    pub(in crate::game) fn publish(&mut self, action: i32, state: &str) {
        match action {
            SET if valid(state) => {
                if let Some(top) = self.stack.last_mut() {
                    *top = state.to_string();
                }
            }
            PUSH if valid(state) => {
                self.stack.push(state.to_string());
                self.update_state();
            }
            POP if self.stack.len() > 1 => {
                self.stack.pop();
                self.update_state();
            }
            _ => {}
        }
    }

    fn update_state(&mut self) {
        let Some(top) = self.stack.last() else { return };
        if valid(top) && *top != self.current {
            if labelled(&self.current, top) {
                self.label = Some((self.current.clone(), top.clone()));
            }
            self.current = top.clone();
        }
    }
}

fn unlabelled_way(from: &str, to: &str) -> Option<Vec<&'static str>> {
    let mut ways: Vec<(&'static str, Vec<&'static str>)> = vec![(STATES.iter().find(|s| **s == from)?, Vec::new())];
    let mut seen = vec![ways[0].0];
    let mut i = 0;
    while let Some((at, way)) = ways.get(i).cloned() {
        if at == to {
            return Some(way);
        }
        for next in STATES {
            if next != at && !labelled(at, next) && !seen.contains(&next) {
                seen.push(next);
                let mut w = way.clone();
                w.push(next);
                ways.push((next, w));
            }
        }
        i += 1;
    }
    None
}

fn entries_for(target: &Shown) -> Vec<(i32, String)> {
    let stack_only: Vec<(i32, String)> = target
        .stack
        .iter()
        .enumerate()
        .filter(|(i, s)| *i > 0 || *s != NONE)
        .map(|(i, s)| (if i == 0 { SET } else { PUSH }, s.clone()))
        .collect();
    let (Some((from, to)), Some((top, lower))) = (&target.label, target.stack.split_last()) else { return stack_only };
    let Some(way) = unlabelled_way(to, &target.current) else { return stack_only };
    fn current(e: &mut Vec<(i32, String)>, s: &str) {
        e.extend([(SET, s.to_string()), (PUSH, s.to_string()), (POP, String::new())]);
    }
    let mut e: Vec<(i32, String)> = Vec::new();
    match lower.split_first() {
        None => current(&mut e, from),
        Some((bottom, rest)) => {
            if bottom != NONE {
                e.push((SET, bottom.clone()));
            }
            e.extend(rest.iter().map(|s| (PUSH, s.clone())));
            e.push((PUSH, from.clone()));
        }
    }
    current(&mut e, to);
    for s in way {
        current(&mut e, s);
    }
    if *top != target.current {
        e.push((SET, top.clone()));
    }
    let mut check = Shown::default();
    for (a, s) in &e {
        check.publish(*a, s);
    }
    if check == *target { e } else { stack_only }
}

pub(in crate::game) fn read(
    vm: &mut Vm,
    lib: &mut Library,
    player: &mut Player,
    path: &str,
) -> Option<(String, Option<(String, String)>)> {
    let cx = vm.ctx(lib, player);
    let id = cx.instance_at_path(path)?;
    let object = Value::Object(*cx.vm.display_objs.get(&id)?);
    let current = match cx.peek_member(&object, "mCurrentState")? {
        Value::String(s) if valid(&s) => s.to_string(),
        _ => return None,
    };
    let clip = cx.player.child_by_name(id, "mcDimmer", true)?;
    let label = match cx.player.playing_label(clip) {
        None => None,
        Some(l) => {
            let (from, to) = l.split_once("->")?;
            if !labelled(from, to) {
                return None;
            }
            Some((from.to_string(), to.to_string()))
        }
    };
    Some((current, label))
}

#[derive(Debug, Default)]
pub(in crate::game) struct DimmerView {
    sent: Shown,
    seen: Option<(String, Option<(String, String)>)>,
    pending: Option<Shown>,
}

impl DimmerView {
    // PORT(choice): a dimmer view that comes back after a package movie's stop is sent the entries that rebuild the
    // gone one's stack, current state and last change played (read from it as data: `mCurrentState`, the label of
    // `mcDimmer`'s playhead), the change replayed from its first frame; the provider 0x82606530 keeps only its last
    // entry, and the console runs no package movies and never loads a dimmer view behind its provider's back.
    pub(in crate::game) fn subscribed(&mut self) -> Vec<(i32, String)> {
        self.sent = Shown::default();
        let Some(target) = self.pending.take() else { return Vec::new() };
        let entries = entries_for(&target);
        self.sent(&entries);
        entries
    }

    pub(in crate::game) fn sent(&mut self, entries: &[(i32, String)]) {
        for (action, state) in entries {
            self.sent.publish(*action, state);
        }
    }

    pub(in crate::game) fn unheard(&mut self, entries: &[(i32, String)]) {
        if let Some(p) = self.pending.as_mut() {
            for (action, state) in entries {
                p.publish(*action, state);
            }
        }
    }

    pub(in crate::game) fn seen(&mut self, read: Option<(String, Option<(String, String)>)>) {
        if read.is_some() {
            self.seen = read;
        }
    }

    pub(in crate::game) fn taken(&mut self, read: Option<(String, Option<(String, String)>)>) -> bool {
        let mut gone = std::mem::take(&mut self.sent);
        let read = read.or_else(|| self.seen.take());
        let known = read.is_some();
        match read {
            Some((current, label)) => (gone.current, gone.label) = (current, label),
            None => (gone.current, gone.label) = (NONE.to_string(), None),
        }
        self.pending.get_or_insert(gone);
        known
    }

    pub(in crate::game) fn shown(&self) -> &Shown {
        &self.sent
    }
}

#[cfg(test)]
mod tests;
