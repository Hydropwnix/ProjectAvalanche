mod actions;
mod draw;
mod hotkeys;
pub(in crate::script) mod keys;
mod providers;
mod settings;

use std::collections::{BTreeMap, BTreeSet};

use bevy::ecs::system::SystemParam;
use bevy::input::gamepad::Gamepad;
use bevy::prelude::*;
use ssx_content::menu::{CONTROLS_PAGE, Event, InputKind, Kind, Menu, Page, Row, SETTINGS_PAGE, Value};
use ssx_script::host::game::ui::{
    CanvasView, GLOBE_LEVELS, MAX_QUEUE, MenuOrder, PAD_INPUTS, PAD_KINDS, UiFrame, UiOrders, ValueOrder,
};
use ssx_script::host::game::{Draw, GameFrame};
use ssx_script::host::settings::PageValues;
use ssx_ui::game::GameUi;

pub(in crate::script) use draw::draw;

use super::{Level2, ModSettings};
use crate::shell::game_mode::GameUiRes;

type CanvasKey = (String, String, String);

// PORT(choice): `ui.getPad`'s input is the pad once one of its buttons is pressed or a stick or trigger is past half
// its travel (a resting stick's drift is not use), the keyboard once a key or a mouse button is; the console had its
// pad only.
const PAD_USED: f32 = 0.5;

#[derive(Default)]
pub(in crate::script) struct Menus {
    host: Vec<MenuOrder>,
    pages: Vec<PageValues>,
    dirty: bool,
    handed: bool,
    packages: Vec<String>,
    values: Vec<ValueOrder>,
    open: Vec<(String, String)>,
    close: Vec<String>,
    canvases: BTreeMap<CanvasKey, Vec<Draw>>,
    frame: UiFrame,
    dropped: u64,
    hotkeys: hotkeys::Hotkeys,
    actions: actions::Actions,
    last_pad: Option<Entity>,
    generated: draw::Generated,
    providers: providers::Providers,
}

impl Menus {
    pub(in crate::script) fn take(&mut self, o: &mut UiOrders) {
        if let Some(menus) = o.menus.take() {
            self.host = menus;
            self.dirty = true;
        }
        self.values.append(&mut o.values);
        self.open.append(&mut o.open);
        self.close.append(&mut o.close);
        for c in o.canvases.drain(..) {
            self.canvases.insert((c.package, c.page, c.row), c.draws);
        }
        self.providers.take(&mut o.providers);
    }

    pub(in crate::script) fn clear(&mut self) {
        self.host.clear();
        self.values.clear();
        self.open.clear();
        self.close.clear();
        self.canvases.clear();
        self.frame.events.clear();
        (self.dirty, self.frame.resend) = (true, true);
        self.providers.clear();
    }

    pub(in crate::script) fn fill(&mut self, f: &mut GameFrame) {
        f.ui = self.frame.clone();
        self.frame.events.clear();
        self.frame.resend = false;
        self.actions.fill(f);
        self.providers.fill(f);
    }

    pub(in crate::script) fn last_pad(&self) -> Option<Entity> {
        self.last_pad
    }

    fn route(&mut self, e: Event, settings: &mut ModSettings, ui: &GameUi) {
        if !matches!(e, Event::RowInput { .. }) {
            info!("mods: {}", ssx_core::text::Text::new(format!("{e:?}")));
        }
        if let Event::Edit { package, page, row, edit } = &e {
            if page == SETTINGS_PAGE {
                let Some(pv) = self.pages.iter().find(|p| p.package == *package) else { return };
                if let Some((name, v)) = settings::edit(pv, row, edit)
                    && let Err(why) = settings.set(package.clone(), name.clone(), v)
                {
                    warn!("mods: [{package}] the setting {name} is not set: {}", ssx_core::text::Text::new(why));
                    if let Some(value) = settings::shown(pv, row) {
                        let (package, page, row) = (package.clone(), page.clone(), row.clone());
                        self.values.push(ValueOrder { package, page, row, value });
                    }
                }
                return;
            }
            self.keep_shown(ui, package, page, row);
        }
        if !self.host.iter().any(|o| o.package == e.package() && o.menu.is_some()) {
            return;
        }
        if let Event::RowInput { package, page, row, dx, dy, kind } = &e
            && let Some(Event::RowInput { package: p, page: g, row: r, dx: x, dy: y, kind: k }) =
                self.frame.events.last_mut()
            && (&*p, &*g, &*r, &*k) == (package, page, row, kind)
        {
            (*x, *y) = match kind {
                InputKind::Drag => ((*x + dx).clamp(-1e4, 1e4), (*y + dy).clamp(-1e4, 1e4)),
                InputKind::Stick => (*dx, *dy),
            };
            return;
        }
        if self.frame.events.len() >= MAX_QUEUE {
            self.dropped += 1;
            if self.dropped.is_power_of_two() {
                warn!("mods: {} of the menus' events dropped (the host is behind)", self.dropped);
            }
            return;
        }
        self.frame.events.push(e);
    }

    fn keep_shown(&mut self, ui: &GameUi, package: &str, page: &str, row: &str) {
        let Some(r) = ui.fe.as_ref().and_then(|f| f.ava.mods.menu(package)).and_then(|m| m.row(page, row)) else {
            return;
        };
        let v = match &r.kind {
            Kind::Toggle { on } => Value::Bool(*on),
            Kind::Choice { index, .. } => Value::Index(*index),
            Kind::Slider { value, .. } | Kind::Number { value, .. } => Value::Number(*value),
            Kind::Text { value, .. } => Value::Text(value.clone()),
            Kind::Colour { value, .. } => Value::Colour(*value),
            _ => return,
        };
        if let Some(m) = self.host.iter_mut().find(|o| o.package == package).and_then(|o| o.menu.as_mut())
            && let Err(r) = m.set(page, row, v)
        {
            warn!("mods: [{package}] the host's copy of {page}/{row} differs from the shown row: {r}");
        }
    }

    fn settings_pages(&mut self, pages: &[PageValues], ui: &mut GameUi) {
        if pages == self.pages.as_slice() {
            return;
        }
        let same = pages.len() == self.pages.len()
            && pages.iter().zip(&self.pages).all(|(a, b)| a.package == b.package && a.page == b.page);
        if !same || self.dirty {
            self.pages = pages.to_vec();
            self.dirty = true;
            return;
        }
        for (old, new) in self.pages.iter().zip(pages) {
            for (row, v) in settings::changed(old, new) {
                if let Err(r) = ui.set_mod_menu_value(&new.package, SETTINGS_PAGE, &row, v) {
                    warn!("mods: [{}] a setting's value not shown: {r}", new.package);
                }
            }
        }
        self.pages = pages.to_vec();
    }

    fn hand(&mut self, ui: &mut GameUi) {
        let title = ui.loc.text("TXT_AVA_MODS_SETTINGS");
        let help = ui.loc.text("TXT_AVA_MODS_SETTINGS_HELP");
        let controls_title = ui.loc.text("TXT_AVA_MODS_CONTROLS");
        let controls_help = ui.loc.text("TXT_AVA_MODS_CONTROLS_HELP");
        let controls = self.actions.pages();
        let names: BTreeSet<&str> = self
            .host
            .iter()
            .map(|o| o.package.as_str())
            .chain(self.pages.iter().map(|p| p.package.as_str()))
            .chain(controls.iter().map(|(p, ..)| p.as_str()))
            .collect();
        let mut menus: Vec<Menu> = Vec::new();
        for name in names {
            let order = self.host.iter().find(|o| o.package == name);
            if order.is_some_and(|o| o.hidden) {
                continue; // (`ui.hideFromMods`: a menu of its own instead)
            }
            let pv = self.pages.iter().find(|p| p.package == name);
            let actions = controls.iter().find(|(p, ..)| p == name);
            let (shown, about) = match (order, pv, actions) {
                (Some(o), ..) => (o.title.as_str(), o.about.as_str()),
                (None, Some(p), _) => (p.title.as_str(), p.about.as_str()),
                (None, None, Some((_, t, _))) => (t.as_str(), ""),
                (None, None, None) => (name, ""),
            };
            let mut menu = order.and_then(|o| o.menu.clone()).unwrap_or_else(|| Menu {
                package: name.to_string(),
                title: shown.to_string(),
                description: about.to_string(),
                pages: Vec::new(),
            });
            if let Some(pv) = pv {
                let page = settings::page(pv, &title, shown);
                if let Some(first) = menu.pages.first_mut() {
                    first.rows.push(Row {
                        id: SETTINGS_PAGE.to_string(),
                        label: title.clone(),
                        description: help.clone(),
                        enabled: true,
                        picture: None,
                        input: false,
                        kind: Kind::Page { target: SETTINGS_PAGE.to_string() },
                    });
                }
                menu.pages.push(page);
            }
            if let Some((_, _, list)) = actions {
                let rows = list.iter().map(|a| Row {
                    id: a.id.clone(),
                    label: a.title.clone(),
                    description: a.description.clone(),
                    enabled: true,
                    picture: None,
                    input: false,
                    kind: Kind::Binding,
                });
                let page = Page {
                    id: CONTROLS_PAGE.to_string(),
                    title: controls_title.clone(),
                    subtitle: shown.to_string(),
                    rows: rows.collect(),
                };
                if let Some(first) = menu.pages.first_mut() {
                    first.rows.push(Row {
                        id: CONTROLS_PAGE.to_string(),
                        label: controls_title.clone(),
                        description: controls_help.clone(),
                        enabled: true,
                        picture: None,
                        input: false,
                        kind: Kind::Page { target: CONTROLS_PAGE.to_string() },
                    });
                }
                menu.pages.push(page);
            }
            if !menu.pages.is_empty() {
                menus.push(menu);
            }
        }
        self.dirty = false;
        if menus.is_empty() && !self.handed {
            return;
        }
        menus.sort_by_cached_key(|m| (m.title.to_lowercase(), m.package.clone()));
        let packages: Vec<String> = menus.iter().map(|m| m.package.clone()).collect();
        if packages != self.packages || !self.handed {
            info!("mods: the Mods list holds {} packages' menus ({})", packages.len(), packages.join(", "));
        }
        self.packages = packages;
        for r in ui.set_mod_menus(menus) {
            warn!("mods: a menu is refused: {}", ssx_core::text::Text::new(r.to_string()));
        }
        self.handed = true;
    }
}

#[derive(SystemParam)]
pub(in crate::script) struct Inputs<'w, 's> {
    keys: Res<'w, ButtonInput<KeyCode>>,
    mouse: Res<'w, ButtonInput<MouseButton>>,
    pads: Query<'w, 's, (Entity, &'static Gamepad)>,
    time: Res<'w, Time<Real>>,
    level: Option<Res<'w, crate::shell::game_level::LevelGame>>,
    ride: Option<Res<'w, crate::ride::Ride>>,
    live: Option<Res<'w, crate::shell::live::LiveSession>>,
    capture: Option<Res<'w, crate::shell::game_mode::MenuCapture>>,
}

pub(in crate::script) fn run(
    mut l2: ResMut<Level2>,
    mut ui: ResMut<GameUiRes>,
    mut settings: ResMut<ModSettings>,
    i: Inputs,
) {
    for (package, line) in settings.refresh() {
        warn!("mods: [{package}] {}", ssx_core::text::Text::new(line));
    }
    let (m, ui) = (&mut l2.ui, &mut ui.0);
    if ui.fe.is_none() {
        return;
    }
    m.providers.run(ui);
    m.hotkeys.load(ui);
    // (the mods' hotkeys and actions: none while the logo intro has the screen, till its wipe is half done)
    if crate::ui::intro::input_locked() {
        return;
    }
    if i.keys.get_just_pressed().next().is_some() || i.mouse.get_just_pressed().next().is_some() {
        m.frame.pad.input = PAD_INPUTS[0];
    }
    for (e, pad) in &i.pads {
        if hotkeys::pad_used(pad, PAD_USED) {
            (m.last_pad, m.frame.pad.input) = (Some(e), PAD_INPUTS[1]);
        }
    }
    let pad = m.last_pad.and_then(|e| i.pads.get(e).ok()).or_else(|| i.pads.iter().next());
    m.frame.pad.kind = pad.map_or(PAD_KINDS[0], |(_, p)| hotkeys::pad_kind(p));
    let pressed =
        hotkeys::Pressed { keys: &i.keys, pads: i.pads.iter().map(|(_, p)| p).collect(), now: i.time.elapsed() };
    m.hotkeys.frame(ui, &pressed);
    if m.actions.refresh(settings.book(), m.hotkeys.keys()) {
        m.dirty = true;
    }
    let pad_last = m.frame.pad.input == PAD_INPUTS[1];
    m.actions.read(ui, settings.book(), &pressed.pressed(), pressed.now, pad_last);
    let classic = ui.values.int(ssx_ui::game::values::id::SETTINGS_GAMEPLAY_CONTROLLER_SCHEME) != 0;
    if let Some(also) = m.actions.name(ui, m.hotkeys.keys(), classic, i.live.is_some()) {
        m.hotkeys.set_also(ui, also);
    }
    let gate = actions::Gate {
        riding: i.level.is_some()
            && i.ride.as_ref().is_some_and(|r| !r.hold && !r.paused && !r.pads_held && !r.chat_held),
        hud: ui.fe.as_ref().is_some_and(|f| f.screen == ssx_ui::game::fe::screens::id::HUD && !f.pads.system_ui),
        typing: ui.text_focused(),
        menus: i.capture.as_ref().is_some_and(|c| c.open()),
    };
    m.actions.frame(&gate, &i.keys, &pressed.pads);
    let mine: Vec<&str> = m.packages.iter().map(String::as_str).collect();
    let events = ui.take_mod_menu_events_of(&mine);
    for e in events {
        m.route(e, &mut settings, ui);
    }
    m.settings_pages(&settings.pages, ui);
    if m.dirty {
        m.hand(ui);
    }
    for v in std::mem::take(&mut m.values) {
        if let Some(menu) = m.host.iter_mut().find(|o| o.package == v.package).and_then(|o| o.menu.as_mut()) {
            let _ = menu.set(&v.page, &v.row, v.value.clone());
        }
        if let Err(r) = ui.set_mod_menu_value(&v.package, &v.page, &v.row, v.value) {
            warn!("mods: [{}] a value not shown: {}", v.package, ssx_core::text::Text::new(r.to_string()));
        }
    }
    for (package, page) in std::mem::take(&mut m.open) {
        ui.open_mod_menu_page(&package, &page);
    }
    for package in std::mem::take(&mut m.close) {
        ui.close_mod_menu(&package);
    }
    let stick = i.pads.iter().map(|(_, p)| p.right_stick()).max_by(|a, b| a.length().total_cmp(&b.length()));
    if let Some(s) = stick
        && ui.mod_menu_overlay().is_some_and(|o| o.input.is_some())
    {
        ui.mod_menu_stick(s.x, s.y);
    }
    m.frame.shown = ui.mod_menu_shown();
    m.frame.canvases = ui.mod_menu_overlay().map_or_else(Vec::new, |o| {
        o.items
            .iter()
            .filter_map(|it| match it {
                ssx_ui::game::fe::ava::mods::overlay::Item::Canvas { package, page, row, rect, focused, .. } => {
                    Some(CanvasView {
                        package: package.clone(),
                        page: page.clone(),
                        row: row.clone(),
                        width: rect[2],
                        height: rect[3],
                        focused: *focused,
                    })
                }
                _ => None,
            })
            .collect()
    });
    let shown: BTreeSet<CanvasKey> =
        m.frame.canvases.iter().map(|c| (c.package.clone(), c.page.clone(), c.row.clone())).collect();
    m.canvases.retain(|k, _| shown.contains(k));
    let front_end = i.level.is_none() && i.ride.is_none();
    m.frame.globe = ui
        .mod_globe_level()
        .filter(|_| front_end)
        .and_then(|l| l.checked_sub(2))
        .and_then(|k| GLOBE_LEVELS.get(k as usize).copied());
}
