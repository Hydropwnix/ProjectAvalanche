use super::colour::{self, Editor};
use super::model::{self, Kind};
use super::{
    ALL, CONFIRM, CanvasKey, Edit, Entry, Event, Level, MAX_MESSAGES, MAX_SEARCH, Mods, Place, TILE_COLUMNS, TILE_ROWS,
    Window, limits,
};
use crate::game::fe::ava::keyboard::{self, Outcome, Requester, TextRequest};
use crate::game::fe::{ActionParam, FeEnv, FrontEnd};

const SOUND_STEP: i32 = 7;
// PORT(choice): a list's tab switch plays the settings' step sound (7) and only when a tab changes, where the server
// browser's bumpers play `menu_highlight` at every press; the console has no lists of a package's.
const SOUND_REFUSED: i32 = 8;
const NUMBER_LEN: usize = 24;

pub fn action(fe: &mut FrontEnd, env: &mut FeEnv, action: &str, param: &ActionParam) {
    let d = if param.number.is_finite() { param.number.signum() as i64 } else { 0 };
    if action != "A_AvaModsSetup" && fe.ava.mods.holds_input() {
        return;
    }
    let editing = matches!(fe.ava.mods.place(), Place::Colour { .. });
    match action {
        "A_AvaModsSetup" => {
            let rows = param.field("maxData");
            if rows.is_finite() && (1.0..=32.0).contains(&rows) {
                fe.ava.mods.rows = rows as usize;
                let tiles = fe.ava.mods.tiles();
                let len = fe.ava.mods.len();
                let top = fe.ava.mods.stack.len();
                for (k, l) in fe.ava.mods.stack.iter_mut().enumerate() {
                    if tiles && k + 1 == top {
                        continue;
                    }
                    let at = l.window.selected();
                    l.window.rows = rows as usize;
                    l.window.show(at, len);
                }
            }
        }
        "A_AvaModsMove" if d != 0 && editing => edit_colour(fe, |e, sw, re| e.nudge(0, -d, sw, re)),
        "A_AvaModsStep" if d != 0 && editing => edit_colour(fe, |e, sw, re| e.nudge(d, 0, sw, re)),
        "A_AvaModsPage" if d != 0 && editing => edit_colour(fe, |e, _, _| e.brighter(-2.0 * d as f32)),
        "A_AvaModsTab" if d != 0 && editing => edit_colour(fe, |e, _, _| e.next_part(d)),
        "A_AvaModsMove" if d != 0 && fe.ava.mods.tiles() => move_tile(&mut fe.ava.mods, d * TILE_COLUMNS as i64),
        "A_AvaModsStep" if d != 0 && fe.ava.mods.tiles() => move_tile(&mut fe.ava.mods, d),
        "A_AvaModsPage" if d != 0 && fe.ava.mods.tiles() => {
            move_tile(&mut fe.ava.mods, d * (TILE_COLUMNS * TILE_ROWS) as i64)
        }
        "A_AvaModsMove" if d != 0 => move_by(&mut fe.ava.mods, d),
        "A_AvaModsPage" if d != 0 => page_by(&mut fe.ava.mods, d),
        "A_AvaModsStep" if d != 0 => step(fe, d > 0),
        "A_AvaModsSelect" => select(fe, env),
        "A_AvaModsBack" => back(fe, env),
        "A_AvaModsTab" if d != 0 => {
            if tab(&mut fe.ava.mods, d) {
                fe.play_sound(SOUND_STEP);
            }
        }
        "A_AvaModsSearch" => search(fe, env),
        "A_AvaModsKey" => {
            if !super::controls::assign(fe) {
                super::hotkey::assign(fe);
            }
        }
        "A_AvaModsClearKey" => {
            if !super::controls::clear(fe) {
                super::hotkey::clear(fe);
            }
        }
        _ => return,
    }
    fe.publish.extend(ALL.map(String::from));
}

pub(super) fn move_by(m: &mut Mods, d: i64) {
    let focusable = m.focusable();
    let len = focusable.len();
    if len == 0 {
        return;
    }
    let wrap = !matches!(m.place(), Place::List { .. });
    let mut at = m.window().selected().min(len - 1);
    for _ in 0..len {
        at = match (d > 0, at) {
            (true, a) if a + 1 < len => a + 1,
            (true, _) if wrap => 0,
            (false, 0) if wrap => len - 1,
            (false, a) if a > 0 => a - 1,
            _ => return,
        };
        if focusable[at] {
            select_row(m, at, len);
            return;
        }
    }
}

pub(super) fn move_tile(m: &mut Mods, d: i64) {
    let len = m.len();
    if len == 0 {
        return;
    }
    let at = (m.window().selected() as i64 + d).clamp(0, len as i64 - 1) as usize;
    if let Some(w) = m.window_mut() {
        w.show_tile(at, len);
    }
}

fn edit_colour(fe: &mut FrontEnd, f: impl FnOnce(&mut Editor, &[u32], &[u32])) {
    let m = &mut fe.ava.mods;
    let Place::Colour { package, page, row } = m.place().clone() else { return };
    let swatches = match m.menu(&package).and_then(|x| x.row(&page, &row)).map(|r| &r.kind) {
        Some(Kind::Colour { swatches, .. }) => swatches.clone(),
        _ => return,
    };
    let recent = m.recent.clone();
    f(&mut m.colour, &swatches, &recent);
    fe.play_sound(SOUND_STEP);
}

pub(super) fn page_by(m: &mut Mods, d: i64) {
    let focusable = m.focusable();
    let len = focusable.len();
    if len == 0 {
        return;
    }
    let w = m.window();
    let target = if d > 0 { (w.selected() + w.rows).min(len - 1) } else { w.selected().saturating_sub(w.rows) };
    let near = (0..len).filter(|&i| focusable[i]).min_by_key(|&i| (i.abs_diff(target), i));
    if let Some(at) = near {
        select_row(m, at, len);
    }
}

fn select_row(m: &mut Mods, at: usize, len: usize) {
    let first_focusable = m.focusable().iter().position(|&f| f);
    let span = match m.place() {
        Place::Page { package, page } => m
            .menu(package)
            .and_then(|x| x.page(page))
            .and_then(|p| super::page_entries(p).get(at).map(|e| p.rows[e.row].cells()))
            .unwrap_or(1),
        _ => 1,
    };
    if let Some(w) = m.window_mut() {
        if first_focusable == Some(at) {
            w.first = 0;
        }
        if span > 1 && span <= w.rows {
            w.show(at + span - 1, len);
        }
        w.show(at, len);
    }
}

pub(super) fn selected_row(m: &Mods) -> Option<&model::Row> {
    let Place::Page { package, page } = m.place() else { return None };
    let p = m.menu(package)?.page(page)?;
    let e = super::page_entries(p).get(m.window().selected()).copied()?;
    p.rows.get(e.row)
}

fn page_row(m: &Mods) -> Option<(String, String, model::Row)> {
    let row = selected_row(m)?.clone();
    let Place::Page { package, page } = m.place() else { return None };
    Some((package.clone(), page.clone(), row))
}

fn show(fe: &mut FrontEnd, package: &str, page: &str, row: &str, value: model::Value) -> bool {
    let Some(menu) = fe.ava.mods.menus.iter_mut().find(|m| m.package == package) else { return false };
    match menu.set(page, row, value) {
        Ok(()) => true,
        Err(r) => {
            fe.note(format!("mods: ERROR a value not shown: {}", ssx_core::text::Text::new(r.to_string())));
            false
        }
    }
}

fn edit(fe: &mut FrontEnd, package: &str, page: &str, row: &str, value: model::Value, e: Edit) {
    if show(fe, package, page, row, value) {
        super::note_event(fe, Event::Edit { package: package.into(), page: page.into(), row: row.into(), edit: e });
    }
}

fn step(fe: &mut FrontEnd, up: bool) {
    let Some((package, page, row)) = page_row(&fe.ava.mods) else { return };
    if matches!(row.kind, Kind::Canvas { .. }) && row.enabled {
        let key = if up { CanvasKey::Right } else { CanvasKey::Left };
        let e = Event::Edit { package, page, row: row.id, edit: Edit::Canvas(key) };
        super::note_event(fe, e);
        return;
    }
    if !row.steps() {
        return;
    }
    if !row.enabled {
        fe.play_sound(SOUND_REFUSED);
        return;
    }
    let (value, e) = match &row.kind {
        Kind::Toggle { on } => (model::Value::Bool(!on), Edit::Toggle(!on)),
        Kind::Choice { values, index } => {
            let n = values.len().max(1);
            let i = if up { (index + 1) % n } else { (index + n - 1) % n };
            (model::Value::Index(i), Edit::Choice(i))
        }
        Kind::Slider { min, max, step, value, .. } | Kind::Number { min, max, step, value, .. } => {
            let Some(v) = model::stepped(*value, *min, *max, *step, up) else {
                fe.play_sound(SOUND_REFUSED);
                return;
            };
            if matches!(row.kind, Kind::Slider { .. }) {
                if !show(fe, &package, &page, &row.id, model::Value::SliderText(None)) {
                    return;
                }
                (model::Value::Number(v), Edit::Slider(v))
            } else {
                (model::Value::Number(v), Edit::Number(v))
            }
        }
        Kind::Colour { value, swatches, .. } => {
            let n = swatches.len().max(1);
            let i = match swatches.iter().position(|c| c == value) {
                Some(k) if up => (k + 1) % n,
                Some(k) => (k + n - 1) % n,
                None => 0,
            };
            let Some(&c) = swatches.get(i) else { return };
            (model::Value::Colour(c), Edit::Colour(c))
        }
        _ => return,
    };
    fe.play_sound(SOUND_STEP);
    edit(fe, &package, &page, &row.id, value, e);
}

fn select(fe: &mut FrontEnd, env: &mut FeEnv) {
    let m = &mut fe.ava.mods;
    match m.place().clone() {
        Place::Packages => {
            let Some(menu) = m.menus.get(m.window().selected()) else { return };
            let (package, page) = (menu.package.clone(), menu.pages.first().map(|p| p.id.clone()).unwrap_or_default());
            push(fe, Place::Page { package, page });
        }
        Place::List { package, page, row } => {
            let Some((_, tabs, _)) = m.list() else { return };
            let Some(tab) = tabs.get(m.tab) else { return };
            let Some(item) = m.shown.get(m.window().selected()).and_then(|&k| tab.items.get(k)) else { return };
            let e = Edit::Pick { tab: tab.id.clone(), item: item.id.clone() };
            super::note_event(fe, Event::Edit { package, page, row, edit: e });
        }
        Place::Page { .. } => select_on_page(fe, env),
        Place::Colour { package, page, row } => {
            let rgb = m.colour.rgb();
            colour::remember(&mut m.recent, rgb);
            m.recent_changed = true;
            if show(fe, &package, &page, &row, model::Value::Colour(rgb)) {
                let e = Event::Edit { package, page, row, edit: Edit::Colour(rgb) };
                super::note_event(fe, e);
            }
            back(fe, env);
        }
    }
}

fn select_on_page(fe: &mut FrontEnd, env: &mut FeEnv) {
    let Some((package, page, row)) = page_row(&fe.ava.mods) else { return };
    if !row.focusable() {
        return;
    }
    if !row.enabled {
        fe.play_sound(SOUND_REFUSED);
        return;
    }
    match &row.kind {
        Kind::Action { confirm: Some(question) } => {
            let glyphs = fe.ava.glyphs.clone();
            let body = crate::game::fe::ava::bounded(question, limits::DESCRIPTION, glyphs.as_ref());
            env.values.set_str(crate::game::fe::popup::POPUP_BODY, body);
            fe.ava.mods.confirm = Some((package, page, row.id.clone()));
            env.nav_events.push(CONFIRM.into());
        }
        Kind::Action { confirm: None } => edit_action(fe, &package, &page, &row.id),
        Kind::Toggle { .. } | Kind::Choice { .. } => step(fe, true),
        Kind::Slider { min, max, step, value, .. } | Kind::Number { min, max, step, value, .. } => {
            let decimals = match row.kind {
                Kind::Number { decimals, .. } => decimals,
                _ => step_decimals(*step),
            };
            let initial = model::number_text(*value, decimals);
            let (lo, hi) = (model::number_text(*min, decimals), model::number_text(*max, decimals));
            let range = env.loc.format("TXT_AVA_MODS_RANGE", &[&lo, &hi]);
            let entry = Entry::Number { package, page, row: row.id.clone() };
            let page = keyboard::Page::Numbers;
            let a = Ask { entry, label: &row.label, max_len: NUMBER_LEN, initial, page, note: Some(range) };
            ask(fe, env, a);
        }
        Kind::Text { value, max_len } => {
            let entry = Entry::Text { package, page, row: row.id.clone() };
            let page = keyboard::Page::Letters;
            let a = Ask { entry, label: &row.label, max_len: *max_len, initial: value.clone(), page, note: None };
            ask(fe, env, a);
        }
        Kind::Page { target } => push(fe, Place::Page { package, page: target.clone() }),
        Kind::List { .. } => push(fe, Place::List { package, page, row: row.id.clone() }),
        Kind::Colour { .. } => {
            let Some(editor) = Editor::of(&row, &fe.ava.mods.recent) else { return };
            fe.ava.mods.colour = editor;
            push(fe, Place::Colour { package, page, row: row.id.clone() });
        }
        Kind::Canvas { .. } => {
            let e = Event::Edit { package, page, row: row.id.clone(), edit: Edit::Canvas(CanvasKey::Accept) };
            super::note_event(fe, e);
        }
        Kind::Binding => {
            super::controls::assign(fe);
        }
        Kind::Header | Kind::Label { .. } => {}
    }
}

fn edit_action(fe: &mut FrontEnd, package: &str, page: &str, row: &str) {
    let e = Event::Edit { package: package.into(), page: page.into(), row: row.into(), edit: Edit::Action };
    super::note_event(fe, e);
}

pub(super) fn step_decimals(step: f64) -> u8 {
    (0..limits::DECIMALS)
        .find(|&d| {
            let s = step * 10f64.powi(i32::from(d));
            (s - s.round()).abs() < 1e-9 * s.abs().max(1.0)
        })
        .unwrap_or(limits::DECIMALS)
}

pub(super) fn push(fe: &mut FrontEnd, place: Place) {
    let m = &mut fe.ava.mods;
    if m.stack.len() >= limits::STACK {
        fe.note(format!("mods: {} places open: no more", limits::STACK));
        fe.play_sound(SOUND_REFUSED);
        return;
    }
    let list = matches!(place, Place::List { .. });
    m.stack.push(Level { place, window: Window { rows: m.rows.max(1), ..Window::default() } });
    if list {
        m.tab = 0;
        m.search.clear();
        m.filter();
    }
    if m.tiles() {
        let len = m.len();
        if let Some(w) = m.window_mut() {
            *w = Window { first: 0, focus: 0, rows: TILE_COLUMNS * TILE_ROWS };
            w.show_tile(0, len);
        }
    } else {
        let focusable = m.focusable();
        if let Some(at) = focusable.iter().position(|&f| f) {
            select_row(m, at, focusable.len());
        }
    }
    super::shown_changed(fe);
}

fn back(fe: &mut FrontEnd, env: &mut FeEnv) {
    let m = &mut fe.ava.mods;
    let left = m.stack.pop();
    if matches!(left.map(|l| l.place), Some(Place::List { .. })) {
        m.search.clear();
        m.shown.clear();
    }
    let (closed, origin) = (m.stack.is_empty(), m.origin);
    if closed {
        fe.note("mods: closed");
        env.nav_events.push(match origin {
            super::Origin::Options => super::CLOSE.into(),
            super::Origin::Pause => super::CLOSE_PAUSE.into(),
        });
    }
    super::shown_changed(fe);
}

pub(super) fn tab(m: &mut Mods, d: i64) -> bool {
    let Some((_, tabs, _)) = m.list() else { return false };
    let n = tabs.len();
    if n < 2 {
        return false;
    }
    m.tab = if d > 0 { (m.tab + 1) % n } else { (m.tab + n - 1) % n };
    m.filter();
    if let Some(w) = m.window_mut() {
        (w.first, w.focus) = (0, 0);
    }
    true
}

fn search(fe: &mut FrontEnd, env: &mut FeEnv) {
    let Some((row, _, true)) = fe.ava.mods.list() else { return };
    let title = row.label.clone();
    let initial = fe.ava.mods.search.clone();
    let a = Ask {
        entry: Entry::Search,
        label: &title,
        max_len: MAX_SEARCH,
        initial,
        page: keyboard::Page::Letters,
        note: None,
    };
    ask(fe, env, a);
}

struct Ask<'a> {
    entry: Entry,
    label: &'a str,
    max_len: usize,
    initial: String,
    page: keyboard::Page,
    note: Option<String>,
}

fn ask(fe: &mut FrontEnd, env: &mut FeEnv, a: Ask) {
    let glyphs = fe.ava.glyphs.clone();
    let title = crate::game::fe::ava::bounded(a.label, limits::LABEL, glyphs.as_ref());
    let note = a.note;
    let req = TextRequest {
        requester: Requester::Provider(super::PROVIDER),
        title: "TXT_AVA_MODS_ENTRY_TITLE".into(),
        max_len: a.max_len,
        password: false,
        initial: a.initial.chars().take(a.max_len).collect(),
        page: a.page,
        line: false,
    };
    match keyboard::request_titled(fe, env, req, title, note) {
        Ok(()) => fe.ava.mods.entry = Some(a.entry),
        Err(e) => {
            fe.note(format!("mods: the keyboard: {e}"));
            fe.play_sound(SOUND_REFUSED);
        }
    }
}

pub fn update(fe: &mut FrontEnd, env: &mut FeEnv) {
    fe.ava.mods.hotkeys.frame();
    fe.ava.mods.controls.frame();
    if env.nav_idle {
        super::hotkey::pause_ready(fe, env);
    }
    if let Some(outcome) = keyboard::take_result(fe, super::PROVIDER) {
        let entry = fe.ava.mods.entry.take();
        if let (Outcome::Done(text), Some(entry)) = (outcome, entry) {
            entered(fe, env, entry, &text);
            fe.publish.extend(ALL.map(String::from));
        }
    }
    let popups = fe.popups.stack.len();
    super::succession::raise(fe, env, popups);
    let m = &mut fe.ava.mods;
    if !m.active || m.message_up || m.successions.asking.is_some() {
        return;
    }
    let Some(text) = m.messages.pop_front() else { return };
    m.message_up = true;
    env.values.set_str(crate::game::fe::popup::POPUP_BODY, text);
    env.nav_events.push(super::MESSAGE.into());
}

fn message(fe: &mut FrontEnd, text: String) {
    if fe.ava.mods.messages.len() < MAX_MESSAGES {
        fe.ava.mods.messages.push_back(text);
    }
}

fn entered(fe: &mut FrontEnd, env: &mut FeEnv, entry: Entry, text: &str) {
    match entry {
        Entry::Search => {
            fe.ava.mods.search = text.chars().take(MAX_SEARCH).collect();
            fe.ava.mods.filter();
            if let Some(w) = fe.ava.mods.window_mut() {
                (w.first, w.focus) = (0, 0);
            }
            fe.note(format!("mods: search {:?}: {} items", fe.ava.mods.search, fe.ava.mods.shown.len()));
        }
        Entry::Text { package, page, row } => {
            let Some(r) = fe.ava.mods.menu(&package).and_then(|m| m.row(&page, &row)) else { return };
            let Kind::Text { max_len, .. } = r.kind else { return };
            let t: String = text.chars().take(max_len).collect();
            edit(fe, &package, &page, &row, model::Value::Text(t.clone()), Edit::Text(t));
        }
        Entry::Number { package, page, row } => {
            let Some(r) = fe.ava.mods.menu(&package).and_then(|m| m.row(&page, &row)) else { return };
            let (parsed, lo, hi) = match r.kind {
                Kind::Number { min, max, decimals, .. } => {
                    let (lo, hi) = (model::number_text(min, decimals), model::number_text(max, decimals));
                    (model::parse_number(text, min, max, decimals), lo, hi)
                }
                Kind::Slider { min, max, step, .. } => {
                    let d = step_decimals(step);
                    let parsed = model::parse_number(text, min, max, d)
                        .map(|v| (min + ((v - min) / step).round() * step).clamp(min, max));
                    (parsed, model::number_text(min, d), model::number_text(max, d))
                }
                _ => return,
            };
            match (parsed, matches!(r.kind, Kind::Slider { .. })) {
                (Ok(v), true) => {
                    if show(fe, &package, &page, &row, model::Value::SliderText(None)) {
                        edit(fe, &package, &page, &row, model::Value::Number(v), Edit::Slider(v));
                    }
                }
                (Ok(v), false) => edit(fe, &package, &page, &row, model::Value::Number(v), Edit::Number(v)),
                (Err(why), _) => {
                    fe.note(format!("mods: {}", ssx_core::text::Text::new(why)));
                    fe.play_sound(SOUND_REFUSED);
                    message(fe, env.loc.format("TXT_AVA_MODS_NUMBER_REFUSED", &[&lo, &hi]));
                }
            }
        }
    }
}

pub fn nav_action(fe: &mut FrontEnd, name: &str) -> bool {
    match name {
        super::CONFIRM_YES if super::succession::answered(fe, true) => {}
        super::CONFIRM_NO if super::succession::answered(fe, false) => {}
        super::CONFIRM_YES => {
            if let Some((package, page, row)) = fe.ava.mods.confirm.take() {
                edit_action(fe, &package, &page, &row);
            }
        }
        super::CONFIRM_NO => {
            fe.ava.mods.confirm = None;
            fe.note("mods: the confirmation answered no");
        }
        super::MESSAGE_OK => fe.ava.mods.message_up = false,
        _ => return false,
    }
    true
}
