use super::{HudEditor, Part, load_once};
use crate::avm1::Ctx;
#[cfg(feature = "net")]
use crate::avm1::Vm;
#[cfg(feature = "net")]
use crate::display::Player;
use crate::display::hit::{Drawn, drawn_bounds_with};
use crate::display::{HudPlaced, InstanceId};
#[cfg(feature = "net")]
use crate::game::fe::ava::session::chat::OverRide;
use crate::game::hud::layout::{self, ELEMENTS, Rest, SideMoves};
use crate::geom::{Mat2d, RectF};
#[cfg(feature = "net")]
use crate::library::Library;

const STILL_FRAMES: u32 = 10;
const SETTLE_MAX_FRAMES: u32 = 90;
// PORT(choice): the score's box takes in what it draws in a lightening blend (its flow bar and the lines out from it,
// drawn as light), which a box otherwise leaves out as a passing glow; the console's HUD has no layout screen.
const LIT: [&str; 1] = ["score"];
// PORT(choice): the event timer follows the layout while the ride's HUD is up (the nav's `HUD` state) and on the layout
// screen; on the Global Events drop screen, the equipment screen, the pause menu and the results, which show the same
// clip, it stays at the place those screens leave free for it. The console's timer has the one place.
const RIDE_ONLY: (&str, &str) = ("event_timer", "HUD");

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Frozen {
    instance: Option<InstanceId>,
    rect: Option<RectF>,
    frames: u32,
    still: u32,
}

impl Frozen {
    // PORT(choice): a part's box on the layout screen follows the part until it has measured the same for ten frames
    // (or three seconds have gone by) and is then held, so the part's own animations (the score's count, the combo's
    // intro) neither move nor size its box; the console's HUD has no layout screen.
    fn take(&mut self, instance: InstanceId, now: Option<RectF>) -> Option<RectF> {
        if self.instance != Some(instance) {
            *self = Frozen { instance: Some(instance), ..Frozen::default() };
        }
        if self.still >= STILL_FRAMES || self.frames >= SETTLE_MAX_FRAMES {
            return self.rect;
        }
        self.frames += 1;
        let same = match (self.rect, now) {
            (Some(o), Some(r)) => [o.x0 - r.x0, o.y0 - r.y0, o.x1 - r.x1, o.y1 - r.y1].iter().all(|d| d.abs() < 0.5),
            (None, None) => true,
            _ => false,
        };
        self.still = if same { self.still + 1 } else { 0 };
        self.rect = now;
        now
    }
}

fn side_moves(cx: &Ctx, part: InstanceId, sd: f32) -> SideMoves {
    let natives = &cx.vm.natives;
    if natives.sd_moves.is_empty() && natives.hud_wide.is_empty() {
        return SideMoves::default();
    }
    let scale = |m: &Mat2d| m.a.hypot(m.b);
    let own = scale(&cx.player.world_matrix(part));
    let (mut left_most, mut right_most): (Option<f32>, Option<f32>) = (None, None);
    let mut seen: Vec<InstanceId> = Vec::new();
    for &c in natives.sd_moves.keys().chain(natives.hud_wide.keys()) {
        if seen.contains(&c) || c == part || !inside(cx, c, part) {
            continue;
        }
        seen.push(c);
        let left = natives.hud_wide.get(&c).map(|w| w.0).or_else(|| natives.sd_moves.get(&c).copied());
        let Some(left) = left else { continue };
        let wide = natives.hud_wide.get(&c).map_or(0.0, |w| w.1 as f32);
        let narrow = if natives.sd_moves.contains_key(&c) { sd } else { 0.0 };
        let parent = cx.player.get(c).and_then(|i| i.parent).map_or(Mat2d::IDENTITY, |p| cx.player.world_matrix(p));
        let k = if own > 0.0 { scale(&parent) / own } else { 1.0 };
        let outward = (wide - narrow) * if k.is_finite() { k } else { 1.0 };
        let side = if left { &mut left_most } else { &mut right_most };
        *side = Some(side.map_or(outward, |s| s.max(outward)));
    }
    SideMoves { left: left_most.unwrap_or(0.0), right: right_most.unwrap_or(0.0) }
}

fn inside(cx: &Ctx, id: InstanceId, part: InstanceId) -> bool {
    let mut cur = cx.player.get(id).and_then(|i| i.parent);
    for _ in 0..64 {
        match cur {
            Some(c) if c == part => return true,
            Some(c) => cur = cx.player.get(c).and_then(|i| i.parent),
            None => return false,
        }
    }
    false
}

fn on_stage(local: RectF, world: &Mat2d) -> RectF {
    let twips = RectF::new(local.x0 * 20.0, local.y0 * 20.0, local.x1 * 20.0, local.y1 * 20.0).transform(world);
    RectF::new(twips.x0 / 20.0, twips.y0 / 20.0, twips.x1 / 20.0, twips.y1 / 20.0)
}

fn centre(r: &RectF) -> [f32; 2] {
    [(r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0]
}

#[derive(Clone, Copy)]
struct Window {
    visible: RectF,
    sd: f32,
}

#[derive(Clone, Copy)]
struct Look {
    fade: bool,
    rest: Option<RectF>,
    room: Option<RectF>,
}

fn place_part(cx: &mut Ctx, h: &mut HudEditor, k: usize, id: InstanceId, window: Window, look: Look) -> Option<Part> {
    let (e, editing, visible) = (&ELEMENTS[k], h.open, window.visible);
    let p = h.live().get(e.id);
    let world = cx.player.world_matrix(id);
    let moves = side_moves(cx, id, window.sd);
    let wide = crate::render::wide_shift(cx.lib, cx.player, id);
    let measured = if editing {
        let rules = Drawn { as_example: true, light: LIT.contains(&e.id) };
        let b = drawn_bounds_with(cx.player, cx.lib, id, rules);
        let now = (!b.is_empty()).then(|| RectF::new(b.x0 / 20.0, b.y0 / 20.0, b.x1 / 20.0, b.y1 / 20.0));
        h.frozen[k].take(id, now).and_then(|r| Rest::kept(r, moves))
    } else {
        None
    };
    let given = || look.rest.and_then(|r| Rest::kept(r, moves));
    let rest = if p.is_default() { measured } else { p.rest.or(measured).or_else(given) };
    let vis = RectF::new(visible.x0 - wide, visible.y0, visible.x1 - wide, visible.y1);
    let (pivot, scale, offset, drawn) = match rest {
        Some(r) => {
            let stage = on_stage(r.at_window(moves), &world);
            let pivot = centre(&stage);
            let (scale, offset) = layout::limited(stage, pivot, p.scale(), [p.x, p.y], vis);
            let d = layout::placed_box(stage, pivot, scale, offset);
            (pivot, scale, offset, Some((stage, RectF::new(d.x0 + wide, d.y0, d.x1 + wide, d.y1))))
        }
        None => {
            let (x, y) = world.apply(0.0, 0.0);
            let o = [x / 20.0, y / 20.0];
            let point = RectF::new(o[0], o[1], o[0], o[1]);
            let (scale, offset) = layout::limited(point, o, p.scale(), [p.x, p.y], vis);
            (o, scale, offset, None)
        }
    };
    let (scale, offset) = match look.room {
        Some(room) => layout::limited(on_stage(room, &world), pivot, scale, offset, vis),
        None => (scale, offset),
    };
    let alpha = if look.fade { p.alpha() } else { 1.0 };
    cx.player.hud_placements.insert(id, HudPlaced { offset, alpha, scale, pivot, example: editing });
    let (rest, (stage, drawn)) = (measured?, drawn?);
    Some(Part { element: k, rest, moves, stage, visible: vis, drawn })
}

impl crate::game::GameUi {
    // PORT(choice): every frame the HUD parts the player placed (`hud::layout`) are told to the draw and the pointer by
    // their clips (`Player::hud_placements`): each sized about its box's centre, moved, both limited to what the window
    // shows (`layout::limited`), and faded; with no layout nothing is looked up and the map stays empty. While the HUD
    // layout screen is up every part is told (drawn even when the HUD hides it) and its box measured. The console's HUD
    // is drawn where its views place it.
    pub(in crate::game) fn place_hud(&mut self, cx: &mut Ctx) {
        let Some(fe) = self.fe.as_mut() else { return };
        load_once(fe);
        let editing = fe.ava.hud.open;
        if !editing && fe.ava.hud.saved.is_default() {
            if !cx.player.hud_placements.is_empty() {
                cx.player.hud_placements.clear();
            }
            if !cx.player.on_top.is_empty() {
                cx.player.on_top.clear();
            }
            return;
        }
        let visible = layout::visible(self.window_ratio);
        let sd = if self.display.widescreen { 0.0 } else { crate::game::display_class::sd_translation(cx) as f32 };
        cx.player.hud_placements.clear();
        let h: &mut HudEditor = &mut fe.ava.hud;
        h.frozen.resize(ELEMENTS.len(), Frozen::default());
        h.visible = visible;
        let mut parts = Vec::new();
        for (k, e) in ELEMENTS.iter().enumerate().filter(|(_, e)| e.id != layout::CHAT) {
            let p = h.live().get(e.id);
            if !editing && (p.is_default() || e.id == RIDE_ONLY.0 && !self.nav.is_active(RIDE_ONLY.1)) {
                continue;
            }
            let Some(id) = self.hud.bound_instance(cx, e.binding) else { continue };
            let window = Window { visible, sd };
            if let Some(part) = place_part(cx, h, k, id, window, Look { fade: true, rest: None, room: None }) {
                parts.push(part);
            }
        }
        if !editing {
            return;
        }
        parts.extend(h.parts.iter().filter(|p| ELEMENTS[p.element].id == layout::CHAT));
        h.parts = parts;
        if let Some(focused) = h.parts.iter().find(|p| p.element == h.focus).map(|p| super::focus::box4(&p.drawn)) {
            let others: Vec<[f32; 4]> = h
                .parts
                .iter()
                .filter(|p| p.element != h.focus && p.drawn.x1 - p.drawn.x0 < layout::STAGE.0 / 2.0)
                .map(|p| super::focus::box4(&p.drawn))
                .collect();
            h.spot = super::focus::spot(h.spot, focused, &others, visible);
        }
        let spot = if h.editing && !h.asking { Some(h.spot) } else { None };
        if editing {
            cx.player.on_top = view_ids(cx);
        } else if !cx.player.on_top.is_empty() {
            cx.player.on_top.clear();
        }
        put_panel(cx, spot);
    }

    // PORT(choice): the chat follows the layout over a ride's HUD, closed and open, and nowhere else: beside the pause
    // and the results and in the menus it stands where those screens leave room for it. It stays whole on the screen
    // open too (its panel is higher than the closed lines) and at the text size the player has now, not only at the one
    // its box was measured with; open it is not faded, so that what the player reads and writes in can be read at any
    // opacity. Placed after the frame's publishes, which put the view's box over the HUD or beside a screen, so no frame
    // is drawn with the other's place. The console had no text chat.
    #[cfg(feature = "net")]
    pub(in crate::game) fn place_chat(&mut self, vm: &mut Vm, lib: &mut Library, player: &mut Player) {
        let Some(fe) = self.fe.as_ref() else { return };
        let placed = fe.ava.hud.open || !fe.ava.hud.saved.get(layout::CHAT).is_default();
        let over = fe.ava.session.chat.over_ride().filter(|_| placed);
        let at = over.and_then(|over| Some((self.chat_box(vm, lib, player)?, over)));
        self.place_chat_at(&mut vm.ctx(lib, player), at);
    }

    #[cfg(feature = "net")]
    pub(super) fn place_chat_at(&mut self, cx: &mut Ctx, at: Option<(InstanceId, OverRide)>) {
        let window = Window { visible: layout::visible(self.window_ratio), sd: 0.0 };
        let Some(h) = self.fe.as_mut().map(|fe| &mut fe.ava.hud) else { return };
        h.parts.retain(|p| ELEMENTS[p.element].id != layout::CHAT);
        let (Some((id, over)), Some(k)) = (at, layout::element(layout::CHAT)) else { return };
        let room = over.panel.or((!h.open).then_some(over.lines));
        let look = Look { fade: over.panel.is_none(), rest: Some(over.lines), room };
        h.frozen.resize(ELEMENTS.len(), Frozen::default());
        let part = place_part(cx, h, k, id, window, look);
        h.parts.extend(part);
    }

    #[cfg(feature = "net")]
    fn chat_box(&self, vm: &mut Vm, lib: &mut Library, player: &mut Player) -> Option<InstanceId> {
        let mount = self.nav_mount(vm, lib, player)?;
        CHAT_BOX.into_iter().try_fold(mount, |clip, name| player.child_by_name(clip, name, true))
    }
}

#[cfg(feature = "net")]
const CHAT_BOX: [&str; 4] = ["ssx_loginbanner", "ava_chat", "mView", "mcBox"];

const VIEWS: [&str; 2] = ["ava_hudlayout", "ava_hudlayout_pause"];

fn find_views(cx: &Ctx) -> Vec<InstanceId> {
    let mut level: Vec<InstanceId> = cx.player.levels.values().copied().collect();
    for _ in 0..6 {
        let found: Vec<InstanceId> = level
            .iter()
            .copied()
            .filter(|&id| cx.player.get(id).is_some_and(|i| VIEWS.contains(&i.name.as_str())))
            .collect();
        if !found.is_empty() || level.is_empty() {
            return found;
        }
        level = level.iter().flat_map(|&id| cx.player.children(id)).map(|(_, c)| c).collect();
    }
    Vec::new()
}

// PORT(choice): the layout screen's view is drawn over the HUD's parts (`Player::on_top`), whose layers lie above its
// own in the pause's stack; the port's views draw in their layers' order otherwise.
fn view_ids(cx: &Ctx) -> Vec<InstanceId> {
    find_views(cx)
}

// PORT(choice): the layout screen's window sits beside the part being edited (`focus::spot`) and off the screen while
// no part is edited (kept shown, so its button guide lays itself out); the port's views place their clips where the
// view's file puts them.
fn put_panel(cx: &mut Ctx, spot: Option<[f32; 2]>) {
    const GUIDE: (f32, f32) = (12.0, 158.0);
    const AWAY: f32 = -8000.0;
    const NAMES: [&str; 2] = ["mcPanel", "mcCallouts"];
    let [x, y] = spot.unwrap_or([AWAY, super::draw::SPOT_START[1]]);
    let mut level = find_views(cx);
    let mut named: Vec<(usize, InstanceId)> = Vec::new();
    for _ in 0..3 {
        level = level.iter().flat_map(|&id| cx.player.children(id)).map(|(_, c)| c).collect();
        named = level
            .iter()
            .filter_map(|&c| {
                let name = cx.player.get(c)?.name.as_str();
                NAMES.iter().position(|n| *n == name).map(|k| (k, c))
            })
            .collect();
        if !named.is_empty() || level.is_empty() {
            break;
        }
    }
    for (k, id) in named {
        let parent = cx.player.get(id).and_then(|i| i.parent);
        let up = parent.and_then(|p| cx.player.world_matrix(p).inverse()).unwrap_or(Mat2d::IDENTITY);
        let (dx, dy) = if k == 0 { (0.0, 0.0) } else { GUIDE };
        let (tx, ty) = up.apply((x + dx) * 20.0, (y + dy) * 20.0);
        if let Some(i) = cx.player.get_mut(id) {
            i.matrix.tx = tx;
            i.matrix.ty = ty;
        }
    }
}
