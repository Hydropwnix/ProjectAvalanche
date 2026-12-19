use ssx_assets::port_options::ButtonIcons;

use crate::avm1::object::Kind;
use crate::avm1::value::{Str, Value};
use crate::avm1::{Ctx, Vm};
use crate::display::Player;
use crate::library::Library;

pub const MAX_CALLOUTS: usize = 256;

const CALLOUT_CLASS: &str = "_global.components.ButtonCallout";
const CONTROLLER_CLASS: &str = "_global.ControllerSettings";

#[derive(Clone, Debug, Default)]
pub struct IconPatch {
    callouts: Vec<(usize, Str)>,
    console_type: Option<Str>,
}

impl IconPatch {
    pub fn written(&self) -> bool {
        !self.callouts.is_empty() || self.console_type.is_some()
    }

    // PORT(choice): the PlayStation 3's pictures through the Xbox path: the movies' own `ICON_PROPERTIES_PS3[i].url`
    // and `CONSOLE_TYPE_PS3` written into `ICON_PROPERTIES_XENON[i].url` and `CONSOLE_TYPE_XBOX` (the same holders and
    // sizes), `_global.platform` left XENON (the boot logo's PS3 layout, `IsCircleAdvance`, the scripts' platform
    // unchanged); the PlayStation 3's build drew them through `mcIconPS3` with `_global.platform` "PS3".
    pub fn sync(&mut self, vm: &mut Vm, lib: &mut Library, player: &mut Player, icons: ButtonIcons) {
        if !icons.is_playstation() && !self.written() {
            return;
        }
        let callout = vm.peek_path(lib, player, CALLOUT_CLASS);
        let controller = vm.peek_path(lib, player, CONTROLLER_CLASS);
        let mut cx = vm.ctx(lib, player);
        if icons.is_playstation() {
            if let Some(class) = callout {
                self.callouts_to_playstation(&mut cx, &class);
            }
            if let Some(class) = controller {
                self.controller_to_playstation(&mut cx, &class);
            }
        } else {
            let callouts = std::mem::take(&mut self.callouts);
            if let Some(class) = callout {
                self.callouts = put_back_callouts(&mut cx, &class, callouts);
            }
            if let (Some(class), Some(movies)) = (controller, self.console_type.take()) {
                let (xbox, ps3) = (string(&cx, &class, "CONSOLE_TYPE_XBOX"), string(&cx, &class, "CONSOLE_TYPE_PS3"));
                if xbox.is_some() && xbox == ps3 && !write(&mut cx, &class, "CONSOLE_TYPE_XBOX", movies.clone()) {
                    self.console_type = Some(movies);
                }
            }
        }
    }

    fn callouts_to_playstation(&mut self, cx: &mut Ctx, class: &Value) {
        for (i, xbox, ps3) in entries(cx, class) {
            let (Some(x), Some(p)) = (string(cx, &xbox, "url"), string(cx, &ps3, "url")) else { continue };
            if x == p {
                continue;
            }
            if write(cx, &xbox, "url", p) {
                self.callouts.retain(|(k, _)| *k != i);
                self.callouts.push((i, x));
            }
        }
    }

    fn controller_to_playstation(&mut self, cx: &mut Ctx, class: &Value) {
        let (Some(x), Some(p)) = (string(cx, class, "CONSOLE_TYPE_XBOX"), string(cx, class, "CONSOLE_TYPE_PS3")) else {
            return;
        };
        if x != p && write(cx, class, "CONSOLE_TYPE_XBOX", p) {
            self.console_type = Some(x);
        }
    }
}

fn put_back_callouts(cx: &mut Ctx, class: &Value, callouts: Vec<(usize, Str)>) -> Vec<(usize, Str)> {
    let entries = entries(cx, class);
    let mut refused = Vec::new();
    for (i, movies) in callouts {
        let Some((_, xbox, ps3)) = entries.iter().find(|(k, _, _)| *k == i) else { continue };
        let (x, p) = (string(cx, xbox, "url"), string(cx, ps3, "url"));
        if x.is_some() && x == p && !write(cx, xbox, "url", movies.clone()) {
            refused.push((i, movies));
        }
    }
    refused
}

fn write(cx: &mut Ctx, obj: &Value, name: &str, value: Str) -> bool {
    let done = cx.set_member(obj, name, Value::String(value)).is_ok();
    if !done {
        cx.vm.diag.note("button icons", &format!("{name} not written"));
    }
    done
}

fn entries(cx: &Ctx, class: &Value) -> Vec<(usize, Value, Value)> {
    let table = |name: &str| match cx.peek_member(class, name).as_ref().and_then(|t| cx.kind_of(t)) {
        Some(Kind::Array(a)) => a.iter().take(MAX_CALLOUTS).cloned().collect(),
        _ => Vec::new(),
    };
    let (xbox, ps3): (Vec<Value>, Vec<Value>) = (table("ICON_PROPERTIES_XENON"), table("ICON_PROPERTIES_PS3"));
    xbox.into_iter()
        .zip(ps3)
        .enumerate()
        .filter(|(_, (x, p))| x.as_object().is_some() && p.as_object().is_some())
        .map(|(i, (x, p))| (i, x, p))
        .collect()
}

fn string(cx: &Ctx, obj: &Value, name: &str) -> Option<Str> {
    match cx.peek_member(obj, name)? {
        Value::String(s) => Some(s),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display::tests::empty_lib;

    const XBOX: [Option<&str>; 3] =
        [None, Some("assets/button_icons/button_xbox_a.dds"), Some("assets/button_icons/button_xbox_b.dds")];
    const PS3: [Option<&str>; 3] =
        [None, Some("assets/button_icons/button_ps3_x.dds"), Some("assets/button_icons/button_ps3_circle.dds")];

    fn table(cx: &mut Ctx, urls: [Option<&str>; 3]) -> Value {
        let mut entries = Vec::new();
        for url in urls {
            let e = Value::Object(cx.new_object());
            if let Some(u) = url {
                cx.set_member(&e, "url", Value::String(u.into())).unwrap();
            }
            cx.set_member(&e, "width", Value::Number(36.0)).unwrap();
            entries.push(e);
        }
        Value::Object(cx.new_array(entries))
    }

    fn world(controller: bool) -> (Vm, Library, Player) {
        let (mut vm, mut lib, mut player) = (Vm::new(), empty_lib(), Player::new());
        {
            let mut cx = vm.ctx(&mut lib, &mut player);
            let global = Value::Object(cx.vm.global);
            let (components, callout) = (Value::Object(cx.new_object()), Value::Object(cx.new_object()));
            cx.set_member(&global, "components", components.clone()).unwrap();
            cx.set_member(&components, "ButtonCallout", callout.clone()).unwrap();
            let (xbox, ps3) = (table(&mut cx, XBOX), table(&mut cx, PS3));
            cx.set_member(&callout, "ICON_PROPERTIES_XENON", xbox).unwrap();
            cx.set_member(&callout, "ICON_PROPERTIES_PS3", ps3).unwrap();
            if controller {
                define_controller(&mut cx);
            }
        }
        (vm, lib, player)
    }

    fn define_controller(cx: &mut Ctx) {
        let global = Value::Object(cx.vm.global);
        let class = Value::Object(cx.new_object());
        cx.set_member(&global, "ControllerSettings", class.clone()).unwrap();
        cx.set_member(&class, "CONSOLE_TYPE_XBOX", Value::String("_xbox".into())).unwrap();
        cx.set_member(&class, "CONSOLE_TYPE_PS3", Value::String("_ps3".into())).unwrap();
    }

    type Shown = (Vec<Option<String>>, Vec<Option<String>>, Option<String>);

    fn shown(vm: &mut Vm, lib: &mut Library, player: &mut Player) -> Shown {
        let class = vm.peek_path(lib, player, CALLOUT_CLASS).unwrap();
        let controller = vm.peek_path(lib, player, CONTROLLER_CLASS);
        let cx = vm.ctx(lib, player);
        let url = |e: &Value| string(&cx, e, "url").map(|s| s.to_string());
        let entries = entries(&cx, &class);
        let xbox = entries.iter().map(|(_, x, _)| url(x)).collect();
        let ps3 = entries.iter().map(|(_, _, p)| url(p)).collect();
        (xbox, ps3, controller.and_then(|c| string(&cx, &c, "CONSOLE_TYPE_XBOX")).map(|s| s.to_string()))
    }

    fn urls(set: [Option<&str>; 3]) -> Vec<Option<String>> {
        set.iter().map(|u| u.map(str::to_string)).collect()
    }

    #[test]
    fn the_xbox_360s_set_leaves_the_movies_as_they_are() {
        let (mut vm, mut lib, mut player) = world(true);
        let before = shown(&mut vm, &mut lib, &mut player);
        let mut patch = IconPatch::default();
        patch.sync(&mut vm, &mut lib, &mut player, ButtonIcons::Xbox360);
        assert!(!patch.written());
        assert_eq!(shown(&mut vm, &mut lib, &mut player), before);
        assert_eq!(before, (urls(XBOX), urls(PS3), Some("_xbox".into())));
    }

    #[test]
    fn the_playstation_3s_set_puts_the_movies_ps3_pictures_on_the_xbox_path_and_back() {
        let (mut vm, mut lib, mut player) = world(true);
        let mut patch = IconPatch::default();
        for _ in 0..2 {
            patch.sync(&mut vm, &mut lib, &mut player, ButtonIcons::PlayStation3);
            assert_eq!(shown(&mut vm, &mut lib, &mut player), (urls(PS3), urls(PS3), Some("_ps3".into())));
            assert_eq!((patch.callouts.len(), patch.console_type.as_deref()), (2, Some("_xbox")));
        }
        patch.sync(&mut vm, &mut lib, &mut player, ButtonIcons::Xbox360);
        assert!(!patch.written());
        assert_eq!(shown(&mut vm, &mut lib, &mut player), (urls(XBOX), urls(PS3), Some("_xbox".into())));
    }

    #[test]
    fn a_class_defined_later_is_rewritten_at_the_next_update() {
        let (mut vm, mut lib, mut player) = world(false);
        let mut patch = IconPatch::default();
        patch.sync(&mut vm, &mut lib, &mut player, ButtonIcons::PlayStation3);
        assert_eq!(shown(&mut vm, &mut lib, &mut player).2, None);
        define_controller(&mut vm.ctx(&mut lib, &mut player));
        patch.sync(&mut vm, &mut lib, &mut player, ButtonIcons::PlayStation3);
        assert_eq!(shown(&mut vm, &mut lib, &mut player).2.as_deref(), Some("_ps3"));
    }

    #[test]
    fn a_value_a_script_wrote_since_is_not_put_back() {
        let (mut vm, mut lib, mut player) = world(true);
        let mut patch = IconPatch::default();
        patch.sync(&mut vm, &mut lib, &mut player, ButtonIcons::PlayStation3);
        {
            let class = vm.peek_path(&mut lib, &mut player, CALLOUT_CLASS).unwrap();
            let mut cx = vm.ctx(&mut lib, &mut player);
            let (_, a, _) = entries(&cx, &class).swap_remove(1);
            cx.set_member(&a, "url", Value::String("assets/mine.dds".into())).unwrap();
        }
        patch.sync(&mut vm, &mut lib, &mut player, ButtonIcons::Xbox360);
        assert!(!patch.written());
        let (xbox, _, tag) = shown(&mut vm, &mut lib, &mut player);
        assert_eq!(xbox, vec![None, Some("assets/mine.dds".into()), urls(XBOX)[2].clone()]);
        assert_eq!(tag.as_deref(), Some("_xbox"));
    }
}
