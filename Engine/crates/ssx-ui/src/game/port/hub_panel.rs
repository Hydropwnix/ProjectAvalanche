use crate::avm1::Ctx;
use crate::avm1::builtins::R;
use crate::avm1::value::Value;
use crate::display::Player;
use crate::game::GameUi;
use crate::library::Library;

use super::view::{call_method, global_path, hidden, native, path_from};
use crate::avm1::Vm;

const FITTED: &str = "__avaHubPanel";

const DP_LIST: &str = "dp_debug_menu";

impl GameUi {
    pub(in crate::game) fn hub_panel(&mut self, vm: &mut Vm, lib: &mut Library, player: &mut Player) {
        let Some(fe) = self.fe.as_ref() else { return };
        if !fe.hidden.get("main").is_some_and(|h| h.contains("ridernet")) {
            return;
        }
        let Some(path) = self.store.subscribers.iter().find(|s| s.dp == DP_LIST).map(|s| s.path.clone()) else {
            return;
        };
        let mut cx = vm.ctx(lib, player);
        let Some(id) = cx.instance_at_path(&path) else { return };
        let Some(&menu) = cx.vm.display_objs.get(&id) else { return };
        let menu = Value::Object(menu);
        let view = cx.get_member(&menu, "_parent").unwrap_or_default();
        let Some(view_id) = view.as_object() else { return };
        if cx.peek_member(&view, FITTED).is_some() {
            return;
        }
        let reposition = native(&mut cx, reposition);
        hidden(&mut cx, view_id, "RepositionElements", Value::Object(reposition));
        let refreshed = native(&mut cx, refreshed);
        hidden(&mut cx, view_id, FITTED, Value::Bool(true));
        if call_method(&mut cx, &menu, "SetMenuUpdateCallback", &[Value::Object(refreshed)]).is_ok() {
            let _ = call_method(&mut cx, &view, "RepositionElements", &[]);
        }
    }
}

fn refreshed(cx: &mut Ctx, this: Value, _: &[Value]) -> R {
    let view = cx.get_member(&this, "_parent")?;
    call_method(cx, &view, "RepositionElements", &[])
}

fn reposition(cx: &mut Ctx, this: Value, _: &[Value]) -> R {
    let proto = global_path(cx, "MainMenu.prototype");
    if proto.is_nullish() {
        return Ok(Value::Undefined);
    }
    let (f, home) = cx.lookup_from(&proto, &this, "RepositionElements")?;
    if cx.is_function(&f) {
        cx.call(&f, this.clone(), &[], home)?;
    }
    fit(cx, &this)?;
    Ok(Value::Undefined)
}

fn number(cx: &mut Ctx, class: &str, name: &str) -> Option<f64> {
    let c = global_path(cx, class);
    let v = cx.get_member(&c, name).ok()?;
    let n = cx.to_number(&v);
    n.is_finite().then_some(n)
}

// PORT(choice): with the RiderNet entry hidden the panel is sized as `MainMenu.RepositionElements` (views/mainmenu.gfx
// 0x1009..0x1255) sizes it, its last row a full cell: rows (n − 1) · MainMenuCell.DEFAULT_HEIGHT (80) + the last row,
// spaced (n − 1) · ROW_SPACING (−10), from mcMenu._y + PANEL_TO_ROW_GAP (5); then by mSponsoredEventType the panel's
// end (+ PANEL_TO_ROW_GAP_BOTTOM −14; or the sponsored item below at + MENU_TO_PANEL_GAP 4 / its own offset and
// height), mcPanel.SetSize(MENU_ITEM_WIDTH 303, end − mcMenu._y). The disc's method takes the last row as the RiderNet
// cell (RIDERNET_HEIGHT 60): the console's list always ended with RiderNet (the builder 0x825DC168), so it had no
// other last row.
fn fit(cx: &mut Ctx, view: &Value) -> R {
    let menu = cx.get_member(view, "mcMenu")?;
    let n = call_method(cx, &menu, "GetNumMenuItems", &[])?;
    let n = cx.to_number(&n);
    if !n.is_finite() || n < 1.0 {
        return Ok(Value::Undefined);
    }
    let last = path_from(cx, &menu, &format!("mMenuData.{}", n - 1.0));
    let ridernet = cx.get_member(&last, "bUseRiderNetCell").unwrap_or_default();
    if last.is_nullish() || cx.to_bool(&ridernet) {
        return Ok(Value::Undefined);
    }
    let get = |cx: &mut Ctx, name: &str| number(cx, "MainMenu", name);
    let (Some(row), Some(spacing), Some(gap), Some(bottom), Some(width)) = (
        number(cx, "components.MainMenuCell", "DEFAULT_HEIGHT"),
        get(cx, "ROW_SPACING"),
        get(cx, "PANEL_TO_ROW_GAP"),
        get(cx, "PANEL_TO_ROW_GAP_BOTTOM"),
        get(cx, "MENU_ITEM_WIDTH"),
    ) else {
        return Ok(Value::Undefined);
    };
    let top = cx.get_member(&menu, "_y")?;
    let top = cx.to_number(&top);
    if !top.is_finite() {
        return Ok(Value::Undefined);
    }
    let mut end = top + gap + n * row + (n - 1.0) * spacing;
    let kind = cx.get_member(view, "mSponsoredEventType")?;
    let kind = cx.to_number(&kind);
    let panel = cx.get_member(view, "mcPanel")?;
    let sponsored = cx.get_member(view, "mcSponsoredEvent")?;
    let size = |cx: &mut Ctx, end: f64| {
        call_method(cx, &panel, "SetSize", &[Value::Number(width), Value::Number(end - top)]).map(drop)
    };
    if Some(kind) == get(cx, "SPONSORED_EVENT_TYPE_PANEL") {
        end += bottom;
        size(cx, end)?;
        if let Some(g) = get(cx, "MENU_TO_PANEL_GAP") {
            cx.set_member(&sponsored, "_y", Value::Number(end + g))?;
        }
    } else if Some(kind) == get(cx, "SPONSORED_EVENT_TYPE_MENU_ITEM") {
        let (Some(offset), Some(height)) =
            (get(cx, "SPONSORED_EVENT_MENU_ITEM_Y_OFFSET"), get(cx, "SPONSORED_EVENT_MENU_ITEM_HEIGHT"))
        else {
            return Ok(Value::Undefined);
        };
        end += offset;
        cx.set_member(&sponsored, "_y", Value::Number(end))?;
        size(cx, end + height)?;
    } else {
        size(cx, end + bottom)?;
    }
    Ok(Value::Undefined)
}
