mod keycap;

use crate::avm1::value::Value;
use crate::avm1::{Ctx, Vm};
use crate::display::{InstanceId, Player};
use crate::game::GameUi;
use crate::game::fe::ava::session::chat::{self, JOIN_KEY, Prompts};
use crate::game::fe::ridernet::event_join::Page;
use crate::game::loc::Localization;
use crate::game::port::view::call_method;
use crate::library::Library;

const CHAT_KEY: &str = "T";
const CLIPS: [&str; 2] = ["mcAvaChat", "mcAvaJoin"];
const SPACING: f64 = 30.0;
const TWIPS: f32 = 20.0;
const NO_ICON: f64 = 0.0;
const STICK_ICON: f64 = 19.0;
const STYLE_NORMAL: f64 = 0.0;
const STYLE_HUD: f64 = 1.0;
const NORMAL_SCREENS: [&str; 6] =
    ["equipment", "equipmentinventory", "settings", "settingsmenu", "controllersettings", "videocalibration"];
const ICON: [f64; 3] = [36.0, -34.0, -18.0];
const KEYS_DIR: &str = "ava_keys/";
const BOX: [&str; 2] = ["ssx_dynamicleaderboard", "ava_feedevents"];
// PORT(choice): RiderNet's home (`activityfeedhome.gfx`) has no prompt bar, so the chat's key is named in the prompt line
// of the port's own box of the Global Events there, after its "Events": the keys of this page are named there already.
// The box is 376 wide on the home, 294 on the friends page, whose own bar names the chat's key: "Events" and the longest
// text of the chat's prompt, the held stick's with 99 or more lines not read, take 355.7 pixels in Japanese (330.0 in
// Italian, 267.2 in English) between the box's margins of 10. Nothing is left for Quick Join's prompt, so the box names
// the chat's key alone in every language; Quick Join's works on. The console had no text chat and no such box.
const BOX_ROOM: f32 = 353.0;
const MAX_LOOKED: usize = 400;
const MAX_DEPTH: usize = 3;
const ICON_WAIT: f64 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bar {
    Own(InstanceId),
    After(InstanceId),
    Box(InstanceId),
}

impl Bar {
    fn clip(self) -> InstanceId {
        match self {
            Bar::Own(id) | Bar::After(id) | Bar::Box(id) => id,
        }
    }

    fn names(self, wanted: Prompts) -> Prompts {
        Prompts { join: wanted.join && !matches!(self, Bar::Box(_)), ..wanted }
    }

    fn is_bar(self) -> bool {
        !matches!(self, Bar::After(_))
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Shown {
    key: Option<&'static str>,
    text: String,
}

#[derive(Clone, Debug)]
struct Prompt {
    clip: InstanceId,
    style: f64,
    ready: bool,
    shown: Option<Shown>,
    asked: f64,
    up: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Placed {
    at: Option<(InstanceId, Option<Bar>)>,
    prompts: [Option<Prompt>; 2],
    opened: Option<InstanceId>,
}

impl Placed {
    pub(in crate::game) fn clips(&self) -> [Option<InstanceId>; 2] {
        self.prompts.each_ref().map(|p| p.as_ref().map(|p| p.clip))
    }
}

impl GameUi {
    pub(in crate::game) fn chat_prompt(&mut self, vm: &mut Vm, lib: &mut Library, player: &mut Player) {
        let mods = self.mod_menu_active();
        let Some(fe) = self.fe.as_ref() else { return };
        let wanted = if mods { Prompts::default() } else { chat::prompts(fe) };
        let mut placed = std::mem::take(&mut self.chat_prompt);
        let home = fe.event_join.page == Page::Home && fe.event_join.strip.home;
        let view = match wanted.any() {
            true => self.screens_view(vm, lib, player),
            false => None,
        };
        let events_box = match view.is_some() && home {
            true => self.layers_view(vm, lib, player, BOX[0], |name| name == BOX[1]),
            false => None,
        };
        let mut cx = vm.ctx(lib, player);
        let gone = |b: Bar| cx.player.get(b.clip()).is_none() || matches!(b, Bar::Box(_)) && !home;
        if placed.at.is_some_and(|(at, bar)| Some(at) != view || bar.is_some_and(gone)) {
            placed.clear(&mut cx);
        }
        let mut drawn = [false; 2];
        if let Some(view) = view {
            let on_box = || find_bar(&cx, events_box?).map(|bar| Bar::Box(bar.clip()));
            let bar = placed.at.and_then(|(_, bar)| bar).or_else(|| find_bar(&cx, view)).or_else(on_box);
            if placed.at != Some((view, bar)) {
                let name = cx.player.path(view);
                if let Some(fe) = self.fe.as_mut() {
                    fe.note(format!("chat: the prompts' screen {name}: {bar:?}"));
                }
                placed.at = Some((view, bar));
            }
            if let Some(bar) = bar {
                let texts = texts(&mut self.loc, bar.names(wanted));
                let edge = match bar {
                    Bar::Box(id) => cx.player.world_matrix(id).apply(BOX_ROOM * TWIPS, 0.0).0 / TWIPS,
                    _ if self.display.widescreen => 1280.0,
                    _ => 1120.0,
                };
                drawn = placed.sync(&mut cx, bar, texts, edge);
            }
        }
        self.chat_prompt = placed;
        if let Some(fe) = self.fe.as_mut() {
            fe.ava.session.chat.in_bar = drawn[1];
        }
    }

    // PORT(choice): the chat's prompts take the mouse as the bar's own do (a click is the button they name); the
    // console has no pointer.
    pub(in crate::game) fn chat_prompt_clicked(&mut self, k: usize) {
        let done = match k {
            0 => !self.chat_held() && !self.text_focused() && self.chat_open(false),
            _ => self.chat_join(false),
        };
        if let Some(fe) = self.fe.as_mut() {
            fe.note(format!("chat: a click on its prompt {k}: {}", if done { "taken" } else { "nothing" }));
        }
    }

    fn screens_view(&self, vm: &mut Vm, lib: &mut Library, player: &mut Player) -> Option<InstanceId> {
        ["ssx_activityfeed", "ssx_screen"]
            .into_iter()
            .find_map(|layer| self.layers_view(vm, lib, player, layer, |name| name != "activityfeedclosed"))
    }

    fn layers_view(
        &self,
        vm: &mut Vm,
        lib: &mut Library,
        player: &mut Player,
        layer: &str,
        named: impl Fn(&str) -> bool,
    ) -> Option<InstanceId> {
        let mount = self.nav_mount(vm, lib, player)?;
        let cx = vm.ctx(lib, player);
        let layer = cx.player.child_by_name(mount, layer, true)?;
        let views = cx.player.children(layer).into_iter().rev().map(|(_, id)| id);
        let named = |id: &InstanceId| cx.player.get(*id).is_some_and(|i| named(&i.name));
        views.filter(named).find_map(|id| cx.player.child_by_name(id, "mView", true))
    }
}

fn texts(loc: &mut Localization, wanted: Prompts) -> [Option<Shown>; 2] {
    let key = |key: &'static str| (!wanted.pad).then_some(key);
    let chat = wanted.chat.map(|unread| {
        let mut text = loc.text("TXT_AVA_CHAT_PROMPT");
        if wanted.pad {
            text = loc.format("TXT_AVA_CHAT_PROMPT_HOLD", &[&text]);
        }
        if unread > 0 {
            text = format!("{text} {}", chat::counted(unread));
        }
        Shown { key: key(CHAT_KEY), text }
    });
    let join = wanted.join.then(|| Shown { key: key(JOIN_KEY), text: loc.text("TXT_AVA_CARD_JOIN") });
    [chat, join]
}

fn has(cx: &Ctx, clip: InstanceId, members: &[&str]) -> bool {
    let Some(&obj) = cx.vm.display_objs.get(&clip) else { return false };
    members.iter().all(|m| cx.peek_member(&Value::Object(obj), m).is_some())
}

fn find_bar(cx: &Ctx, view: InstanceId) -> Option<Bar> {
    let mut level = vec![view];
    let mut looked = 0;
    for _ in 0..MAX_DEPTH {
        let mut below = Vec::new();
        for clip in std::mem::take(&mut level) {
            for (_, id) in cx.player.children(clip) {
                looked += 1;
                if looked > MAX_LOOKED {
                    return None;
                }
                if has(cx, id, &["AddButton", "GetIndexByIconId", "AdjustPosition"]) {
                    return Some(Bar::Own(id));
                }
                below.push(id);
            }
        }
        level = below;
    }
    let shown = |id: &InstanceId| cx.player.get(*id).is_some_and(|i| i.visible && !CLIPS.contains(&i.name.as_str()));
    let prompt = |id: &InstanceId| has(cx, *id, &["SetButtonIcon", "SetEventType", "GetButtonWidth"]);
    let placed = cx.player.children(view).into_iter().map(|(_, id)| id).filter(|id| shown(id) && prompt(id));
    let at = |id: &InstanceId| cx.player.get(*id).map_or(f32::MIN, |i| i.matrix.tx);
    placed.max_by(|a, b| at(a).total_cmp(&at(b))).map(Bar::After)
}

fn number(cx: &mut Ctx, obj: &Value, name: &str) -> Option<f64> {
    let v = cx.get_member(obj, name).ok()?;
    Some(cx.to_number(&v)).filter(|n| n.is_finite())
}

impl Placed {
    fn clear(&mut self, cx: &mut Ctx) {
        for prompt in std::mem::take(&mut self.prompts).into_iter().flatten() {
            remove(cx, prompt.clip);
        }
        self.close(cx);
        self.at = None;
    }

    fn close(&mut self, cx: &mut Ctx) {
        let Some(id) = self.opened.take().filter(|id| cx.player.get(*id).is_some()) else { return };
        let bar = Value::Object(cx.object_for(id));
        if number(cx, &bar, "mNumButtons") == Some(0.0) {
            let _ = cx.set_member(&bar, "_visible", Value::Bool(false));
        }
    }

    fn sync(&mut self, cx: &mut Ctx, bar: Bar, texts: [Option<Shown>; 2], edge: f32) -> [bool; 2] {
        let id = bar.clip();
        let obj = Value::Object(cx.object_for(id));
        let (parent, from, y) = match bar {
            Bar::Own(_) | Bar::Box(_) => (obj.clone(), number(cx, &obj, "mWidth").unwrap_or(0.0), 0.0),
            Bar::After(_) => {
                let parent = cx.get_member(&obj, "_parent").unwrap_or_default();
                let x = number(cx, &obj, "_x").unwrap_or(0.0);
                let wide = call_method(cx, &obj, "GetButtonWidth", &[]).map(|v| cx.to_number(&v)).unwrap_or(0.0);
                (parent, x + wide + SPACING, number(cx, &obj, "_y").unwrap_or(0.0))
            }
        };
        let style = style_of(cx, bar, &obj, self.at.map(|(view, _)| view));
        if bar.is_bar() && self.opened != Some(id) && hidden_empty(cx, id, &obj) {
            self.opened = Some(id);
        }
        if self.opened == Some(id) {
            let _ = cx.set_member(&obj, "_visible", Value::Bool(true));
        }
        let mut x = from;
        let mut drawn = [false; 2];
        for (k, text) in texts.into_iter().enumerate() {
            let there = self.prompts[k].take();
            let kept = there.filter(|p| {
                let keeps = text.is_some() && p.style == style && cx.player.get(p.clip).is_some();
                if !keeps {
                    remove(cx, p.clip);
                }
                keeps
            });
            let Some(text) = text else { continue };
            let Some(mut prompt) = kept.or_else(|| attach(cx, bar, &parent, CLIPS[k], style)) else { continue };
            let width = prompt.show(cx, bar, text);
            let clip = Value::Object(cx.object_for(prompt.clip));
            for (member, v) in [("_x", x), ("_y", y)] {
                if number(cx, &clip, member) != Some(v) {
                    let _ = cx.set_member(&clip, member, Value::Number(v));
                }
            }
            if let Some(width) = width {
                let right = cx.player.world_matrix(prompt.clip).apply(width as f32 * TWIPS, 0.0).0 / TWIPS;
                let fits = right <= edge;
                let _ = cx.set_member(&clip, "_visible", Value::Bool(fits));
                let up = prompt.is_up(cx, bar);
                let _ = cx.set_member(&clip, "_alpha", Value::Number(if up { 100.0 } else { 0.0 }));
                drawn[k] = fits && up && crate::game::pointer::drawn(cx, prompt.clip);
                x += width + SPACING;
            }
            self.prompts[k] = Some(prompt);
        }
        drawn
    }
}

fn screen_style(name: &str) -> f64 {
    if NORMAL_SCREENS.contains(&name) || name.starts_with("activityfeed") { STYLE_NORMAL } else { STYLE_HUD }
}

fn style_of(cx: &mut Ctx, bar: Bar, obj: &Value, screen: Option<InstanceId>) -> f64 {
    let first = match bar {
        Bar::After(_) => Some(obj.clone()),
        Bar::Own(_) | Bar::Box(_) => cx
            .get_member(obj, "mButtonArray")
            .and_then(|list| cx.get_member(&list, "0"))
            .and_then(|first| cx.get_member(&first, "mcButton"))
            .ok(),
    };
    if let Some(style) = first.filter(|f| !f.is_nullish()).and_then(|f| number(cx, &f, "mStyle")) {
        return style;
    }
    let named = screen.and_then(|view| cx.player.get(view)?.parent).and_then(|id| cx.player.get(id));
    named.map_or(STYLE_HUD, |clip| screen_style(&clip.name))
}

fn hidden_empty(cx: &mut Ctx, id: InstanceId, obj: &Value) -> bool {
    cx.player.get(id).is_some_and(|i| !i.visible) && number(cx, obj, "mNumButtons") == Some(0.0)
}

fn remove(cx: &mut Ctx, clip: InstanceId) {
    if cx.player.get(clip).is_some() {
        let clip = Value::Object(cx.object_for(clip));
        let _ = call_method(cx, &clip, "removeMovieClip", &[]);
    }
}

fn attach(cx: &mut Ctx, bar: Bar, parent: &Value, name: &str, style: f64) -> Option<Prompt> {
    let export = match bar {
        Bar::Own(_) | Bar::Box(_) => "mcButtonWrapper",
        Bar::After(_) => "components.ButtonWithLabel",
    };
    let depth = call_method(cx, parent, "getNextHighestDepth", &[]).ok()?;
    let clip = call_method(cx, parent, "attachMovie", &[Value::str(export), Value::str(name), depth]).ok()?;
    let id = cx.display_of(&clip)?;
    let _ = cx.set_member(&clip, "_alpha", Value::Number(0.0));
    Some(Prompt { clip: id, style, ready: false, shown: None, asked: 0.0, up: false })
}

impl Prompt {
    fn show(&mut self, cx: &mut Ctx, bar: Bar, want: Shown) -> Option<f64> {
        if !std::mem::replace(&mut self.ready, true) {
            return None;
        }
        let clip = Value::Object(cx.object_for(self.clip));
        let label = label_of(cx, bar, clip)?;
        if self.shown.is_none() {
            self.asked = cx.vm.time;
        }
        if self.shown.as_ref() != Some(&want) {
            let icon = if want.key.is_some() { NO_ICON } else { STICK_ICON };
            call_method(cx, &label, "SetStyle", &[Value::Number(self.style)]).ok()?;
            call_method(cx, &label, "SetButtonIcon", &[Value::Number(icon)]).ok()?;
            if let Some(key) = want.key {
                key_cap(cx, &label, key)?;
            }
            call_method(cx, &label, "SetText", &[Value::str(&want.text)]).ok()?;
            self.shown = Some(want);
        }
        let width = call_method(cx, &label, "GetButtonWidth", &[]).ok()?;
        Some(cx.to_number(&width)).filter(|w| w.is_finite())
    }

    fn is_up(&mut self, cx: &mut Ctx, bar: Bar) -> bool {
        if !self.up {
            let clip = Value::Object(cx.object_for(self.clip));
            let holder = label_of(cx, bar, clip).and_then(|l| icon_loader(cx, &l));
            let holder = holder.and_then(|l| cx.get_member(&l, "mcContainer").ok()).filter(|v| !v.is_nullish());
            let loaded = holder.is_some_and(|h| {
                ["_alpha", "_width"].into_iter().all(|member| number(cx, &h, member).is_some_and(|n| n > 0.0))
            });
            self.up = loaded || cx.vm.time - self.asked >= ICON_WAIT;
        }
        self.up
    }
}

fn label_of(cx: &mut Ctx, bar: Bar, clip: Value) -> Option<Value> {
    match bar {
        Bar::Own(_) | Bar::Box(_) => cx.get_member(&clip, "mcButton").ok().filter(|v| !v.is_nullish()),
        Bar::After(_) => Some(clip),
    }
}

fn icon_loader(cx: &mut Ctx, label: &Value) -> Option<Value> {
    let mut loader = label.clone();
    for name in ["mcIcon", "mcIconXenon", "mcImageLoader"] {
        loader = cx.get_member(&loader, name).ok().filter(|v| !v.is_nullish())?;
    }
    Some(loader)
}

fn key_cap(cx: &mut Ctx, label: &Value, key: &str) -> Option<()> {
    let path = format!("{KEYS_DIR}{key}.png");
    cx.lib.add_image_movie(&path, keycap::picture(key)?).ok()?;
    let loader = icon_loader(cx, label)?;
    let [side, x, y] = ICON.map(Value::Number);
    call_method(cx, &loader, "SetImageSize", &[side.clone(), side]).ok()?;
    cx.set_member(&loader, "_x", x).ok()?;
    cx.set_member(&loader, "_y", y).ok()?;
    call_method(cx, &loader, "LoadImage", &[Value::str(&path)]).ok()?;
    cx.set_member(&loader, "_visible", Value::Bool(true)).ok()
}

#[cfg(test)]
mod tests;
