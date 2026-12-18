use crate::avm1::Ctx;
use crate::display::InstanceId;
use crate::display::hit::{Hit, stage_bounds, text_char_at};
use crate::game::fe::FrontEnd;
use crate::game::input::Button;

use super::{Place, view};

const VIEWS: [&str; 2] = ["ava_modmenu", "ava_modmenu_pause"];
const TABS_FIELD: &str = "txtTabs";
const BUMPER_GLYPHS: [(&str, Button); 2] = [("mcTabPrev", Button::LeftBumper), ("mcTabNext", Button::RightBumper)];
const STATUS_FIELD: &str = "txtStatus";
const VALUE_FIELD: &str = "txtValue";
const MAX_DEPTH: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Press(Button),
    Tab(usize),
    Focus,
}

fn in_view(cx: &Ctx, id: InstanceId) -> bool {
    let mut at = cx.player.get(id).and_then(|i| i.parent);
    for _ in 0..MAX_DEPTH {
        let Some(i) = at.and_then(|p| cx.player.get(p)) else { return false };
        if VIEWS.contains(&i.name.as_str()) {
            return true;
        }
        at = i.parent;
    }
    false
}

fn fields<'a>(cx: &'a Ctx, order: &'a [InstanceId], name: &'a str) -> impl Iterator<Item = InstanceId> + 'a {
    order.iter().copied().filter(move |&id| cx.player.get(id).is_some_and(|i| i.name == name) && in_view(cx, id))
}

// PORT(choice): on the selected row a click on its value's left half is the left key and on its right half the right
// key (the ‹ › the row shows), a click on another row's value selects that row without its A, a click on a tab's name
// switches to it as the bumpers do, one on a bumper's glyph beside the tab line presses that bumper, and one on a
// searchable list's status line is R3; the console has no pointer.
pub fn click(
    fe: &FrontEnd,
    cx: &mut Ctx,
    order: &[InstanceId],
    stage: (f32, f32),
    entry_selected: Option<bool>,
) -> Option<Click> {
    let m = &fe.ava.mods;
    if !m.active {
        return None;
    }
    let mut meshes = std::mem::take(&mut cx.vm.pointer.meshes);
    let shown = |cx: &Ctx, meshes: &mut _, id| Hit { player: cx.player, lib: cx.lib, meshes }.shown_at(id, stage);
    let mut out = None;
    let tabs: Vec<InstanceId> = fields(cx, order, TABS_FIELD).collect();
    for id in tabs {
        if out.is_none()
            && shown(cx, &mut meshes, id)
            && let Some(c) = text_char_at(cx.player, id, stage)
        {
            let (_, parts) = view::tab_line(m, fe.ava.glyphs.as_ref());
            out = parts.iter().find(|(_, r)| r.contains(&c)).map(|(t, _)| Click::Tab(*t));
        }
    }
    for (name, button) in BUMPER_GLYPHS {
        let glyphs: Vec<InstanceId> = fields(cx, order, name).collect();
        for id in glyphs {
            let b = stage_bounds(cx.player, cx.lib, id);
            let inside = !b.is_empty() && (b.x0..b.x1).contains(&stage.0) && (b.y0..b.y1).contains(&stage.1);
            if out.is_none() && inside && shown(cx, &mut meshes, id) {
                out = Some(Click::Press(button));
            }
        }
    }
    let search = m.list().is_some_and(|(_, _, s)| s);
    let status: Vec<InstanceId> = fields(cx, order, STATUS_FIELD).collect();
    for id in status {
        if out.is_none() && search && shown(cx, &mut meshes, id) && text_char_at(cx.player, id, stage).is_some() {
            out = Some(Click::Press(Button::Ras));
        }
    }
    if out.is_none() && matches!(m.place(), Place::Page { .. }) {
        let values: Vec<InstanceId> = fields(cx, order, VALUE_FIELD).collect();
        for id in values {
            let b = stage_bounds(cx.player, cx.lib, id);
            if out.is_some() || b.is_empty() || !(b.x0..b.x1).contains(&stage.0) || !(b.y0..b.y1).contains(&stage.1) {
                continue;
            }
            let steps = super::input::selected_row(m).is_some_and(|r| r.steps() && r.enabled);
            out = match entry_selected {
                Some(true) if steps => {
                    let left = stage.0 < (b.x0 + b.x1) / 2.0;
                    Some(Click::Press(if left { Button::DpadLeft } else { Button::DpadRight }))
                }
                Some(false) => Some(Click::Focus),
                _ => None,
            };
        }
    }
    cx.vm.pointer.meshes = meshes;
    out
}

pub fn tab_step(fe: &FrontEnd, target: usize) -> Option<Button> {
    let m = &fe.ava.mods;
    let n = m.list().map_or(0, |(_, tabs, _)| tabs.len());
    if !m.active || n < 2 || target >= n || m.tab == target {
        return None;
    }
    let ahead = (target + n - m.tab) % n;
    Some(if ahead <= n / 2 { Button::RightBumper } else { Button::LeftBumper })
}

pub fn open_tab(fe: &FrontEnd) -> Option<usize> {
    let m = &fe.ava.mods;
    (m.active && m.list().is_some()).then_some(m.tab)
}
