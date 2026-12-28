use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

use bevy::input::gamepad::Gamepad;
use bevy::prelude::*;
use ssx_config::port_options::ButtonIcons;
use ssx_script::host::book::SettingsBook;
use ssx_script::host::book::actions::{Bound, PackageActions, Slot};
use ssx_script::host::game::{ActionEvent, GameFrame, MAX_ACTION_EVENTS};
use ssx_ui::game::GameUi;
use ssx_ui::game::fe::ava::mods::controls::{Binding, Named};
use ssx_ui::game::loc::Localization;

use super::hotkeys::CAPTURE_FOR;
use super::keys::{Input, Reading, reading};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Holder {
    Action(String, String),
    Menu(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Resolved {
    key: Option<Input>,
    pad: Option<Input>,
    held: Option<(Input, Holder)>,
}

fn player(slot: &Slot, pad: bool) -> Option<Input> {
    let Slot::Bound(id) = slot else { return None };
    Input::of_id(id).filter(|i| i.for_action() && matches!(i, Input::Pad(_)) == pad)
}

// PORT(choice): what the player bound comes first; a package's suggested key (a key no game control reads,
// `SUGGESTABLE_KEYS`) is bound only while the player has neither bound nor cleared that action's key and no binding, no
// earlier package's suggestion (the order the host started them in) and no menu key holds it — else unbound, and the
// Controls page says what holds it; no pad button is ever suggested (which ones a ride leaves free depends on the
// player's scheme). The console had no packages and no rebinding.
fn resolve(packages: &[PackageActions], menu_keys: &BTreeMap<String, Input>) -> BTreeMap<String, Vec<Resolved>> {
    let mut out: BTreeMap<String, Vec<Resolved>> = packages
        .iter()
        .map(|p| {
            let v =
                p.slots.iter().map(|(k, pad)| Resolved { key: player(k, false), pad: player(pad, true), held: None });
            (p.package.clone(), v.collect())
        })
        .collect();
    let mut order: Vec<&PackageActions> = packages.iter().collect();
    order.sort_by(|a, b| (a.order, &a.package).cmp(&(b.order, &b.package)));
    for p in order {
        for (j, (a, (k, _))) in p.actions.iter().zip(&p.slots).enumerate() {
            let suggested = a.key.as_deref().and_then(Input::of_id).filter(|i| matches!(i, Input::Key(_)));
            let (Slot::Untouched, Some(input)) = (k, suggested) else { continue };
            let holder = holder(packages, &out, input).or_else(|| {
                menu_keys.iter().find(|(_, m)| **m == input).map(|(package, _)| Holder::Menu(package.clone()))
            });
            let Some(r) = out.get_mut(&p.package).and_then(|v| v.get_mut(j)) else { continue };
            match holder {
                Some(h) => r.held = Some((input, h)),
                None => r.key = Some(input),
            }
        }
    }
    out
}

fn holder(packages: &[PackageActions], out: &BTreeMap<String, Vec<Resolved>>, input: Input) -> Option<Holder> {
    packages.iter().find_map(|p| {
        let v = out.get(&p.package)?;
        let j = v.iter().position(|r| r.key == Some(input))?;
        Some(Holder::Action(p.package.clone(), p.actions.get(j)?.id.clone()))
    })
}

fn by_input(
    packages: &[PackageActions],
    resolved: &BTreeMap<String, Vec<Resolved>>,
) -> BTreeMap<&'static str, Vec<(String, String)>> {
    let mut out: BTreeMap<&'static str, Vec<(String, String)>> = BTreeMap::new();
    for p in packages {
        let Some(v) = resolved.get(&p.package) else { continue };
        for (a, r) in p.actions.iter().zip(v) {
            for id in [r.key, r.pad].into_iter().flatten().filter_map(Input::id) {
                out.entry(id).or_default().push((p.package.clone(), a.id.clone()));
            }
        }
    }
    out
}

pub(super) type Pages = Vec<(String, String, Vec<ssx_content::manifest::Action>)>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct NamedFrom {
    serial: u64,
    menu_keys: BTreeMap<String, Input>,
    classic: bool,
    session: bool,
    icons: ButtonIcons,
}

#[derive(Default)]
pub(super) struct Actions {
    serial: Option<u64>,
    packages: Vec<PackageActions>,
    resolved: BTreeMap<String, Vec<Resolved>>,
    inputs: BTreeMap<&'static str, Vec<(String, String)>>,
    named: Option<NamedFrom>,
    capture: Option<((String, String), Duration, bool)>,
    heard: Heard,
    active: BTreeSet<&'static str>,
    held: BTreeMap<(String, String), u32>,
    released: u32,
    events: VecDeque<ActionEvent>,
    dropped: u64,
}

// PORT(choice): a package's actions are read while the ride reads its controls — a level's ride up and not held (the
// shell's hold, the pause, a session's held pads or chat), the HUD the screen with no system UI over it, no text field
// focused — and (round modmenukeys1) while the game's screens are up with no way out, exactly when a package may hold
// the menu keys (`MenuCapture::open`: no Mods screens, popup, tutorial hint, chat, text field, system UI or movie);
// beside the game's own reading (an action never takes a press from the ride or the screens; a ride whose keys a
// package holds goes on counting as the ride, so an action held down to open a menu has its release when it is let go),
// and an input held through the gate's opening or a change between the two counts from its next press, as the pause
// menu's lock on A. The console had no packages.
pub(super) struct Gate {
    pub riding: bool,
    pub hud: bool,
    pub typing: bool,
    pub menus: bool,
    pub released: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Heard {
    #[default]
    Shut,
    Ride,
    Menus,
}

impl Gate {
    fn heard(&self) -> Heard {
        if self.typing {
            Heard::Shut
        } else if self.riding && self.hud {
            Heard::Ride
        } else if self.menus {
            Heard::Menus
        } else {
            Heard::Shut
        }
    }
}

fn engages(input: Input) -> bool {
    input != Input::Pad(GamepadButton::Start)
}

impl Actions {
    pub(super) fn refresh(
        &mut self,
        book: &SettingsBook,
        menu_keys: &BTreeMap<String, Input>,
        loc: &mut Localization,
    ) -> bool {
        let serial = book.actions_serial();
        let keys_changed = self.named.as_ref().is_some_and(|n| n.menu_keys != *menu_keys);
        let icons_changed = self.named.as_ref().is_some_and(|n| n.icons != loc.button_icons());
        if self.serial == Some(serial) && !keys_changed && !icons_changed {
            return false;
        }
        self.serial = Some(serial);
        let packages = book.package_actions();
        let pages_changed = pages_of(&packages) != pages_of(&self.packages);
        let resolved = resolve(&packages, menu_keys);
        for p in &packages {
            let Some(v) = resolved.get(&p.package) else { continue };
            let mut named = |i: Option<Input>| i.and_then(|i| Some((i.id()?.to_string(), i.name(loc)?)));
            let bound = v.iter().map(|r| Bound { key: named(r.key), pad: named(r.pad) }).collect();
            if let Err(e) = book.set_bound(&p.package, bound) {
                warn!("mods: [{}] its actions' bindings not told: {e}", p.package);
            }
        }
        if resolved != self.resolved {
            self.release_all();
        }
        self.inputs = by_input(&packages, &resolved);
        (self.packages, self.resolved) = (packages, resolved);
        pages_changed
    }

    pub(super) fn pages(&self) -> Pages {
        pages_of(&self.packages)
    }

    pub(super) fn name(
        &mut self,
        ui: &mut GameUi,
        menu_keys: &BTreeMap<String, Input>,
        classic: bool,
        session: bool,
    ) -> Option<BTreeMap<&'static str, Vec<String>>> {
        let at = NamedFrom {
            serial: self.serial.unwrap_or_default(),
            menu_keys: menu_keys.clone(),
            classic,
            session,
            icons: ui.loc.button_icons(),
        };
        if self.named.as_ref() == Some(&at) {
            return None;
        }
        self.named = Some(at);
        let mut rows = BTreeMap::new();
        for p in &self.packages {
            let Some(v) = self.resolved.get(&p.package) else { continue };
            for (a, r) in p.actions.iter().zip(v) {
                let me = (p.package.clone(), a.id.clone());
                let key = r.key.map(|k| self.key_named(ui, k, &me, menu_keys));
                let pad = r.pad.map(|b| self.pad_named(ui, b, &me, menu_keys, classic, session));
                let suggestion = r.held.as_ref().map(|(k, h)| {
                    let what = self.holder_text(ui, h);
                    let name = k.name(&mut ui.loc).unwrap_or_else(|| "?".to_string());
                    ui.loc.format("TXT_AVA_MODS_CONTROLS_SUGGESTED", &[&name, &what])
                });
                let pad_icon = r.pad.and_then(Input::glyph);
                rows.insert(me, Binding { key, pad, pad_icon, suggestion });
            }
        }
        ui.set_mod_controls(rows);
        let mut also: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
        for (id, bound) in &self.inputs {
            for (p, a) in bound {
                let what = self.holder_text(ui, &Holder::Action(p.clone(), a.clone()));
                also.entry(id).or_default().push(what);
            }
        }
        Some(also)
    }

    fn holder_text(&self, ui: &mut GameUi, h: &Holder) -> String {
        match h {
            Holder::Action(package, action) => {
                let p = self.packages.iter().find(|p| p.package == *package);
                let title =
                    p.and_then(|p| p.actions.iter().find(|a| a.id == *action)).map_or(action.as_str(), |a| &a.title);
                let shown = p.map_or(package.as_str(), |p| &p.title);
                ui.loc.format("TXT_AVA_MODS_ACTION_OF", &[title, shown])
            }
            Holder::Menu(package) => {
                let shown = menu_title(ui, package);
                ui.loc.format("TXT_AVA_MODS_MENU_KEY_OF", &[&shown])
            }
        }
    }

    fn others(
        &self,
        ui: &mut GameUi,
        input: Input,
        me: &(String, String),
        menu_keys: &BTreeMap<String, Input>,
    ) -> Vec<String> {
        let mut out = Vec::new();
        let bound = input.id().and_then(|id| self.inputs.get(id)).into_iter().flatten();
        for (p, a) in bound.filter(|b| *b != me) {
            let what = self.holder_text(ui, &Holder::Action(p.clone(), a.clone()));
            out.push(ui.loc.format("TXT_AVA_MODS_CONTROLS_ALSO", &[&what]));
        }
        for (p, _) in menu_keys.iter().filter(|(_, k)| **k == input) {
            let what = self.holder_text(ui, &Holder::Menu(p.clone()));
            out.push(ui.loc.format("TXT_AVA_MODS_CONTROLS_ALSO", &[&what]));
        }
        out
    }

    fn key_named(
        &self,
        ui: &mut GameUi,
        key: Input,
        me: &(String, String),
        menu_keys: &BTreeMap<String, Input>,
    ) -> Named {
        let mut also = Vec::new();
        let game: Vec<String> = key.clashes().iter().map(|t| ui.loc.text(t)).collect();
        if !game.is_empty() {
            also.push(ui.loc.format("TXT_AVA_MODS_CONTROLS_ALSO", &[&game.join(", ")]));
        }
        if key.id().is_some_and(|id| ssx_content::manifest::actions::menu_input(id).is_some()) {
            also.push(ui.loc.text("TXT_AVA_MODS_CONTROLS_MENUS"));
        }
        also.extend(self.others(ui, key, me, menu_keys));
        Named { name: key.name(&mut ui.loc).unwrap_or_else(|| "?".to_string()), clash: !also.is_empty(), also }
    }

    fn pad_named(
        &self,
        ui: &mut GameUi,
        button: Input,
        me: &(String, String),
        menu_keys: &BTreeMap<String, Input>,
        classic: bool,
        session: bool,
    ) -> Named {
        let mut also = Vec::new();
        for c in [classic, !classic] {
            let role = button.ride_role(c).unwrap_or("TXT_AVA_MODS_ROLE_NONE");
            let role = ui.loc.text(role);
            let scheme = if c { "TXT_AVA_MODS_SCHEME_CLASSIC" } else { "TXT_AVA_MODS_SCHEME_STANDARD" };
            also.push(ui.loc.format(scheme, &[&role]));
        }
        let stick = button == Input::Pad(GamepadButton::LeftThumb);
        let quick_chat = stick || (!classic && button == Input::Pad(GamepadButton::DPadLeft));
        if quick_chat {
            also.push(ui.loc.text("TXT_AVA_MODS_CONTROLS_QUICK_CHAT"));
        }
        let menus = if button == Input::Pad(GamepadButton::Start) {
            "TXT_AVA_MODS_CONTROLS_MENUS_START"
        } else {
            "TXT_AVA_MODS_CONTROLS_MENUS"
        };
        also.push(ui.loc.text(menus));
        let others = self.others(ui, button, me, menu_keys);
        let clash = button.ride_role(classic).is_some() || (quick_chat && session) || !others.is_empty();
        also.extend(others);
        Named { name: button.name(&mut ui.loc).unwrap_or_else(|| "?".to_string()), also, clash }
    }

    pub(super) fn read(
        &mut self,
        ui: &mut GameUi,
        book: &SettingsBook,
        pressed: &[Input],
        now: Duration,
        pad_last: bool,
    ) {
        for (package, action) in ui.take_mod_controls_cleared() {
            let device = if pad_last { "pad button" } else { "key" };
            match book.set_slot(&package, &action, pad_last, Slot::Cleared) {
                Ok(()) => info!("mods: [{package}] the {device} of its action {action} cleared"),
                Err(e) => warn!("mods: [{package}] the {device} of its action {action} not cleared: {e}"),
            }
        }
        match (&mut self.capture, ui.mod_controls_capture()) {
            (Some((at, ..)), Some(r)) if *at == r => {}
            (_, Some(r)) => self.capture = Some((r, now, true)),
            (_, None) => self.capture = None,
        }
        let Some(((package, action), since, first)) = self.capture.as_mut() else { return };
        let waited = now.saturating_sub(*since);
        match reading(std::mem::take(first), pressed, waited, CAPTURE_FOR, Input::for_action) {
            Reading::Wait => return,
            Reading::Cancel => {
                info!("mods: [{package}] nothing bound to its action {action} (cancelled or nothing in 10 s)");
            }
            Reading::Take(i) => {
                let (id, pad) = (i.id().unwrap_or_default(), matches!(i, Input::Pad(_)));
                let name = i.name(&mut ui.loc).unwrap_or_else(|| id.to_string());
                match book.set_slot(package, action, pad, Slot::Bound(id.to_string())) {
                    Ok(()) => info!("mods: [{package}] its action {action} is bound to {name}"),
                    Err(e) => warn!("mods: [{package}] its action {action} is not bound: {e}"),
                }
            }
        }
        self.capture = None;
        ui.end_mod_controls_capture();
    }

    fn release_all(&mut self) {
        for ((package, action), _) in std::mem::take(&mut self.held) {
            self.push(ActionEvent { package, action, down: false, engages: false, released: self.released });
        }
        self.active.clear();
    }

    fn push(&mut self, e: ActionEvent) {
        if self.events.len() >= MAX_ACTION_EVENTS {
            self.events.pop_front();
            self.dropped += 1;
            if self.dropped.is_power_of_two() {
                warn!("mods: {} of the actions' presses dropped (the host is behind)", self.dropped);
            }
        }
        self.events.push_back(e);
    }

    pub(super) fn frame(&mut self, gate: &Gate, keys: &ButtonInput<KeyCode>, pads: &[&Gamepad]) {
        let heard = gate.heard();
        self.released = gate.released;
        if heard != self.heard {
            self.release_all();
            self.heard = heard;
        }
        if heard == Heard::Shut {
            self.release_all();
            return;
        }
        let just: Vec<Input> = keys
            .get_just_pressed()
            .map(|k| Input::Key(*k))
            .chain(pads.iter().flat_map(|p| p.get_just_pressed().map(|b| Input::Pad(*b))))
            .collect();
        for i in just {
            let Some(id) = i.id().filter(|id| self.inputs.contains_key(id)) else { continue };
            if !self.active.insert(id) {
                continue;
            }
            for a in self.inputs.get(id).cloned().unwrap_or_default() {
                let n = self.held.entry(a.clone()).or_default();
                *n += 1;
                if *n == 1 {
                    let (package, action, released) = (a.0, a.1, self.released);
                    self.push(ActionEvent { package, action, down: true, engages: engages(i), released });
                }
            }
        }
        let up = |i: Input| match i {
            Input::Key(k) => !keys.pressed(k) || keys.just_released(k),
            Input::Pad(b) => pads.iter().all(|p| !p.pressed(b) || p.just_released(b)),
        };
        let released: Vec<&'static str> =
            self.active.iter().copied().filter(|id| Input::of_id(id).is_none_or(up)).collect();
        for id in released {
            self.active.remove(id);
            for a in self.inputs.get(id).cloned().unwrap_or_default() {
                let Some(n) = self.held.get_mut(&a) else { continue };
                *n = n.saturating_sub(1);
                if *n == 0 {
                    self.held.remove(&a);
                    let (package, action, released) = (a.0, a.1, self.released);
                    self.push(ActionEvent { package, action, down: false, engages: false, released });
                }
            }
        }
    }

    pub(super) fn fill(&mut self, f: &mut GameFrame) {
        f.actions.events = self.events.drain(..).collect();
        f.actions.held = self.held.keys().cloned().collect();
    }
}

fn pages_of(packages: &[PackageActions]) -> Pages {
    packages.iter().map(|p| (p.package.clone(), p.title.clone(), p.actions.clone())).collect()
}

fn menu_title(ui: &GameUi, package: &str) -> String {
    ui.fe.as_ref().and_then(|f| f.ava.mods.menu(package)).map_or_else(|| package.to_string(), |m| m.title.clone())
}

#[cfg(test)]
mod tests;
