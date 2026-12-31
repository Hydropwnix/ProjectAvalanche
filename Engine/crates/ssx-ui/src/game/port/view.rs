//! The native classes of the generated views, `_global.Avalanche.View` and `Avalanche.FEView` (a front-end screen under
//! `ssx.FEView`, as `MainMenu`), and of their menu cells, `Avalanche.Cell` (`Docs/research/ui.md` §24, §25). A view's
//! prototype chain reaches `ux.view.View.prototype`, so the framework loads and
//! unloads it as one of its own: the inherited `onLoad` reports the load to `ux.utility.MovieLoader`, whose
//! `ux.view.Layer._OnMovieLoaded` calls `Initialize(inputManager)` and dispatches `kNavPostOnEnterView`; `Terminate`
//! ends in `MovieLoader.OnMovieActionComplete(ACTION_TERMINATE)`. What a view does is its layout's logic
//! ([`crate::author::Logic`]), done in the order the disc's own views do it (`MainMenu.Initialize`: the menu set up and
//! initialised before `super.Initialize`; `ActivityFeedCredits`: the input priority, the callouts and their labels
//! through the resource manager, the data). A cell forwards the cell protocol (`ux.view.component.Cell`) to the disc
//! cell it places (a `components.MainMenuCell` can be played with its title-only frames, [`title_frames`]) or is a cell
//! of its own, and implements `components.IGridMenuCell`, which `components.GridMenu` casts its clips to.
//! Port feature, not in the original.

use std::sync::Arc;

use crate::author::{InputDo, Logic, MenuKind, MenuOp, PanelHeight, TextFit, listing};
use crate::avm1::Ctx;
use crate::avm1::builtins::{R, arg};
use crate::avm1::object::{ObjId, flags};
use crate::avm1::value::Value;
use crate::geom::Cxform;
use ssx_formats::gfx::types::ColorTransform;

/// What a view class keeps (per prototype, `Vm::class_data`).
pub struct ViewClass {
    pub logic: Logic,
    /// The view's movie (its path below `data/common/fe/`): a package's layout's calls go to its Luau as that movie's.
    pub movie: String,
}

/// What a cell class keeps: what it does with the cell protocol.
pub struct CellClass {
    pub def: crate::author::CellDef,
}

/// A dotted path from `_global` (`ux.view.View.prototype`).
pub fn global_path(cx: &mut Ctx, path: &str) -> Value {
    let mut cur = Value::Object(cx.vm.global);
    for p in path.split('.') {
        cur = match cx.get_member(&cur, p) {
            Ok(v) if !v.is_nullish() => v,
            _ => return Value::Undefined,
        };
    }
    cur
}

/// A dotted path of members from `base`.
pub(super) fn path_from(cx: &mut Ctx, base: &Value, path: &str) -> Value {
    let mut cur = base.clone();
    for p in path.split('.') {
        cur = match cx.get_member(&cur, p) {
            Ok(v) if !v.is_nullish() => v,
            _ => return Value::Undefined,
        };
    }
    cur
}

/// `obj.method(args)`; undefined when the object lacks it (AS2's call of a missing method).
pub(super) fn call_method(cx: &mut Ctx, obj: &Value, method: &str, args: &[Value]) -> R {
    if obj.is_nullish() {
        return Ok(Value::Undefined);
    }
    let (f, home) = cx.get_method(obj, method)?;
    if !cx.is_function(&f) {
        cx.note_missing(obj, method);
        return Ok(Value::Undefined);
    }
    cx.call(&f, obj.clone(), args, home)
}

/// `super.method(args)` from a class whose superclass prototype is at `proto_path`: the method looked up from that
/// prototype, called with `this` kept (`avm1.md` §3.2).
fn super_call(cx: &mut Ctx, proto_path: &str, method: &str, this: &Value, args: &[Value]) -> R {
    let proto = global_path(cx, &format!("{proto_path}.prototype"));
    if proto.is_nullish() {
        return Ok(Value::Undefined);
    }
    let (f, home) = cx.lookup_from(&proto, this, method)?;
    if !cx.is_function(&f) {
        return Ok(Value::Undefined);
    }
    cx.call(&f, this.clone(), args, home)
}

/// The class data of the nearest prototype on `this`'s chain that has some of type `T`.
fn class_of<T: Send + Sync + 'static>(cx: &mut Ctx, this: &Value) -> Option<Arc<T>> {
    let mut cur = cx.proto_of(this);
    for _ in 0..64 {
        let id = cur.as_object()?;
        if let Some(d) = cx.vm.class_data.get(&id).cloned().and_then(|d| d.downcast::<T>().ok()) {
            return Some(d);
        }
        cur = cx.vm.heap.get(id).map(|o| o.proto.clone()).unwrap_or_default();
    }
    None
}

/// The constant `class.member` of a class on `_global` (a static, else its prototype's member: the input manager's
/// `KEY_STATE_*` are on the prototype).
fn constant(cx: &mut Ctx, class: &str, member: &str) -> Value {
    let c = global_path(cx, class);
    let v = cx.get_member(&c, member).unwrap_or_default();
    if !v.is_nullish() {
        return v;
    }
    let proto = cx.get_member(&c, "prototype").unwrap_or_default();
    cx.get_member(&proto, member).unwrap_or_default()
}

/// The front end's sound (`Dispatcher.Action(gameData.Events.kFEPlaySFX, gameData.AudioActions.<name>)`, as
/// `MainMenu.OnDpadUpPressed` plays it).
fn play_sound(cx: &mut Ctx, name: &str) -> R {
    let event = constant(cx, "gameData.Events", "kFEPlaySFX");
    let id = constant(cx, "gameData.AudioActions", name);
    let dispatcher = global_path(cx, "Dispatcher");
    call_method(cx, &dispatcher, "Action", &[event, id])
}

// ----- the view -----

/// The class a view's class extends (its layout's `base`).
fn base_class(cx: &mut Ctx, this: &Value) -> &'static str {
    class_of::<ViewClass>(cx, this).map_or(crate::author::Base::View.class(), |c| c.logic.base.class())
}

/// `super()` from a native constructor: the superclass constructor run on `this` with its prototype as the home
/// object, as the VM's own `super(...)` calls it (so the superclass's own `super()` reaches its superclass).
fn super_construct(cx: &mut Ctx, class: &str, this: Value) -> R {
    let sup = global_path(cx, class);
    if cx.is_function(&sup) {
        let home = cx.get_member(&sup, "prototype")?;
        cx.call(&sup, this, &[], home)?;
    }
    Ok(Value::Undefined)
}

/// The constructor of a view class: `super()` (`ux.view.View`, whose own constructor calls MovieClip's, or
/// `ssx.FEView`, which calls `ux.view.View`'s).
pub fn view_ctor(cx: &mut Ctx, this: Value, _: &[Value]) -> R {
    let base = base_class(cx, &this);
    super_construct(cx, base, this)
}

/// The view on a 4:3 display ([`crate::author::SdDef`]): its edge clips through the disc's
/// `utility.ViewUtil.RepositionIfSD`, then, when `IsWidescreen()` is false, its symbol scaled about the stage's middle.
fn sd_layout(cx: &mut Ctx, this: &Value, sd: &crate::author::SdDef) -> R {
    let view_util = global_path(cx, "utility.ViewUtil");
    for (target, left) in &sd.moves {
        let clip = path_from(cx, this, target);
        call_method(cx, &view_util, "RepositionIfSD", &[clip, Value::Bool(*left)])?;
    }
    if let Some(k) = sd.scale {
        // Docs/research/ui.md §33.3
        // PORT(choice): a port screen wider than the 4:3 picture (the server browser, the maps and the mods' menu:
        // 90 … 1170 of the 1280 stage pixels, the RiderNet manual's frame, where the 4:3 display keeps 160 … 1120) is
        // scaled about the stage's middle there instead of an own 4:3 layout (the port's screens); the disc's screens
        // move their edge clips by 136 (`RepositionIfSD`), the manual keeps its frame past the picture's edges and moves
        // its page, and the badges' panel scales `SECONDARY_MENU_SD_XSCALE`.
        let centre = (f64::from(sd.centre.0), f64::from(sd.centre.1));
        crate::game::display_class::scale_if_sd(cx, this, f64::from(k), centre)?;
    }
    Ok(Value::Undefined)
}

/// `Initialize(inputManager)`, called by `ux.view.Layer._OnMovieLoaded`.
pub fn view_initialize(cx: &mut Ctx, this: Value, args: &[Value]) -> R {
    let Some(class) = class_of::<ViewClass>(cx, &this) else { return Ok(Value::Undefined) };
    let logic = &class.logic;
    let input_manager = arg(args, 0);
    if let Some(sd) = &logic.sd {
        sd_layout(cx, &this, sd)?;
    }
    for m in &logic.menus {
        let menu = path_from(cx, &this, &m.target);
        let (data, index, cell) = (Value::str(&m.data), Value::str(&m.index), Value::str(&m.cell));
        match m.kind {
            MenuKind::Grid { columns, rows, cell_width, cell_height, spacing_x, spacing_y, wrap } => {
                let n = |v: f32| Value::Number(f64::from(v));
                let setup = [
                    data,
                    index,
                    cell,
                    Value::Number(f64::from(columns)),
                    Value::Number(f64::from(rows)),
                    n(cell_width),
                    n(cell_height),
                    Value::Bool(false),
                ];
                call_method(cx, &menu, "Setup", &setup)?;
                call_method(cx, &menu, "SetCellSpacing", &[n(spacing_x), n(spacing_y)])?;
                call_method(cx, &menu, "AllowWrappingHorizontally", &[Value::Bool(wrap)])?;
                call_method(cx, &menu, "AllowWrappingVertically", &[Value::Bool(wrap)])?;
            }
            MenuKind::List { rows, cell_width, cell_height, spacing, panel_gaps, wrap, use_panel } => {
                let n = |v: f32| Value::Number(f64::from(v));
                let setup = [data, index, cell, Value::Number(f64::from(rows)), n(cell_width), n(cell_height)];
                call_method(cx, &menu, "Setup", &setup)?;
                // `SettingsMenu.Publish` (views/settingsmenu.gfx 0x0924): right after the menu's `Setup`
                if use_panel {
                    call_method(cx, &menu, "SetUsePanel", &[Value::Bool(true)])?;
                }
                call_method(cx, &menu, "SetWrapEnabled", &[Value::Bool(wrap)])?;
                call_method(cx, &menu, "SetRowSpacing", &[n(spacing)])?;
                if let Some((top, bottom)) = panel_gaps {
                    call_method(cx, &menu, "SetPanelToRowVerticalSpacing", &[n(top), n(bottom)])?;
                }
                // a panel sized around the rows follows the items (`MainMenu`: `SetMenuUpdateCallback`)
                if logic.panels.iter().any(|p| p.height == PanelHeight::FitMenu(m.target.clone())) {
                    let refreshed = cx.new_native(menu_refreshed);
                    call_method(cx, &menu, "SetMenuUpdateCallback", &[Value::Object(refreshed)])?;
                }
            }
        }
        super::scroll::hand_to_menu(cx, &this, logic, &m.target, &menu)?;
        call_method(cx, &menu, "Initialize", std::slice::from_ref(&input_manager))?;
    }
    super_call(cx, logic.base.class(), "Initialize", &this, std::slice::from_ref(&input_manager))?;
    super::scroll::set_lengths(cx, &this, logic)?;
    if let Some(p) = logic.input_priority {
        let priority = constant(cx, "ux.input.InputManager", p);
        call_method(cx, &input_manager, "SetInputPriority", &[this.clone(), priority])?;
    }
    if logic.on_enter.clear_inputs {
        call_method(cx, &this, "ClearInputs", &[])?;
    }
    for p in &logic.panels {
        let panel = path_from(cx, &this, &p.target);
        if let PanelHeight::Fixed(h) = p.height {
            call_method(cx, &panel, "SetSize", &[Value::Number(f64::from(p.width)), Value::Number(f64::from(h))])?;
        }
        if let Some(d) = p.dimmer {
            call_method(cx, &panel, "SetDimmer", &[Value::Bool(true), Value::Number(f64::from(d))])?;
        }
    }
    if let Some(c) = &logic.callouts {
        let bar = path_from(cx, &this, &c.target);
        let style = constant(cx, "components.ButtonWithLabel", c.style);
        // a button with a `shown` binding waits for its field (`view_publish`)
        for ((icon, _), _) in c.buttons.iter().zip(&c.shown).filter(|(_, s)| s.is_none()) {
            let icon = constant(cx, "components.ButtonCallout", icon);
            call_method(cx, &bar, "AddButton", &[icon, Value::str(""), style.clone()])?;
        }
        let labels = Value::Object(cx.new_object());
        if let Value::Object(this_obj) = &this {
            hidden(cx, *this_obj, CALLOUT_LABELS, labels);
        }
        let view_class = global_path(cx, "ux.view.View");
        let kind = path_from(cx, &view_class, "ResourceType.LocalizedString");
        let resources = call_method(cx, &this, "GetResourceManager", &[])?;
        for (_, label) in &c.buttons {
            call_method(cx, &resources, "AcquireResource", &[kind.clone(), Value::str(label)])?;
        }
        if !bar.is_nullish() {
            cx.set_member(&bar, "_visible", Value::Bool(true))?;
        }
    }
    // a lone callout's glyph, as the disc's views set one (`mcSelectButtonCallout.SetButtonIcon(CALLOUT_SELECT, …)`)
    for i in &logic.icons {
        let callout = path_from(cx, &this, &i.target);
        if !callout.is_nullish() {
            let icon = constant(cx, "components.ButtonCallout", i.icon);
            let style = constant(cx, "components.ButtonCallout", i.style);
            call_method(cx, &callout, "SetButtonIcon", &[icon, style])?;
        }
    }
    for t in logic.texts.iter().filter(|t| t.fit == TextFit::Shrink) {
        let target = path_from(cx, &this, &t.target);
        if !target.is_nullish() {
            cx.set_member(&target, "textAutoSize", Value::str("shrink"))?;
        }
    }
    let providers = call_method(cx, &this, "GetProviderManager", &[])?;
    for d in &logic.data {
        if logic.menus.iter().any(|m| m.data == *d || m.index == *d) {
            continue;
        }
        call_method(cx, &providers, "AddDataProvider", &[Value::str(d)])?;
    }
    for b in &logic.billboards {
        let container = path_from(cx, &this, &b.target);
        call_method(cx, &container, "AddBillboardDataProvider", &[Value::str(&b.data), Value::str(&b.symbol)])?;
    }
    if let Some(event) = logic.on_enter.event {
        // `ssx.StaticDispatcher.GetDispatcher().DispatchEvent(new ux.event.Event(ssx.UIEvents.<event>))`
        let kind = constant(cx, "ssx.UIEvents", event);
        let ctor = global_path(cx, "ux.event.Event");
        if cx.is_function(&ctor) {
            let e = cx.construct(&ctor, &[kind])?;
            let statics = global_path(cx, "ssx.StaticDispatcher");
            let dispatcher = call_method(cx, &statics, "GetDispatcher", &[])?;
            call_method(cx, &dispatcher, "DispatchEvent", &[e])?;
        }
    }
    if let Some(sound) = logic.on_enter.sound {
        play_sound(cx, sound)?;
    }
    // the inventory's paging protocol: the window's rows told to the provider (`A_EquipmentInventorySetup`'s fields)
    // PORT(choice): `unselectableData` is the window's last row (a step down moves the focus to the last row, then the
    // window) in the port's list; the inventory's own grid (`EnabledPagedData`, views/equipmentinventory.gfx 0x0ae1)
    // sends `{maxData: columns × rows, unselectableData: mNumUnselectableGridsTop}` for a carousel whose end columns
    // cannot be selected (`INVENTORY_GRID_NUM_UNSELECTABLE_COLUMNS_LEFT` / `_RIGHT`), which a vertical list has none
    // of.
    if let Some(p) = &logic.paging
        && let Some(MenuKind::List { rows, .. }) = logic.menus.iter().find(|m| m.target == p.menu).map(|m| m.kind)
    {
        let setup = Value::Object(cx.new_object());
        cx.set_member(&setup, "maxData", Value::Number(f64::from(rows)))?;
        cx.set_member(&setup, "unselectableData", Value::Number(f64::from(rows.saturating_sub(1))))?;
        let providers = call_method(cx, &this, "GetProviderManager", &[])?;
        call_method(cx, &providers, "Action", &[Value::str(&p.setup), setup])?;
    }
    Ok(Value::Undefined)
}

/// A list menu's update callback (`SetMenuUpdateCallback`, called by `ListMenu.RefreshMenuItems` with the menu as
/// `this`): the panels fitted to it are sized again — `ListMenu.RedrawPanel`'s rule, rows · cell height + (rows − 1) ·
/// spacing + the panel gaps, for the rows shown (`MainMenu.RepositionElements` does the same with a 60-px last row of
/// its RiderNet cell, which no port menu has).
pub fn menu_refreshed(cx: &mut Ctx, this: Value, _: &[Value]) -> R {
    let view = cx.get_member(&this, "_parent")?;
    let Some(class) = class_of::<ViewClass>(cx, &view) else { return Ok(Value::Undefined) };
    for m in &class.logic.menus {
        let MenuKind::List { rows, cell_height, spacing, panel_gaps, .. } = m.kind else { continue };
        let menu = path_from(cx, &view, &m.target);
        if !matches!((&menu, &this), (Value::Object(a), Value::Object(b)) if a == b) {
            continue;
        }
        let items = call_method(cx, &menu, "GetNumMenuItems", &[])?;
        let shown = cx.to_number(&items).clamp(0.0, f64::from(rows)).floor();
        let (top, bottom) = panel_gaps.unwrap_or((0.0, 0.0));
        let height =
            shown * f64::from(cell_height) + (shown - 1.0) * f64::from(spacing) + f64::from(top) + f64::from(bottom);
        for p in class.logic.panels.iter().filter(|p| p.height == PanelHeight::FitMenu(m.target.clone())) {
            let panel = path_from(cx, &view, &p.target);
            call_method(cx, &panel, "SetSize", &[Value::Number(f64::from(p.width)), Value::Number(height)])?;
        }
    }
    Ok(Value::Undefined)
}

/// `Publish(varName, value)`: the texts bound to the data object.
pub fn view_publish(cx: &mut Ctx, this: Value, args: &[Value]) -> R {
    let Some(class) = class_of::<ViewClass>(cx, &this) else { return Ok(Value::Undefined) };
    let name = cx.to_string(&arg(args, 0))?;
    let value = arg(args, 1);
    for t in class.logic.texts.iter().filter(|t| *t.data == *name) {
        let field = cx.get_member(&value, &t.field)?;
        let text = if field.is_undefined() { Value::str("") } else { Value::String(cx.to_string(&field)?) };
        let target = path_from(cx, &this, &t.target);
        if target.is_nullish() {
            continue;
        }
        match &t.fit {
            TextFit::List { items, more, separator } => {
                let head = cx.to_string(&text)?.to_string();
                fit_list(cx, &target, &value, &head, items, more, separator)?;
            }
            _ => {
                cx.set_member(&target, if t.html { "htmlText" } else { "text" }, text)?;
            }
        }
    }
    for v in class.logic.visibles.iter().filter(|v| *v.data == *name) {
        let field = cx.get_member(&value, &v.field)?;
        let shown = cx.to_bool(&field);
        let target = path_from(cx, &this, &v.target);
        if !target.is_nullish() {
            cx.set_member(&target, "_visible", Value::Bool(shown))?;
        }
    }
    // operation (net4b): an image path into its loader, as an own cell's (`cell_method`'s `Update`)
    for i in class.logic.images.iter().filter(|i| *i.data == *name) {
        let path = cx.get_member(&value, &i.field)?;
        let path = if path.is_nullish() { String::new() } else { cx.to_string(&path)?.to_string() };
        let loader = path_from(cx, &this, &i.target);
        if loader.is_nullish() {
            continue;
        }
        cx.set_member(&loader, "_visible", Value::Bool(!path.is_empty()))?;
        let shown = cx.get_member(&loader, IMAGE_PATH)?;
        let same = !shown.is_undefined() && *cx.to_string(&shown)? == *path;
        if !path.is_empty() && !same {
            call_method(cx, &loader, "LoadImage", &[Value::str(&path)])?;
        }
        cx.set_member(&loader, IMAGE_PATH, Value::str(&path))?;
    }
    super::scroll::publish_window(cx, &this, &class.logic, &name, &value)?;
    publish_callouts(cx, &this, &class.logic, &name, &value)?;
    super::feed::publish(cx, &this, &class.logic, &name, &value)?;
    for d in class.logic.drop_panels.iter().filter(|d| *d.data == *name) {
        let panel = path_from(cx, &this, &d.target);
        if panel.is_nullish() {
            continue;
        }
        if value.is_nullish() {
            cx.set_member(&panel, "_visible", Value::Bool(false))?;
            continue;
        }
        // `components.DockFE`'s selected drop (dockfe.gfx 0x1d01…0x1d6b)
        let square = constant(cx, "gameData.FEGameData", "PanelType_Square");
        cx.set_member(&value, "ePanelType", square)?;
        cx.set_member(&value, "strIcon", Value::Null)?;
        call_method(cx, &panel, "SetPositionLocked", &[Value::Bool(true)])?;
        let at = [value.clone(), Value::Number(0.0), Value::Number(0.0), Value::Null];
        call_method(cx, &panel, "UpdateWithIndicatorDataObject", &at)?;
        cx.set_member(&panel, "_visible", Value::Bool(true))?;
    }
    Ok(Value::Undefined)
}

/// Items a list may hold ([`TextFit::List`]; the provider's lists are capped far below).
const MAX_LIST_ITEMS: u32 = 1024;
/// A text field's gutter on each side in pixels (40 twips, inside which `textHeight` is laid out).
const GUTTER_PX: f64 = 2.0;

/// A [`TextFit::List`]: the head, the most items that keep the text's laid-out height within the field, and the
/// published `more` text (`%1s` = the items left out) when some are left out; the count found by halving (a text with
/// more items is never shorter).
fn fit_list(cx: &mut Ctx, target: &Value, data: &Value, head: &str, items: &str, more: &str, separator: &str) -> R {
    let list = cx.get_member(data, items)?;
    let n = if list.is_nullish() { Value::Undefined } else { cx.get_member(&list, "length")? };
    let n = cx.to_number(&n);
    let n = if n.is_finite() { n.clamp(0.0, f64::from(MAX_LIST_ITEMS)) as u32 } else { 0 };
    let mut names = Vec::with_capacity(n as usize);
    for i in 0..n {
        let v = cx.get_member(&list, &i.to_string())?;
        names.push(cx.to_string(&v)?.to_string());
    }
    let more = cx.get_member(data, more)?;
    let more = if more.is_nullish() { String::new() } else { cx.to_string(&more)?.to_string() };
    let text = |k: usize| {
        let mut t = format!("{head}{}", names[..k].join(separator));
        if k < names.len() {
            t.push_str(&more.replace("%1s", &(names.len() - k).to_string()));
        }
        t
    };
    let fits = |cx: &mut Ctx, k: usize| -> Result<bool, crate::avm1::Fault> {
        cx.set_member(target, "text", Value::str(&text(k)))?;
        let height = cx.get_member(target, "_height")?;
        let laid = cx.get_member(target, "textHeight")?;
        Ok(cx.to_number(&laid) <= cx.to_number(&height) - 2.0 * GUTTER_PX)
    };
    if fits(cx, names.len())? {
        return Ok(Value::Undefined);
    }
    // the most items that fit, in [0, len): `lo` fits (or is 0), `hi` does not
    let (mut lo, mut hi) = (0, names.len());
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if fits(cx, mid)? { lo = mid } else { hi = mid }
    }
    cx.set_member(target, "text", Value::str(&text(lo)))?;
    Ok(Value::Undefined)
}

/// The view's member holding its callouts' label texts by key (a button a `shown` binding adds later takes its label).
const CALLOUT_LABELS: &str = "__avaCalloutLabels";

/// `ResourceAcquired(tag, {locString})`: a callout's label (`ActivityFeedCredits.ResourceAcquired`), by its icon (the
/// bar keeps one button per icon; a button not shown yet takes it when it is added).
pub fn view_resource_acquired(cx: &mut Ctx, this: Value, args: &[Value]) -> R {
    let Some(class) = class_of::<ViewClass>(cx, &this) else { return Ok(Value::Undefined) };
    let Some(c) = &class.logic.callouts else { return Ok(Value::Undefined) };
    let tag = cx.to_string(&arg(args, 0))?;
    let text = cx.get_member(&arg(args, 1), "locString")?;
    let labels = cx.get_member(&this, CALLOUT_LABELS)?;
    if !labels.is_nullish() {
        cx.set_member(&labels, &tag, text.clone())?;
    }
    let bar = path_from(cx, &this, &c.target);
    for (icon, label) in &c.buttons {
        if **label == *tag {
            let icon = constant(cx, "components.ButtonCallout", icon);
            call_method(cx, &bar, "SetButtonLabelById", &[icon, text.clone()])?;
        }
    }
    Ok(Value::Undefined)
}

/// The callouts whose `shown` binding reads `name`: added at their place among the shown ones (the bar's
/// `AddButton(icon, label, style, eventType, eventMessage, index)`) or removed (`RemoveButtonById`) as the field says.
fn publish_callouts(cx: &mut Ctx, this: &Value, logic: &Logic, name: &str, value: &Value) -> R {
    let Some(c) = &logic.callouts else { return Ok(Value::Undefined) };
    if !c.shown.iter().flatten().any(|(d, _)| **d == *name) {
        return Ok(Value::Undefined);
    }
    let bar = path_from(cx, this, &c.target);
    if bar.is_nullish() {
        return Ok(Value::Undefined);
    }
    let style = constant(cx, "components.ButtonWithLabel", c.style);
    let labels = cx.get_member(this, CALLOUT_LABELS)?;
    let mut place = 0usize;
    for ((icon, label), when) in c.buttons.iter().zip(&c.shown) {
        let id = constant(cx, "components.ButtonCallout", icon);
        let at = call_method(cx, &bar, "GetIndexByIconId", std::slice::from_ref(&id))?;
        let present = cx.to_number(&at) >= 0.0;
        let want = match when {
            Some((d, f)) if **d == *name => {
                let field = cx.get_member(value, f)?;
                cx.to_bool(&field)
            }
            _ => present,
        };
        match (want, present) {
            (true, false) => {
                let text = if labels.is_nullish() { Value::Undefined } else { cx.get_member(&labels, label)? };
                let text = if text.is_undefined() { Value::str("") } else { text };
                let args = [id, text, style.clone(), Value::Undefined, Value::Undefined, Value::Number(place as f64)];
                call_method(cx, &bar, "AddButton", &args)?;
            }
            (false, true) => {
                call_method(cx, &bar, "RemoveButtonById", &[id])?;
            }
            _ => {}
        }
        place += usize::from(want);
    }
    Ok(Value::Undefined)
}

/// The code an input key names: `ux.input.InputCode.<KEY>`, or the platform's advance / back code.
fn key_code(cx: &mut Ctx, key: &str) -> R {
    let util = global_path(cx, "utility.ViewUtil");
    match key {
        "ADVANCE" => call_method(cx, &util, "GetAdvanceInputCode", &[]),
        "BACK" => call_method(cx, &util, "GetBackInputCode", &[]),
        k => Ok(constant(cx, "ux.input.InputCode", k)),
    }
}

/// `HandleInput(input)` from the input manager (listeners by priority, the first that answers true takes it): a
/// mapped press does its move or action and is taken; an unmapped input is taken when the logic says so (a modal view).
pub fn view_handle_input(cx: &mut Ctx, this: Value, args: &[Value]) -> R {
    let Some(class) = class_of::<ViewClass>(cx, &this) else { return Ok(Value::Bool(false)) };
    let logic = &class.logic;
    // an input lock after an input with `lock_ms` (`MainMenu.TemporaryDisableInput`): nothing is taken meanwhile
    let until = cx.get_member(&this, INPUT_LOCKED_UNTIL)?;
    if !until.is_undefined() && cx.vm.timer_ms() < cx.to_number(&until) {
        return Ok(Value::Bool(false));
    }
    let input = arg(args, 0);
    let code = cx.get_member(&input, "KeyCode")?;
    let code = cx.to_number(&code);
    for i in &logic.inputs {
        let want = key_code(cx, i.key)?;
        if want.is_undefined() || cx.to_number(&want) != code {
            continue;
        }
        match &i.what {
            InputDo::Take => {}
            InputDo::Menu { target, op, blocked_sound: Some(sound), .. } => {
                let menu = path_from(cx, &this, target);
                let (can, go) = match op {
                    MenuOp::Up => ("CanHighlightPreviousIndex", "Previous"),
                    _ => ("CanHighlightNextIndex", "Next"),
                };
                let possible = call_method(cx, &menu, can, &[])?;
                if cx.to_bool(&possible) {
                    call_method(cx, &menu, go, &[])?;
                } else {
                    play_sound(cx, sound)?;
                }
            }
            InputDo::Menu { target, op, blocked_sound: None, sound } => {
                if let Some(s) = sound {
                    play_sound(cx, s)?;
                }
                let menu = path_from(cx, &this, target);
                let grid = logic.menus.iter().any(|m| m.target == *target && matches!(m.kind, MenuKind::Grid { .. }));
                let method = match (op, grid) {
                    (MenuOp::Up, true) => "MoveHighlightUp",
                    (MenuOp::Down, true) => "MoveHighlightDown",
                    (MenuOp::Left, true) => "MoveHighlightLeft",
                    (MenuOp::Right, true) => "MoveHighlightRight",
                    (MenuOp::Up | MenuOp::Left, false) => "Previous",
                    (MenuOp::Down | MenuOp::Right, false) => "Next",
                    (MenuOp::Advance, _) => "OnAdvance",
                    (MenuOp::Back, _) => "OnBack",
                    (MenuOp::PageUp, _) => "PreviousPage",
                    (MenuOp::PageDown, _) => "NextPage",
                };
                call_method(cx, &menu, method, &[])?;
            }
            InputDo::Action { name, sound, param } => {
                if let Some(s) = sound {
                    play_sound(cx, s)?;
                }
                let providers = call_method(cx, &this, "GetProviderManager", &[])?;
                let param = param.map_or(Value::Null, Value::Number);
                call_method(cx, &providers, "Action", &[Value::str(name), param])?;
            }
            InputDo::Event { name, sound } => {
                if let Some(s) = sound {
                    play_sound(cx, s)?;
                }
                // a view's change of view: the native `Dispatcher.DispatchEvent(kNavChangeView, event)` the disc's
                // views reach through their dispatcher (`ssx.StaticDispatcher`)
                let dispatcher = global_path(cx, "Dispatcher");
                let kind = Value::Number(f64::from(crate::avm1::runtime::nav::CHANGE_VIEW));
                call_method(cx, &dispatcher, "DispatchEvent", &[kind, Value::str(name)])?;
            }
            InputDo::Call { name, sound, param } => {
                if let Some(s) = sound {
                    play_sound(cx, s)?;
                }
                if let Some(m) = cx.lib.movie_by_path(&class.movie) {
                    let args = param.map(|p| vec![crate::avm1::bridge::BridgeValue::Number(p)]).unwrap_or_default();
                    crate::avm1::bridge::view_call(cx, m, name, args);
                }
            }
        }
        if let Some(ms) = i.lock_ms {
            let until = Value::Number(cx.vm.timer_ms() + ms);
            let Value::Object(id) = this.clone() else { return Ok(Value::Bool(true)) };
            hidden(cx, id, INPUT_LOCKED_UNTIL, until);
        }
        return Ok(Value::Bool(true));
    }
    Ok(Value::Bool(logic.consume_unmapped))
}

/// The view's member holding the end of an input lock (`getTimer` milliseconds).
const INPUT_LOCKED_UNTIL: &str = "__avaInputLockedUntil";

/// `Terminate()`: the framework's (managers, child views, then the movie's unload through the movie loader; `ssx.FEView`
/// first removes its activity feed listeners). The class stays registered: the port registers it once, where the disc's
/// views re-register theirs with every load.
pub fn view_terminate(cx: &mut Ctx, this: Value, _: &[Value]) -> R {
    let base = base_class(cx, &this);
    super_call(cx, base, "Terminate", &this, &[])
}

// ----- the cell -----

/// The constructor of a cell class: `super()` (`ux.view.component.Cell`).
pub fn cell_ctor(cx: &mut Ctx, this: Value, _: &[Value]) -> R {
    super_construct(cx, "ux.view.component.Cell", this.clone())?;
    // an own cell sizes its highlight as it is made (the disc's text cells do their setup in their constructors:
    // `ListMenuCellSmall`)
    if matches!(cell_def(cx, &this), Some(crate::author::CellDef::Own { .. })) {
        cell_method(cx, this, "Initialize", &[])?;
    }
    Ok(Value::Undefined)
}

/// The adapter's member holding the calls that wait for a child's class.
const PENDING: &str = "__avaPending";
/// The own cell's state: enabled.
const ENABLED: &str = "__avaEnabled";
/// The own cell's image path last loaded into a loader (the member's name ends with the loader's).
const IMAGE_PATH: &str = "__avaImage_";
/// The glyph an own cell's callout shows (round modinput1), on the cell.
const GLYPH_ICON: &str = "__avaGlyph_";
/// The own cell's look's tint under way (`"look": "listing"`): the next frame of it (1 … 7) …
const LOOK_STEP: &str = "__avaLookStep";
/// … and whether it is the `Highlight` frames' (else the `Unhighlight` frames'): the cell's highlight as its look shows
/// it.
const LOOK_ON: &str = "__avaLookOn";
/// The own cell's look waits for a text's layout: a glyph of it waits for its conversion
/// ([`crate::text::TextLayout::pending`]), so whether the text fits its field is known on a later frame ([`fit_look`]).
const LOOK_FIT: &str = "__avaLookFit";
/// `ListMenuCellSmall.ALPHA_ENABLED` / `ALPHA_DISABLED` (`classloader.gfx`): the disc's text cell's dimming.
// PORT(choice): an own cell (the port's) dims as the disc's small text cell (100 / 50 %); the disc's `MainMenuCell`
// uses 100 / 10, `ListMenuCellLarge` 100 / 10.
const ALPHA_ENABLED: f64 = 100.0;
const ALPHA_DISABLED: f64 = 50.0;

/// `child.method(args)` of a disc component the cell places. The menu attaches the cell symbol and updates it at once;
/// the port constructs an attached clip's own children with the queue's next run (`avm1.md` §4), so the child may not
/// have its class yet. A call it cannot take yet waits for the cell's next frame, the way
/// `components.Menu.UpdateCellsWithData` defers a cell's `Update` to its `onEnterFrame` (`updateData`,
/// `shouldHighlight`): kept in order, replayed by [`cell_replay`].
fn child_call(cx: &mut Ctx, this: &Value, child: &str, method: &str, args: &[Value]) -> R {
    reach_child(cx, this, child, method, args, false)
}

/// [`title_frames`] over the `components.MainMenuCell` child, once its class is constructed (the calls wait as
/// [`child_call`]'s).
fn title_call(cx: &mut Ctx, this: &Value, child: &str, method: &str, args: &[Value]) -> R {
    reach_child(cx, this, child, method, args, true)
}

/// A call of the cell's child, at once or waiting (`title`: [`title_frames`] instead of the child's own method).
fn reach_child(cx: &mut Ctx, this: &Value, child: &str, method: &str, args: &[Value], title: bool) -> R {
    let inner = cx.get_member(this, child)?;
    let (f, home) =
        if inner.is_nullish() { (Value::Undefined, Value::Undefined) } else { cx.get_method(&inner, method)? };
    let pending = cx.get_member(this, PENDING)?;
    if cx.is_function(&f) && pending.is_undefined() {
        return if title { title_frames(cx, &inner, method, args) } else { cx.call(&f, inner, args, home) };
    }
    let call = Value::Object(cx.new_object());
    cx.set_member(&call, "c", Value::str(child))?;
    cx.set_member(&call, "m", Value::str(method))?;
    if title {
        cx.set_member(&call, "t", Value::Bool(true))?;
    }
    let list = Value::Object(cx.new_array(args.to_vec()));
    cx.set_member(&call, "a", list)?;
    let queue = if pending.is_undefined() {
        let q = Value::Object(cx.new_array(Vec::new()));
        cx.set_member(this, PENDING, q.clone())?;
        let replay = cx.new_native(cell_replay);
        cx.set_member(this, "onEnterFrame", Value::Object(replay))?;
        q
    } else {
        pending
    };
    call_method(cx, &queue, "push", &[call])?;
    Ok(Value::Undefined)
}

/// The cell's `onEnterFrame` while calls wait or its look's tint runs: the tint's next frame ([`step_look`]); each
/// waiting call whose child has its class now, in order (the first that still cannot be taken waits with the rest for
/// the next frame); then the handler removed unless the tint runs on (`delete this.onEnterFrame; this.onEnterFrame =
/// null`, as the menu's) and the highlight the menu asked for meanwhile (`shouldHighlight`: `Menu.SelectItem` sets it
/// instead of calling `Highlight` for a cell with an `onEnterFrame`, `classloader.gfx` 0x1c16 … 0x1c43).
pub fn cell_replay(cx: &mut Ctx, this: Value, _: &[Value]) -> R {
    let tinting = step_look(cx, &this)?;
    let fitting = refit_look(cx, &this)?;
    let queue = cx.get_member(&this, PENDING)?;
    if !queue.is_undefined() && !replay_calls(cx, &this, &queue)? {
        return Ok(Value::Undefined);
    }
    if !tinting && !fitting {
        cx.delete_member(&this, "onEnterFrame");
        cx.set_member(&this, "onEnterFrame", Value::Null)?;
    }
    let highlight = cx.get_member(&this, "shouldHighlight")?;
    if matches!(highlight, Value::Bool(true)) {
        cx.set_member(&this, "shouldHighlight", Value::Undefined)?;
        call_method(cx, &this, "Highlight", &[])?;
    }
    Ok(Value::Undefined)
}

/// The waiting calls of [`cell_replay`]: whether all were taken (the queue removed); else the rest waits.
fn replay_calls(cx: &mut Ctx, this: &Value, queue: &Value) -> Result<bool, crate::avm1::Fault> {
    let n = cx.get_member(queue, "length")?;
    let n = cx.to_number(&n).clamp(0.0, 4096.0) as u32;
    let mut i = 0;
    while i < n {
        let call = cx.get_member(queue, &i.to_string())?;
        let child = cx.get_member(&call, "c")?;
        let child = cx.to_string(&child)?;
        let method = cx.get_member(&call, "m")?;
        let method = cx.to_string(&method)?;
        let inner = cx.get_member(this, &child)?;
        let f = if inner.is_nullish() { Value::Undefined } else { cx.get_member(&inner, &method)? };
        if !cx.is_function(&f) {
            break;
        }
        let list = cx.get_member(&call, "a")?;
        let k = cx.get_member(&list, "length")?;
        let k = cx.to_number(&k).clamp(0.0, 16.0) as u32;
        let mut args = Vec::new();
        for j in 0..k {
            args.push(cx.get_member(&list, &j.to_string())?);
        }
        let title = cx.get_member(&call, "t")?;
        if matches!(title, Value::Bool(true)) {
            title_frames(cx, &inner, &method, &args)?;
        } else {
            call_method(cx, &inner, &method, &args)?;
        }
        i += 1;
    }
    if i < n {
        // the rest waits: the queue keeps its calls from `i` on
        call_method(cx, queue, "splice", &[Value::Number(0.0), Value::Number(f64::from(i))])?;
        return Ok(false);
    }
    cx.delete_member(this, PENDING);
    Ok(true)
}

/// The colour transform `ct` on the cell's text field `name` (none: nothing to do).
fn set_transform(cx: &mut Ctx, this: &Value, name: &str, ct: ColorTransform) -> Result<(), crate::avm1::Fault> {
    let field = cx.get_member(this, name)?;
    if let Some(id) = cx.display_of(&field) {
        cx.player.set_cxform(id, Cxform::from_swf(&ct));
    }
    Ok(())
}

/// The own cell's look turns to highlighted (`on`) or back, as the track listing's song row plays its `Highlight` or
/// `Unhighlight` frames when the listing's index moves to it or away (`views/activityfeedtracklisting.gfx` 0x1a00…
/// 0x1a4e; the same index plays nothing, 0x18b4): the label's own frame now, the 7 after it on the cell's next frames
/// ([`step_look`]).
fn start_look(cx: &mut Ctx, this: &Value, texts: &[(String, String)], on: bool) -> Result<(), crate::avm1::Fault> {
    let shown = cx.get_member(this, LOOK_ON)?;
    if matches!(shown, Value::Bool(b) if b == on) || (shown.is_undefined() && !on) {
        return Ok(());
    }
    for (text, _) in texts {
        set_transform(cx, this, &listing::twin_name(text), listing::plain(if on { 256 } else { 0 }))?;
    }
    cx.set_member(this, LOOK_ON, Value::Bool(on))?;
    cx.set_member(this, LOOK_STEP, Value::Number(1.0))?;
    look_frames(cx, this)
}

/// [`cell_replay`] on the cell's next frames, unless a handler of the cell's is already there.
fn look_frames(cx: &mut Ctx, this: &Value) -> Result<(), crate::avm1::Fault> {
    let handler = cx.get_member(this, "onEnterFrame")?;
    if !cx.is_function(&handler) {
        let step = cx.new_native(cell_replay);
        cx.set_member(this, "onEnterFrame", Value::Object(step))?;
    }
    Ok(())
}

/// The look's copies follow their texts: a copy holds its text while the text fits its field and is empty while the
/// player clips the text ([`crate::text::TextLayout::drawn`]); whether a text's layout still waits for a glyph
/// ([`LOOK_FIT`]).
// PORT(choice): the blurred copy of a text its field cuts stays empty. The disc's listing never cuts a text with the
// look (the track listing's `mcLeftText` and `mcRightText` fields are 620 px wide); the player clips a cut text's
// glyphs to the text rectangle (0x8271CFB8), the copy's 8-px blur with them, which draws the blur as a box over the
// port's narrower columns (the browser's 162-px "mountain • drop").
fn fit_look(cx: &mut Ctx, this: &Value, texts: &[(String, String)]) -> Result<bool, crate::avm1::Fault> {
    let mut waiting = false;
    for (text, _) in texts {
        let twin = cx.get_member(this, &listing::twin_name(text))?;
        let field = cx.get_member(this, text)?;
        if twin.is_nullish() || field.is_nullish() {
            continue;
        }
        let state = cx.display_of(&field).and_then(|id| cx.player.text_state(id));
        let Some((cut, pending)) = state.map(|t| (t.layout.drawn().clip, t.layout.pending)) else { continue };
        waiting |= pending;
        let copy = if cut { Value::str("") } else { cx.get_member(&field, "text")? };
        cx.set_member(&twin, "text", copy)?;
    }
    if waiting {
        cx.set_member(this, LOOK_FIT, Value::Bool(true))?;
        look_frames(cx, this)?;
    } else {
        cx.delete_member(this, LOOK_FIT);
    }
    Ok(waiting)
}

/// [`fit_look`] again while a text's layout waits; whether it still waits.
fn refit_look(cx: &mut Ctx, this: &Value) -> Result<bool, crate::avm1::Fault> {
    if !matches!(cx.get_member(this, LOOK_FIT)?, Value::Bool(true)) {
        return Ok(false);
    }
    let Some(crate::author::CellDef::Own { texts, .. }) = cell_def(cx, this) else { return Ok(false) };
    fit_look(cx, this, &texts)
}

/// The look's next frame, if a tint is under way ([`listing::HIGHLIGHT`] / [`listing::UNHIGHLIGHT`]); whether more
/// frames follow.
fn step_look(cx: &mut Ctx, this: &Value) -> Result<bool, crate::avm1::Fault> {
    let at = cx.get_member(this, LOOK_STEP)?;
    if at.is_undefined() {
        return Ok(false);
    }
    let Some(crate::author::CellDef::Own { texts, .. }) = cell_def(cx, this) else { return Ok(false) };
    let on = matches!(cx.get_member(this, LOOK_ON)?, Value::Bool(true));
    let k = cx.to_number(&at);
    let k = if k.is_finite() { k.clamp(1.0, 7.0) as usize } else { 7 };
    let step = if on { &listing::HIGHLIGHT[k - 1] } else { &listing::UNHIGHLIGHT[k - 1] };
    for (text, _) in &texts {
        set_transform(cx, this, text, listing::transform(step, false, 256))?;
        if on {
            set_transform(cx, this, &listing::twin_name(text), listing::transform(step, true, 256))?;
        }
    }
    if k == 7 {
        cx.delete_member(this, LOOK_STEP);
        return Ok(false);
    }
    cx.set_member(this, LOOK_STEP, Value::Number(k as f64 + 1.0))?;
    Ok(true)
}

/// `components.MainMenuCell`'s `Update`, `Highlight` and `Unhighlight` (`classloader.gfx`, sprite 124: 0x036c, 0x064a,
/// 0x06db) played with the component's title-only frames: the frame is `FRAME_OFF` (the first update) +
/// `FRAME_HIGHLIGHT` or `FRAME_UNHIGHLIGHT`, without the `FRAME_INFO` / `FRAME_RIDERNET` its class always appends; the
/// title into `mcTitle` and `mcTitleGlow`, the focus and the dimming by the class's own `CanFocus`, `Enable` and
/// `Disable`. `inner` is the component (its class constructed); its `mIsAnimatedIn` and `mIsHighlighted` stay the
/// class's own state.
fn title_frames(cx: &mut Ctx, inner: &Value, method: &str, args: &[Value]) -> R {
    const CLASS: &str = "components.MainMenuCell";
    let timeline = cx.get_member(inner, "mcCell")?;
    let mut frame = String::new();
    let highlighted = match method {
        "Highlight" => true,
        "Unhighlight" => false,
        "Update" => {
            let data = arg(args, 0);
            let title = cx.get_member(&data, "strItem")?;
            for field in ["mcTitle.txt", "mcTitleGlow.txt"] {
                let text = path_from(cx, &timeline, field);
                if !text.is_nullish() {
                    cx.set_member(&text, "text", title.clone())?;
                }
            }
            let animated = cx.get_member(inner, "mIsAnimatedIn")?;
            if !cx.to_bool(&animated) {
                cx.set_member(inner, "mIsAnimatedIn", Value::Bool(true))?;
                let off = constant(cx, CLASS, "FRAME_OFF");
                frame.push_str(&cx.to_string(&off)?);
            }
            let h = cx.get_member(inner, "mIsHighlighted")?;
            cx.to_bool(&h)
        }
        _ => return Ok(Value::Undefined),
    };
    if method != "Update" {
        cx.set_member(inner, "mIsHighlighted", Value::Bool(highlighted))?;
    }
    let set = constant(cx, CLASS, if highlighted { "FRAME_HIGHLIGHT" } else { "FRAME_UNHIGHLIGHT" });
    frame.push_str(&cx.to_string(&set)?);
    call_method(cx, &timeline, "gotoAndPlay", &[Value::str(&frame)])?;
    if method == "Update" {
        let data = arg(args, 0);
        let focus = cx.get_member(&data, "bFocusable")?;
        let focus = cx.to_bool(&focus);
        call_method(cx, inner, "CanFocus", &[Value::Bool(focus)])?;
        let on = cx.get_member(&data, "bEnabled")?;
        let on = cx.to_bool(&on);
        call_method(cx, inner, if on { "Enable" } else { "Disable" }, &[])?;
    }
    Ok(Value::Undefined)
}

fn cell_def(cx: &mut Ctx, this: &Value) -> Option<crate::author::CellDef> {
    class_of::<CellClass>(cx, this).map(|c| c.def.clone())
}

/// An own cell's enabled state and its dimming.
fn set_enabled(cx: &mut Ctx, this: &Value, on: bool) -> R {
    cx.set_member(this, ENABLED, Value::Bool(on))?;
    cx.set_member(this, "_alpha", Value::Number(if on { ALPHA_ENABLED } else { ALPHA_DISABLED }))?;
    Ok(Value::Undefined)
}

/// One method of the cell protocol forwarded to the disc cell (`IsEnabled` answers nothing while calls wait).
fn forward(cx: &mut Ctx, this: &Value, child: &str, method: &str, args: &[Value]) -> R {
    if method == "IsEnabled" && !cx.get_member(this, PENDING)?.is_undefined() {
        return Ok(Value::Undefined);
    }
    child_call(cx, this, child, method, args)
}

/// One method of the cell protocol: forwarded to the disc cell, or done by the own cell.
fn cell_method(cx: &mut Ctx, this: Value, method: &str, args: &[Value]) -> R {
    use crate::author::CellDef;
    match cell_def(cx, &this) {
        None => Ok(Value::Undefined),
        Some(CellDef::Forward(child)) => forward(cx, &this, &child, method, args),
        Some(CellDef::ForwardTitle(child)) => match method {
            "Update" | "Highlight" | "Unhighlight" => title_call(cx, &this, &child, method, args),
            _ => forward(cx, &this, &child, method, args),
        },
        Some(CellDef::Own { texts, images, glyphs, shrink, highlight, width, height, look }) => match method {
            "Initialize" => {
                for text in &shrink {
                    let field = cx.get_member(&this, text)?;
                    if !field.is_nullish() {
                        cx.set_member(&field, "textAutoSize", Value::str("shrink"))?;
                    }
                    if look.is_some() {
                        let twin = cx.get_member(&this, &listing::twin_name(text))?;
                        if !twin.is_nullish() {
                            cx.set_member(&twin, "textAutoSize", Value::str("shrink"))?;
                        }
                    }
                }
                if look.is_some() {
                    // unhighlighted: the copies hidden (the end of the sprite's `Unhighlight` frames)
                    for (text, _) in &texts {
                        set_transform(cx, &this, &listing::twin_name(text), listing::plain(0))?;
                    }
                }
                let (w, h) = (Value::Number(f64::from(width)), Value::Number(f64::from(height)));
                child_call(cx, &this, &highlight, "SetWidth", &[w])?;
                child_call(cx, &this, &highlight, "SetHeight", &[h])?;
                child_call(cx, &this, &highlight, "SetHighlightImmediate", &[Value::Bool(false)])
            }
            "Update" => {
                let data = arg(args, 0);
                for (text, name) in &texts {
                    let item = cx.get_member(&data, name)?;
                    let item = if item.is_undefined() { Value::str("") } else { Value::String(cx.to_string(&item)?) };
                    let field = cx.get_member(&this, text)?;
                    if !field.is_nullish() {
                        cx.set_member(&field, "text", item)?;
                    }
                }
                if look.is_some() {
                    fit_look(cx, &this, &texts)?;
                }
                // an image path into its loader (`ImageLoader.LoadImage`, as the HUD's leaderboard rows load their
                // pictures); an empty one hides the loader
                for (loader, name) in &images {
                    let path = cx.get_member(&data, name)?;
                    let path = if path.is_nullish() { String::new() } else { cx.to_string(&path)?.to_string() };
                    let clip = cx.get_member(&this, loader)?;
                    if clip.is_nullish() {
                        continue;
                    }
                    cx.set_member(&clip, "_visible", Value::Bool(!path.is_empty()))?;
                    // (loaded again only when the path changes: a paged list updates every cell at every move)
                    let key = format!("{IMAGE_PATH}{loader}");
                    let shown = cx.get_member(&this, &key)?;
                    let same = !shown.is_undefined() && *cx.to_string(&shown)? == *path;
                    if !path.is_empty() && !same {
                        child_call(cx, &this, loader, "LoadImage", &[Value::str(&path)])?;
                    }
                    cx.set_member(&this, &key, Value::str(&path))?;
                }
                // a pad button's glyph (round modinput1): one of the callout's constants given with `SetButtonIcon`,
                // as a lone callout's (again only when it changes); empty or another name hides the callout
                for (callout, name) in &glyphs {
                    let icon = cx.get_member(&data, name)?;
                    let icon = if icon.is_nullish() { String::new() } else { cx.to_string(&icon)?.to_string() };
                    let icon = crate::author::CELL_ICONS.iter().copied().find(|i| *i == icon);
                    let clip = cx.get_member(&this, callout)?;
                    if clip.is_nullish() {
                        continue;
                    }
                    cx.set_member(&clip, "_visible", Value::Bool(icon.is_some()))?;
                    let key = format!("{GLYPH_ICON}{callout}");
                    let shown = cx.get_member(&this, &key)?;
                    let same = match icon {
                        Some(i) if !shown.is_undefined() => *cx.to_string(&shown)? == *i,
                        _ => false,
                    };
                    if let (Some(i), false) = (icon, same) {
                        let id = constant(cx, "components.ButtonCallout", i);
                        let style = constant(cx, "components.ButtonCallout", "STYLE_NORMAL");
                        child_call(cx, &this, callout, "SetButtonIcon", &[id, style])?;
                    }
                    cx.set_member(&this, &key, Value::str(icon.unwrap_or("")))?;
                }
                let on = cx.get_member(&data, "bEnabled")?;
                let on = cx.to_bool(&on);
                set_enabled(cx, &this, on)
            }
            "Highlight" | "Unhighlight" => {
                let on = method == "Highlight";
                if look.is_some() {
                    start_look(cx, &this, &texts, on)?;
                }
                child_call(cx, &this, &highlight, "SetHighlight", &[Value::Bool(on)])
            }
            "Enable" => set_enabled(cx, &this, true),
            "Disable" => set_enabled(cx, &this, false),
            "IsEnabled" => {
                let v = cx.get_member(&this, ENABLED)?;
                Ok(Value::Bool(!matches!(v, Value::Bool(false))))
            }
            "Attached" => {
                cx.set_member(&this, "mCellIndex", arg(args, 0))?;
                cx.set_member(&this, "mSelectedCB", arg(args, 1))?;
                Ok(Value::Undefined)
            }
            _ => Ok(Value::Undefined),
        },
    }
}

macro_rules! cell_methods {
    ($($f:ident => $m:literal),* $(,)?) => {
        $(pub fn $f(cx: &mut Ctx, this: Value, args: &[Value]) -> R { cell_method(cx, this, $m, args) })*
        /// The cell protocol's methods and their natives.
        pub const CELL_METHODS: &[(&str, crate::avm1::object::NativeFn)] = &[$(($m, $f)),*];
    };
}

cell_methods! {
    cell_initialize => "Initialize",
    cell_attached => "Attached",
    cell_terminate => "Terminate",
    cell_update => "Update",
    cell_enable => "Enable",
    cell_disable => "Disable",
    cell_can_focus => "CanFocus",
    cell_highlight => "Highlight",
    cell_unhighlight => "Unhighlight",
    cell_is_enabled => "IsEnabled",
}

/// The view natives by method name.
pub const VIEW_METHODS: &[(&str, crate::avm1::object::NativeFn)] = &[
    ("Initialize", view_initialize),
    ("Publish", view_publish),
    ("ResourceAcquired", view_resource_acquired),
    ("HandleInput", view_handle_input),
    ("Terminate", view_terminate),
];

/// A native function object.
pub fn native(cx: &mut Ctx, f: crate::avm1::object::NativeFn) -> ObjId {
    cx.new_native(f)
}

/// `name` on `obj` as the class definitions set their members (not enumerable, not deletable).
pub fn hidden(cx: &mut Ctx, obj: ObjId, name: &str, v: Value) {
    cx.define(obj, name, v, flags::DONT_ENUM | flags::DONT_DELETE);
}
