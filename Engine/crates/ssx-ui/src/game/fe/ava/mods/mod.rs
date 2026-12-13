pub mod colour;
pub mod controls;
pub mod hotkey;
mod input;
pub use ssx_content::menu as model;
pub mod overlay;
pub mod pointer;
pub mod sample;
mod shell;
pub mod succession;
#[cfg(test)]
mod tests;
mod view;

pub use input::{action, nav_action, update};
pub use view::build;

use std::collections::VecDeque;

use model::{Kind, Menu, Refusal, limits};

use crate::game::fe::{FeEnv, FrontEnd};

pub const PROVIDER: &str = "avamodmenu";
pub const DP: &str = "dp_ava_modmenu";
pub const DP_ROWS: &str = "dp_ava_modmenu_rows";
pub const DP_ROWS_INDEX: &str = "dp_ava_modmenu_rows_index";
pub const DP_WINDOW: &str = "dp_ava_modmenu_window";
pub const DP_DETAILS: &str = "dp_ava_modmenu_details";
pub const DP_TILES: &str = "dp_ava_modmenu_tiles";
pub const DP_TILES_INDEX: &str = "dp_ava_modmenu_tiles_index";
pub const DP_COLOUR: &str = "dp_ava_modmenu_colour";
const ALL: [&str; 8] = [DP, DP_ROWS, DP_ROWS_INDEX, DP_WINDOW, DP_DETAILS, DP_TILES, DP_TILES_INDEX, DP_COLOUR];
pub const TILE_COLUMNS: usize = 5;
pub const TILE_ROWS: usize = 3;
pub const OPEN: &str = "go_to_ava_mods";
pub const CLOSE: &str = "ava_mods_close";
pub const OPEN_PAUSE: &str = "go_to_ava_mods_pause";
pub const CLOSE_PAUSE: &str = "go_to_pause";
pub const PAUSE_ACTION: &str = "A_AvaPauseMods";
pub const CONFIRM: &str = "ava_mods_confirm";
pub const CONFIRM_YES: &str = "do_ava_mods_confirm_yes";
pub const CONFIRM_NO: &str = "do_ava_mods_confirm_no";
pub const MESSAGE: &str = "ava_mods_message";
pub const MESSAGE_OK: &str = "do_ava_mods_message_ok";
// PORT(choice): 256 events wait for the host between its takes (it takes them every frame; a player makes a few a
// second), 64 characters a list's search (the browser's), 8 messages for their popup; the console has no mods.
pub const MAX_EVENTS: usize = 256;
pub const MAX_SEARCH: usize = 64;
const MAX_MESSAGES: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Origin {
    #[default]
    Options,
    Pause,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Packages,
    Page { package: String, page: String },
    List { package: String, page: String, row: String },
    Colour { package: String, page: String, row: String },
}

pub use model::{CanvasKey, Edit, Event, InputKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub first: usize,
    pub focus: usize,
    pub rows: usize,
}

impl Default for Window {
    fn default() -> Self {
        Window { first: 0, focus: 0, rows: 9 }
    }
}

impl Window {
    pub fn selected(&self) -> usize {
        self.first + self.focus
    }

    pub fn show_tile(&mut self, at: usize, len: usize) {
        let at = at.min(len.saturating_sub(1));
        let (row, rows) = (at / TILE_COLUMNS, TILE_ROWS);
        let mut top = self.first / TILE_COLUMNS;
        if row < top {
            top = row;
        } else if row >= top + rows {
            top = row + 1 - rows;
        }
        let last_top = len.saturating_sub(1) / TILE_COLUMNS;
        top = top.min(last_top.saturating_sub(rows - 1));
        self.first = top * TILE_COLUMNS;
        self.focus = at - self.first.min(at);
    }

    pub fn show(&mut self, at: usize, len: usize) {
        let rows = self.rows.max(1);
        let at = at.min(len.saturating_sub(1));
        if at < self.first {
            self.first = at;
        } else if at >= self.first + rows {
            self.first = at + 1 - rows;
        }
        self.first = self.first.min(len.saturating_sub(rows));
        self.focus = at - self.first.min(at);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageEntry {
    pub row: usize,
    pub part: u8,
}

pub fn page_entries(p: &model::Page) -> Vec<PageEntry> {
    let mut out = Vec::with_capacity(p.rows.len());
    for (k, r) in p.rows.iter().enumerate() {
        for part in 0..r.cells().min(usize::from(limits::CANVAS_ROWS)) {
            out.push(PageEntry { row: k, part: part as u8 });
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Entry {
    Number { package: String, page: String, row: String },
    Text { package: String, page: String, row: String },
    Search,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Level {
    place: Place,
    window: Window,
}

#[derive(Clone, Debug, Default)]
pub struct Mods {
    pub menus: Vec<Menu>,
    pub active: bool,
    pub origin: Origin,
    stack: Vec<Level>,
    tab: usize,
    search: String,
    shown: Vec<usize>,
    rows: usize,
    entry: Option<Entry>,
    confirm: Option<(String, String, String)>,
    messages: VecDeque<String>,
    message_up: bool,
    events: Vec<Event>,
    open_package: Option<(String, String)>,
    colour: colour::Editor,
    pub recent: Vec<u32>,
    pub recent_changed: bool,
    pending: Option<String>,
    pub hotkeys: hotkey::Hotkeys,
    pub controls: controls::Controls,
    pub overlay: overlay::MenuOverlay,
    pub successions: succession::Successions,
}

impl Mods {
    pub fn holds_input(&self) -> bool {
        self.hotkeys.holds_input() || self.controls.holds_input()
    }

    pub fn listed(&self) -> bool {
        !self.menus.is_empty() || self.successions.any()
    }

    pub fn menu(&self, package: &str) -> Option<&Menu> {
        self.menus.iter().find(|m| m.package == package)
    }

    pub fn place(&self) -> &Place {
        self.stack.last().map_or(&Place::Packages, |l| &l.place)
    }

    fn window(&self) -> Window {
        self.stack.last().map_or(Window { rows: self.rows.max(1), ..Window::default() }, |l| l.window)
    }

    fn window_mut(&mut self) -> Option<&mut Window> {
        self.stack.last_mut().map(|l| &mut l.window)
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    fn list(&self) -> Option<(&model::Row, &[model::Tab], bool)> {
        let Place::List { package, page, row } = self.place() else { return None };
        let r = self.menu(package)?.row(page, row)?;
        match &r.kind {
            Kind::List { tabs, search, .. } => Some((r, tabs.as_slice(), *search)),
            _ => None,
        }
    }

    pub fn tiles(&self) -> bool {
        self.list().is_some_and(|(r, _, _)| matches!(r.kind, Kind::List { tiles: true, .. }))
    }

    fn entries(&self) -> Option<Vec<PageEntry>> {
        let Place::Page { package, page } = self.place() else { return None };
        let p = self.menu(package)?.page(page)?;
        Some(page_entries(p))
    }

    fn len(&self) -> usize {
        match self.place() {
            Place::Packages => self.menus.len(),
            Place::Page { .. } => self.entries().map_or(0, |e| e.len()),
            Place::List { .. } => self.shown.len(),
            Place::Colour { .. } => 0,
        }
    }

    fn rows_shown(&self) -> bool {
        !self.tiles() && !matches!(self.place(), Place::Colour { .. })
    }

    fn scroll_shown(&self) -> bool {
        self.rows_shown() && self.len() > self.window().rows
    }

    fn focusable(&self) -> Vec<bool> {
        match self.place() {
            Place::Packages => vec![true; self.menus.len()],
            Place::Page { package, page } => match self.menu(package).and_then(|m| m.page(page)) {
                Some(p) => page_entries(p).iter().map(|e| e.part == 0 && p.rows[e.row].focusable()).collect(),
                None => Vec::new(),
            },
            Place::List { .. } => vec![true; self.shown.len()],
            Place::Colour { .. } => Vec::new(),
        }
    }

    // PORT(choice): a list's search keeps the items whose label or value holds the typed text, without regard to case
    // (as the server browser's search); the console has no lists of a package's.
    fn filter(&mut self) {
        let needle = self.search.to_lowercase();
        let shown = match self.list() {
            Some((_, tabs, _)) => match tabs.get(self.tab) {
                Some(t) => t
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(_, i)| {
                        needle.is_empty()
                            || i.label.to_lowercase().contains(&needle)
                            || i.value.to_lowercase().contains(&needle)
                    })
                    .map(|(k, _)| k)
                    .collect(),
                None => Vec::new(),
            },
            None => Vec::new(),
        };
        self.shown = shown;
    }

    pub(crate) fn push_event(&mut self, e: Event) -> Result<(), String> {
        if self.events.len() >= MAX_EVENTS {
            return Err(format!("{MAX_EVENTS} events wait for the host; {e:?} dropped"));
        }
        self.events.push(e);
        Ok(())
    }
}

pub fn set_menus(fe: &mut FrontEnd, menus: Vec<Menu>) -> Vec<Refusal> {
    let mut refused = Vec::new();
    let mut kept: Vec<Menu> = Vec::new();
    for m in menus {
        if kept.len() >= limits::MENUS {
            refused.push(Refusal { at: m.package.clone(), why: format!("more than {} menus", limits::MENUS) });
            continue;
        }
        if kept.iter().any(|k| k.package == m.package) {
            refused.push(Refusal { at: m.package.clone(), why: "a second menu of the package".into() });
            continue;
        }
        match m.check() {
            Ok(()) => kept.push(m),
            Err(r) => refused.push(r),
        }
    }
    for r in &refused {
        fe.note(format!("mods: a menu refused: {}", ssx_core::text::Text::new(r.to_string())));
    }
    fe.ava.mods.menus = kept;
    revalidate(fe);
    refused
}

pub fn set_value(fe: &mut FrontEnd, package: &str, page: &str, row: &str, value: model::Value) -> Result<(), Refusal> {
    let Some(m) = fe.ava.mods.menus.iter_mut().find(|m| m.package == package) else {
        return Err(Refusal { at: package.to_string(), why: "no menu of this package".into() });
    };
    let list = matches!(value, model::Value::Tabs(_));
    m.set(page, row, value)?;
    if list {
        revalidate(fe);
    }
    if fe.ava.mods.active {
        fe.publish.extend(ALL.map(String::from));
    }
    Ok(())
}

fn revalidate(fe: &mut FrontEnd) {
    let m = &mut fe.ava.mods;
    let exists = |menus: &[Menu], p: &Place| match p {
        Place::Packages => true,
        Place::Page { package, page } => menus.iter().any(|x| x.package == *package && x.page(page).is_some()),
        Place::List { package, page, row } => menus
            .iter()
            .find(|x| x.package == *package)
            .and_then(|x| x.row(page, row))
            .is_some_and(|r| matches!(r.kind, Kind::List { .. })),
        Place::Colour { package, page, row } => menus
            .iter()
            .find(|x| x.package == *package)
            .and_then(|x| x.row(page, row))
            .is_some_and(|r| matches!(r.kind, Kind::Colour { .. }) && r.enabled),
    };
    let keep = m.stack.iter().take_while(|l| exists(&m.menus, &l.place)).count();
    let closed = keep < m.stack.len();
    m.stack.truncate(keep);
    if let Some((_, tabs, _)) = m.list()
        && m.tab >= tabs.len()
    {
        m.tab = 0;
    }
    m.filter();
    let (len, tiles) = (m.len(), m.tiles());
    if let Some(w) = m.window_mut() {
        let at = w.selected();
        if tiles { w.show_tile(at, len) } else { w.show(at, len) }
    }
    if closed {
        fe.note("mods: an open place is gone from the host's menus; closed back");
        shown_changed(fe);
    }
    if fe.ava.mods.active {
        fe.publish.extend(ALL.map(String::from));
    }
}

pub fn open(fe: &mut FrontEnd, env: &mut FeEnv, origin: Origin) {
    let m = &mut fe.ava.mods;
    m.origin = origin;
    m.stack = vec![Level { place: Place::Packages, window: Window { rows: m.rows.max(1), ..Window::default() } }];
    m.confirm = None;
    fe.note(format!("mods: the Mods list opened from {origin:?} ({} menus)", fe.ava.mods.menus.len()));
    env.nav_events.push(match origin {
        Origin::Options => OPEN.into(),
        Origin::Pause => OPEN_PAUSE.into(),
    });
}

pub fn open_page(fe: &mut FrontEnd, env: &mut FeEnv, origin: Origin, package: &str) {
    let m = &mut fe.ava.mods;
    let Some(at) = m.menus.iter().position(|x| x.package == package) else { return };
    let page = m.menus[at].pages.first().map(|p| p.id.clone()).unwrap_or_default();
    open(fe, env, origin);
    let m = &mut fe.ava.mods;
    let rows = m.rows.max(1);
    if let Some(l) = m.stack.first_mut() {
        l.window.show(at, m.menus.len());
    }
    m.stack.push(Level {
        place: Place::Page { package: package.into(), page },
        window: Window { rows, ..Window::default() },
    });
    let focusable = m.focusable();
    if let (Some(first), Some(w)) = (focusable.iter().position(|&f| f), m.window_mut()) {
        w.show(first, focusable.len());
    }
}

pub fn activate(fe: &mut FrontEnd) {
    fe.ava.mods.active = true;
    if fe.ava.mods.stack.is_empty() {
        let rows = fe.ava.mods.rows.max(1);
        fe.ava.mods.stack.push(Level { place: Place::Packages, window: Window { rows, ..Window::default() } });
    }
    revalidate(fe);
    shown_changed(fe);
}

pub fn deactivate(fe: &mut FrontEnd, env: &mut FeEnv) {
    fe.ava.mods.active = false;
    fe.ava.mods.stack.clear();
    fe.ava.mods.entry = None;
    fe.ava.mods.confirm = None;
    fe.ava.mods.messages.clear();
    fe.ava.mods.message_up = false;
    super::keyboard::withdraw(fe, env, PROVIDER);
    shown_changed(fe);
}

fn shown_changed(fe: &mut FrontEnd) {
    let now = match fe.ava.mods.place().clone() {
        _ if !fe.ava.mods.active => None,
        Place::Page { package, page } | Place::List { package, page, .. } | Place::Colour { package, page, .. } => {
            Some((package, page))
        }
        Place::Packages => None,
    };
    let was = fe.ava.mods.open_package.clone();
    if was == now {
        return;
    }
    if let Some((p, _)) = was.filter(|(p, _)| now.as_ref().is_none_or(|(n, _)| n != p)) {
        note_event(fe, Event::Closed { package: p });
    }
    fe.ava.mods.open_package = now.clone();
    if let Some((package, page)) = now {
        note_event(fe, Event::Opened { package, page });
    }
}

fn note_event(fe: &mut FrontEnd, e: Event) {
    let line = format!("mods: event {}", ssx_core::text::Text::new(format!("{e:?}")));
    let r = fe.ava.mods.push_event(e);
    fe.note(match r {
        Ok(()) => line,
        Err(why) => format!("mods: ERROR {}", ssx_core::text::Text::new(why)),
    });
}

impl crate::game::GameUi {
    pub fn set_mod_menus(&mut self, menus: Vec<Menu>) -> Vec<Refusal> {
        let mut refused = Vec::new();
        self.fe_call(|fe, _| refused = set_menus(fe, menus));
        refused
    }

    pub fn set_mod_menu_value(
        &mut self,
        package: &str,
        page: &str,
        row: &str,
        value: model::Value,
    ) -> Result<(), Refusal> {
        let mut out = Err(Refusal { at: String::new(), why: "no front end".into() });
        self.fe_call(|fe, _| out = set_value(fe, package, page, row, value));
        out
    }

    pub fn take_mod_menu_events(&mut self) -> Vec<Event> {
        self.fe.as_mut().map(|f| f.ava.mods.take_events()).unwrap_or_default()
    }

    pub fn mod_menu_search(&self) -> bool {
        self.fe.as_ref().is_some_and(|f| f.ava.mods.active && f.ava.mods.list().is_some_and(|(_, _, s)| s))
    }

    pub fn mod_menu_active(&self) -> bool {
        self.fe.as_ref().is_some_and(|f| f.ava.mods.active)
    }
}
