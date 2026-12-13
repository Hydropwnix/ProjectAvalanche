use std::collections::BTreeSet;

use mlua::{Function, MultiValue, RegistryKey, Value as LuaValue};
use ssx_content::menu::{Edit, Event, Kind, Tab, Value, limits};

use super::spec::{self, colour, number, plain, string, whole};
use super::{CanvasDraws, MAX_QUEUE, MENU_EVERY, MenuOrder, ValueOrder};
use crate::api::lua::element_value;
use crate::host::ScriptHost;
use crate::host::call::{Dispatch, Errors, Outcome, call_function, dispatch, enter};
use crate::host::events::Callback;
use crate::host::game::Catalog;
use crate::value::{NetValue, to_lua};
use crate::{ScriptError, ScriptVm};

fn s(v: &str) -> NetValue {
    NetValue::String(v.as_bytes().to_vec())
}

fn call_read<T>(
    vm: &ScriptVm,
    key: &RegistryKey,
    args: &[NetValue],
    read: impl FnOnce(&MultiValue) -> Result<T, String>,
) -> Result<Result<T, String>, ScriptError> {
    let lua = vm.lua();
    let (f, argv) = vm.guarded(|| {
        let f: Function = lua.registry_value(key)?;
        let argv = args.iter().map(|a| to_lua(lua, a, &element_value)).collect::<mlua::Result<MultiValue>>()?;
        Ok((f, argv))
    })?;
    let out: MultiValue = vm.run(&f, argv)?;
    vm.guarded(|| Ok(read(&out)))
}

fn answer(kind: &Kind, out: &MultiValue, at: &str, package: &str, catalog: &Catalog) -> Result<Vec<Value>, String> {
    let first = out.front().cloned().unwrap_or(LuaValue::Nil);
    Ok(match kind {
        Kind::Label { .. } => vec![Value::Text(string(&first, at, limits::VALUE)?)],
        Kind::Text { .. } => vec![Value::Text(string(&first, at, limits::TEXT)?)],
        Kind::Toggle { .. } => match first {
            LuaValue::Boolean(b) => vec![Value::Bool(b)],
            v => return Err(format!("{at}: true or false expected, got {}", v.type_name())),
        },
        Kind::Choice { values, .. } => {
            vec![Value::Index(whole(&first, at, 1.0, values.len().max(1) as f64)? as usize - 1)]
        }
        Kind::Slider { .. } => {
            let text = match out.get(1) {
                None | Some(LuaValue::Nil) => None,
                Some(v) => Some(string(v, &format!("{at} (its text)"), limits::VALUE)?),
            };
            vec![Value::Number(number(&first, at)?), Value::SliderText(text)]
        }
        Kind::Number { .. } => vec![Value::Number(number(&first, at)?)],
        Kind::Colour { .. } => vec![Value::Colour(colour(&first, at)?)],
        Kind::List { tabs, .. } => vec![Value::Tabs(list_answer(&first, at, tabs, package, catalog)?)],
        _ => return Err(format!("{at}: a row of its kind has no value")),
    })
}

fn list_answer(v: &LuaValue, at: &str, now: &[Tab], package: &str, catalog: &Catalog) -> Result<Vec<Tab>, String> {
    let t = plain(v, at)?;
    let first: LuaValue = t.raw_get(1).map_err(|e| format!("{at}: {e}"))?;
    let tabs = match &first {
        LuaValue::Nil => return Ok(now.iter().map(|t| Tab { items: Vec::new(), ..t.clone() }).collect()),
        LuaValue::Table(f) if f.metatable().is_none() && matches!(f.raw_get("items"), Ok(LuaValue::Table(_))) => {
            spec::tabs(v, at, package, catalog)?
        }
        _ => {
            let items = spec::items(v, at, package, catalog, &mut 0)?;
            let tab = now.first().cloned().unwrap_or_else(|| Tab { id: "all".into(), ..Tab::default() });
            vec![Tab { items, ..tab }]
        }
    };
    Ok(tabs)
}

type CallbackOf = fn(&super::Calls) -> &Option<Callback>;

impl ScriptHost {
    fn ui_over_bound(&self) -> bool {
        let w = self.shared.lock();
        w.game.bound.is_some_and(|b| w.calls.is_empty() && w.side_tick_time >= b)
    }

    pub(crate) fn ui_step(&self) {
        self.provider_step();
        let (shown, canvases) = {
            let mut w = self.shared.lock();
            if std::mem::take(&mut w.game.frame.ui.resend) {
                (w.game.ui.changed, w.game.ui.sent_at) = (true, None);
            }
            let events = std::mem::take(&mut w.game.frame.ui.events);
            for e in events {
                if !w.game.ui.menus.contains_key(e.package()) {
                    continue;
                }
                if w.game.ui.queue.len() >= MAX_QUEUE {
                    w.game.ui.dropped += 1;
                    continue;
                }
                w.game.ui.queue.push_back(e);
            }
            (w.game.frame.ui.shown.clone(), std::mem::take(&mut w.game.frame.ui.canvases))
        };
        self.ui_events();
        if let Some((package, page)) = shown {
            self.ui_gets(&package, &page);
        }
        for c in canvases {
            if self.ui_over_bound() {
                self.shared.lock().game.skipped += 1;
                continue;
            }
            self.ui_canvas(c);
        }
        self.ui_menus();
    }

    fn ui_menus(&self) {
        let mut guard = self.shared.lock();
        let w = &mut *guard;
        let now = w.game.frame.now;
        let pages: BTreeSet<String> = w
            .packages
            .iter()
            .filter(|(n, p)| p.page.is_some() && w.running(n).is_some())
            .map(|(n, _)| n.clone())
            .collect();
        if pages != w.game.ui.sent_pages {
            w.game.ui.changed = true;
        }
        let due = w.game.ui.sent_at.is_none_or(|t| now.saturating_sub(t) >= MENU_EVERY);
        if !(w.game.ui.changed && due) {
            return;
        }
        let names: BTreeSet<&String> = w.game.ui.menus.keys().chain(&pages).chain(&w.game.ui.hidden).collect();
        let list = names
            .into_iter()
            .filter_map(|name| {
                let p = w.running(name)?;
                let menu = w.game.ui.menus.get(name).map(|m| {
                    let mut menu = m.menu.clone();
                    if !m.titled {
                        menu.title.clone_from(&p.title);
                    }
                    if menu.description.is_empty() {
                        menu.description.clone_from(&p.about);
                    }
                    menu
                });
                let hidden = w.game.ui.hidden.contains(name);
                Some(MenuOrder { package: name.clone(), title: p.title.clone(), about: p.about.clone(), menu, hidden })
            })
            .collect();
        w.game.orders.ui.menus = Some(list);
        w.game.ui.changed = false;
        w.game.ui.sent_at = Some(now);
        w.game.ui.sent_pages = pages;
    }

    fn ui_raise(&self, package: &str, name: &'static str, args: &[NetValue]) {
        let Some(root) = self.shared.lock().running(package).map(|p| p.root) else { return };
        let d = Dispatch { name, source: root, args, only: Some(package), client: None };
        let _ = dispatch(&self.shared, &d);
        self.settle();
    }
}

impl ScriptHost {
    fn ui_events(&self) {
        loop {
            if self.ui_over_bound() {
                let mut w = self.shared.lock();
                let left = w.game.ui.queue.len() as u64;
                w.game.skipped += left;
                return;
            }
            let Some(e) = self.shared.lock().game.ui.queue.pop_front() else { return };
            match e {
                Event::Opened { package, page } => {
                    self.shared.lock().game.ui.refresh.insert(package.clone());
                    self.ui_raise(&package, "onClientMenuOpen", &[s(&page)]);
                }
                Event::Closed { package } => self.ui_raise(&package, "onClientMenuClose", &[]),
                Event::RowInput { package, page, row, dx, dy, kind } => {
                    let (dx, dy) = (NetValue::Number(f64::from(dx)), NetValue::Number(f64::from(dy)));
                    self.ui_raise(&package, "onClientMenuRowInput", &[s(&page), s(&row), dx, dy, s(kind.name())]);
                }
                Event::Edit { package, page, row, edit } => self.ui_edit(&package, &page, &row, edit),
            }
        }
    }

    fn ui_edit(&self, package: &str, page: &str, row: &str, edit: Edit) {
        let (value, which, args): (Option<Value>, CallbackOf, Vec<NetValue>) = match edit {
            Edit::Toggle(b) => (Some(Value::Bool(b)), |c| &c.set, vec![NetValue::Bool(b)]),
            Edit::Choice(i) => (Some(Value::Index(i)), |c| &c.set, vec![NetValue::Number((i + 1) as f64)]),
            Edit::Slider(n) | Edit::Number(n) => (Some(Value::Number(n)), |c| &c.set, vec![NetValue::Number(n)]),
            Edit::Text(t) => (Some(Value::Text(t.clone())), |c| &c.set, vec![s(&t)]),
            Edit::Colour(c) => (Some(Value::Colour(c)), |c| &c.set, vec![NetValue::Number(f64::from(c))]),
            Edit::Action => (None, |c| &c.run, vec![]),
            Edit::Pick { tab, item } => (None, |c| &c.pick, vec![s(&tab), s(&item)]),
            Edit::Canvas(k) => (None, |c| &c.run, vec![s(k.name())]),
        };
        let cb = {
            let mut w = self.shared.lock();
            let Some(m) = w.game.ui.menus.get_mut(package) else { return };
            if let Some(v) = value {
                let _ = m.menu.set(page, row, v);
            }
            m.calls.get(&(page.to_string(), row.to_string())).and_then(|c| which(c).clone())
        };
        let Some(cb) = cb else { return };
        let during = format!("the menu row {page}/{row} ({})", cb.at);
        let _ = enter(&self.shared, package, &during, Errors::Note, |vm| call_function(vm, &cb.key, None, &args));
        self.settle();
    }

    fn ui_gets(&self, package: &str, page: &str) {
        let (gets, full, catalog, start) = {
            let mut w = self.shared.lock();
            let full = w.game.ui.refresh.remove(package);
            let Some(m) = w.game.ui.menus.get(package) else { return };
            let Some(p) = m.menu.page(page) else { return };
            let gets: Vec<(String, Kind, Callback)> = p
                .rows
                .iter()
                .filter(|r| full || !matches!(r.kind, Kind::List { .. }))
                .filter_map(|r| {
                    let cb = m.calls.get(&(page.to_string(), r.id.clone()))?.get.clone()?;
                    Some((r.id.clone(), r.kind.clone(), cb))
                })
                .collect();
            (gets, full, w.game.catalog.clone(), if full { 0 } else { w.game.ui.next_get })
        };
        let n = gets.len();
        for k in 0..n {
            let at = (start + k) % n;
            if self.ui_over_bound() {
                let mut w = self.shared.lock();
                w.game.skipped += (n - k) as u64;
                w.game.ui.next_get = at;
                if full {
                    w.game.ui.refresh.insert(package.to_string());
                }
                return;
            }
            let (row, kind, cb) = &gets[at];
            let place = format!("the get of {page}/{row}");
            let during = format!("{place} ({})", cb.at);
            let read = |out: &MultiValue| answer(kind, out, &place, package, &catalog);
            let out = enter(&self.shared, package, &during, Errors::Return, |vm| call_read(vm, &cb.key, &[], read));
            self.settle();
            match out {
                Outcome::Done(Ok(values)) => self.ui_answered(package, page, row, values),
                Outcome::Done(Err(why)) => self.ui_tell(package, page, row, format!("ui: {why}")),
                Outcome::Failed(text) => self.ui_tell(package, page, row, format!("error in {during}: {text}")),
                Outcome::Stopped => {}
            }
        }
        self.shared.lock().game.ui.next_get = 0;
    }
}

impl ScriptHost {
    fn ui_answered(&self, package: &str, page: &str, row: &str, values: Vec<Value>) {
        let refused = {
            let mut guard = self.shared.lock();
            let w = &mut *guard;
            let Some(m) = w.game.ui.menus.get_mut(package) else { return };
            let key = (page.to_string(), row.to_string());
            let before = m.menu.row(page, row).map(|r| r.kind.clone());
            let mut refused = None;
            for v in values {
                if let Err(r) = m.menu.set(page, row, v) {
                    refused = Some(format!("the get of {page}/{row}: {}", r.why));
                    break;
                }
            }
            let after = m.menu.row(page, row).map(|r| r.kind.clone());
            if refused.is_none() {
                m.refused.remove(&key);
            }
            if before != after
                && let Some(kind) = after
            {
                for value in values_of(&kind) {
                    let (package, page, row) = (package.to_string(), page.to_string(), row.to_string());
                    w.game.orders.ui.values.push(ValueOrder { package, page, row, value });
                }
            }
            refused
        };
        if let Some(why) = refused {
            self.ui_tell(package, page, row, format!("ui: {why}"));
        }
    }

    fn ui_tell(&self, package: &str, page: &str, row: &str, text: String) {
        let mut w = self.shared.lock();
        let vm = w.running(package).map(|p| p.vm.clone());
        let Some(m) = w.game.ui.menus.get_mut(package) else { return };
        let key = (page.to_string(), row.to_string());
        if m.refused.get(&key) == Some(&text) {
            return;
        }
        m.refused.insert(key, text.clone());
        drop(w);
        if let Some(vm) = vm {
            vm.note(text);
        }
    }

    fn ui_canvas(&self, c: super::CanvasView) {
        let (cb, start) = {
            let w = self.shared.lock();
            let key = (c.page.clone(), c.row.clone());
            let cb = w.game.ui.menus.get(&c.package).and_then(|m| m.calls.get(&key)).and_then(|x| x.draw.clone());
            let Some(start) = w.game.drawing.as_ref().map(|d| d.items.len()) else { return };
            (cb, start)
        };
        let Some(cb) = cb else { return };
        let during = format!("the canvas {}/{} ({})", c.page, c.row, cb.at);
        let args =
            [NetValue::Number(f64::from(c.width)), NetValue::Number(f64::from(c.height)), NetValue::Bool(c.focused)];
        let out =
            enter(&self.shared, &c.package, &during, Errors::Return, |vm| call_function(vm, &cb.key, None, &args));
        self.settle();
        match out {
            Outcome::Failed(text) => self.ui_tell(&c.package, &c.page, &c.row, format!("error in {during}: {text}")),
            Outcome::Done(_) => {
                let key = (c.page.clone(), c.row.clone());
                if let Some(m) = self.shared.lock().game.ui.menus.get_mut(&c.package) {
                    m.refused.remove(&key);
                }
            }
            Outcome::Stopped => {}
        }
        let mut w = self.shared.lock();
        let Some(d) = w.game.drawing.as_mut() else { return };
        let made = d.items.split_off(start.min(d.items.len()));
        let (own, others): (Vec<_>, Vec<_>) = made.into_iter().partition(|(p, _)| *p == c.package);
        d.items.extend(others);
        let draws = own.into_iter().map(|(_, draw)| draw).collect();
        w.game.orders.ui.canvases.push(CanvasDraws { package: c.package, page: c.page, row: c.row, draws });
    }
}

fn values_of(kind: &Kind) -> Vec<Value> {
    match kind {
        Kind::Label { value } | Kind::Text { value, .. } => vec![Value::Text(value.clone())],
        Kind::Toggle { on } => vec![Value::Bool(*on)],
        Kind::Choice { index, .. } => vec![Value::Index(*index)],
        Kind::Slider { value, text, .. } => vec![Value::Number(*value), Value::SliderText(text.clone())],
        Kind::Number { value, .. } => vec![Value::Number(*value)],
        Kind::List { tabs, .. } => vec![Value::Tabs(tabs.clone())],
        Kind::Colour { value, .. } => vec![Value::Colour(*value)],
        _ => Vec::new(),
    }
}
