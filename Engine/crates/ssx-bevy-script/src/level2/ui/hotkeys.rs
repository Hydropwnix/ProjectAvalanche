use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use bevy::input::gamepad::{Gamepad, GamepadButton};
use bevy::prelude::*;
use ssx_assets::port_options::ButtonIcons;
use ssx_ui::game::GameUi;
use ssx_ui::game::fe::ava::mods::hotkey::Assigned;

use super::keys::{Input, Reading, reading};

// PORT(choice): the Mods list waits 10 s for the key or pad button the player assigns to a package's menu or action
// (Escape or the pad's B cancels at once: B is the menus' back, so no new assignment takes it; a menu key kept on the
// pad's B by an earlier build still works and is shown); the console had no packages' keys.
pub(super) const CAPTURE_FOR: Duration = Duration::from_secs(10);

enum Write {
    Key(String, Option<&'static str>),
    Colours(Vec<u32>),
}

#[derive(Default)]
pub(super) struct Hotkeys {
    loaded: bool,
    file: Option<PathBuf>,
    keys: BTreeMap<String, Input>,
    capture: Option<(String, Duration, bool)>,
    writer: Option<Sender<Write>>,
    also: BTreeMap<&'static str, Vec<String>>,
    icons: ButtonIcons,
}

pub(super) struct Pressed<'a> {
    pub keys: &'a ButtonInput<KeyCode>,
    pub pads: Vec<&'a Gamepad>,
    pub now: Duration,
}

impl Pressed<'_> {
    pub(super) fn pressed(&self) -> Vec<Input> {
        let mut out: Vec<Input> = self.keys.get_just_pressed().map(|k| Input::Key(*k)).collect();
        for p in &self.pads {
            out.extend(p.get_just_pressed().map(|b| Input::Pad(*b)));
        }
        out
    }

    fn inputs(&self) -> Vec<Input> {
        let mut out = self.pressed();
        out.retain(|i| i.id().is_some());
        out
    }
}

fn kept(keys: BTreeMap<String, String>) -> BTreeMap<String, Input> {
    keys.into_iter().filter_map(|(package, id)| Some((package, Input::of_id(&id)?))).collect()
}

impl Hotkeys {
    pub(super) fn load(&mut self, ui: &mut GameUi) {
        if self.loaded {
            return;
        }
        let Some(fe) = ui.fe.as_ref() else { return };
        self.loaded = true;
        self.file = fe.ava.options.file.clone();
        let Some(path) = self.file.clone() else { return };
        let (keys, colours) = match ssx_assets::mod_menus::read(&path) {
            Ok(kept) => kept,
            Err(e) => {
                warn!("mods: the menus' keys and colours unread ({e}); none kept");
                return;
            }
        };
        let keys = keys.unwrap_or_else(|e| {
            warn!("mods: the menus' keys refused ({e}); none kept");
            BTreeMap::new()
        });
        self.keys = kept(keys);
        self.icons = ui.loc.button_icons();
        let shown = self.keys.iter().map(|(p, k)| (p.clone(), assigned(ui, *k, &self.also))).collect();
        ui.set_mod_hotkeys(shown);
        match colours {
            Ok(c) => ui.set_mod_recent(c),
            Err(e) => warn!("mods: the recent colours refused ({e}); none kept"),
        }
    }

    pub(super) fn frame(&mut self, ui: &mut GameUi, input: &Pressed) {
        for package in ui.take_mod_hotkey_cleared() {
            self.keys.remove(&package);
            self.write(Write::Key(package, None));
        }
        if let Some(c) = ui.take_mod_recent() {
            self.write(Write::Colours(c));
        }
        let asked = ui.mod_hotkey_capture();
        match (&mut self.capture, asked) {
            (Some((p, ..)), Some(r)) if *p == r => {}
            (_, Some(r)) => self.capture = Some((r, input.now, true)),
            (_, None) => self.capture = None,
        }
        if let Some((package, since, first)) = self.capture.as_mut() {
            let package = package.clone();
            let waited = input.now.saturating_sub(*since);
            match reading(std::mem::take(first), &input.pressed(), waited, CAPTURE_FOR, |_| true) {
                Reading::Wait => {}
                Reading::Cancel => {
                    info!("mods: [{package}] no key assigned (cancelled or no key in {} s)", CAPTURE_FOR.as_secs());
                    ui.set_mod_hotkey(&package, None);
                    self.capture = None;
                }
                Reading::Take(key) => {
                    let a = assigned(ui, key, &self.also);
                    let also = a.clash.as_ref().map_or(String::new(), |c| format!(" (also {c})"));
                    info!("mods: [{package}] its menu's key is {}{also}", a.name);
                    self.keys.insert(package.clone(), key);
                    self.write(Write::Key(package.clone(), key.id()));
                    ui.set_mod_hotkey(&package, Some(a));
                    self.capture = None;
                }
            }
            return;
        }
        if ui.text_focused() || self.keys.is_empty() {
            return;
        }
        for i in input.inputs() {
            let Some(package) = self.keys.iter().find(|(_, k)| **k == i).map(|(p, _)| p.clone()) else { continue };
            if ui.mod_hotkey(&package) {
                info!("mods: [{package}] its key opens its menu");
                break;
            }
        }
    }

    pub(super) fn keys(&self) -> &BTreeMap<String, Input> {
        &self.keys
    }

    pub(super) fn set_also(&mut self, ui: &mut GameUi, also: BTreeMap<&'static str, Vec<String>>) {
        let icons = ui.loc.button_icons();
        if also == self.also && icons == self.icons {
            return;
        }
        (self.also, self.icons) = (also, icons);
        if self.loaded {
            let shown = self.keys.iter().map(|(p, k)| (p.clone(), assigned(ui, *k, &self.also))).collect();
            ui.set_mod_hotkeys(shown);
        }
    }

    fn write(&mut self, w: Write) {
        let Some(path) = self.file.clone() else { return };
        if self.writer.is_none() {
            let (tx, rx) = channel::<Write>();
            let spawned = std::thread::Builder::new().name("mod-menus-keys".into()).spawn(move || {
                while let Ok(w) = rx.recv() {
                    let r = match &w {
                        Write::Key(p, k) => ssx_assets::mod_menus::write_key(&path, p, *k),
                        Write::Colours(c) => ssx_assets::mod_menus::write_colours(&path, c),
                    };
                    if let Err(e) = r {
                        warn!("mods: the menus' keys or colours not kept: {e}");
                    }
                }
            });
            match spawned {
                Ok(_) => self.writer = Some(tx),
                Err(e) => {
                    warn!("mods: no thread to keep the menus' keys and colours ({e})");
                    return;
                }
            }
        }
        if let Some(tx) = &self.writer
            && tx.send(w).is_err()
        {
            warn!("mods: the menus' keys' writer is gone; not kept");
            self.writer = None;
        }
    }
}

fn assigned(ui: &mut GameUi, key: Input, also: &BTreeMap<&'static str, Vec<String>>) -> Assigned {
    let mut clashes: Vec<String> = key.clashes().iter().map(|k| ui.loc.text(k)).collect();
    clashes.extend(key.id().and_then(|id| also.get(id)).into_iter().flatten().cloned());
    let name = key.name(&mut ui.loc).unwrap_or_else(|| "?".to_string());
    Assigned { name, clash: (!clashes.is_empty()).then(|| clashes.join(", ")) }
}

// PORT(choice): a pad's kind for a package's prompts is read from its USB vendor id: 0x045E Microsoft (`xbox`), 0x054C
// Sony (`playstation`), 0x057E Nintendo (`nintendo`), any other `other`; the console had its own pad only.
pub(super) fn pad_kind(pad: &Gamepad) -> &'static str {
    match pad.vendor_id() {
        Some(0x045E) => "xbox",
        Some(0x054C) => "playstation",
        Some(0x057E) => "nintendo",
        _ => "other",
    }
}

pub(super) fn pad_used(pad: &Gamepad, dead: f32) -> bool {
    let triggers = [GamepadButton::LeftTrigger2, GamepadButton::RightTrigger2];
    pad.get_just_pressed().next().is_some()
        || pad.left_stick().abs().max_element() > dead
        || pad.right_stick().abs().max_element() > dead
        || triggers.iter().any(|b| pad.get(*b).unwrap_or(0.0) > dead)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_menu_key_kept_on_the_pads_b_still_works() {
        let dir = std::env::temp_dir().join(format!("ssx-bevy-hotkeys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"mod_keys": {"car": "pad:b", "bus": "num_7", "van": "pad:qq"}}"#).unwrap();
        let (file, _) = ssx_assets::mod_menus::read(&path).unwrap();
        let keys = kept(file.unwrap());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(keys.get("car"), Some(&Input::Pad(GamepadButton::East)));
        assert_eq!(keys.get("car").and_then(|k| k.row()).map(|r| r.1), Some("TXT_AVA_MODS_PAD_B"));
        assert_eq!(keys.get("bus"), Some(&Input::Key(KeyCode::Numpad7)));
        assert!(!keys.contains_key("van"));
    }
}
