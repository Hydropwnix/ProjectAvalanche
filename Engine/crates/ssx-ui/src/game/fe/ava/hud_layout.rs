use super::port_settings::read_file;
use crate::avm1::Ctx;
use crate::avm1::value::Value;
use crate::display::{HudPlaced, InstanceId};
use crate::draw::render::overlay::OverlayDraw;
use crate::game::fe::{ActionParam, FeEnv, FrontEnd};
use crate::game::hud::HudProvider;
use crate::game::hud::layout::{
    self, ELEMENTS, GRID, HudLayout, OPACITY_STEP, Placement, SIZE_STEP, SIZES, STAGE, Shown,
};
use crate::game::input::reader::PadValues;
use crate::geom::RectF;
use crate::text::Align;

pub const PROVIDER: &str = "avahudlayout";
pub const DP: &str = "dp_ava_hudlayout";
pub const OPEN_PAUSE: &str = "go_to_ava_hud_layout_pause";
pub const CLOSE_PAUSE: &str = "ava_hud_layout_close_pause";
const SOUND_STEP: i32 = 7;
const SOUND_REFUSED: i32 = 8;
const SOUND_SAVE: i32 = 1;
const COARSE: f32 = 4.0;
const STILL_FRAMES: u32 = 10;
const SETTLE_MAX_FRAMES: u32 = 90;
const HOLD_DELAY: f32 = 0.35;
const HOLD_EVERY: f32 = 0.07;
const MOVE_DELAY: f32 = 0.3;
const MOVE_EVERY: f32 = 0.07;
const MOVE_FAST_AFTER: f32 = 1.0;
const MOVE_FAST: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Pause,
}

#[derive(Clone, Copy, Debug, Default)]
struct Frozen {
    instance: Option<InstanceId>,
    stand_in: bool,
    rect: Option<RectF>,
    frames: u32,
    still: u32,
}

#[derive(Debug, Default)]
struct Words {
    editing: String,
    opacity: String,
    size: String,
    position: String,
    ask: String,
    ask_save: String,
    ask_discard: String,
    ask_keep: String,
    guide: [String; 7],
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    pub dir: [i8; 2],
    pub opacity: i8,
    pub size: i8,
}

#[derive(Clone, Copy, Debug, Default)]
struct Repeat {
    key: [i8; 2],
    held: f32,
    due: f32,
}

impl Repeat {
    fn fires(&mut self, key: [i8; 2], dt: f32, delay: f32, every: f32) -> u32 {
        if key == [0, 0] || key != self.key {
            *self = Repeat { key, held: 0.0, due: delay };
            return 0;
        }
        self.held += dt;
        let mut n = 0;
        while self.held >= self.due && n < 8 {
            self.due += every;
            n += 1;
        }
        n
    }
}

#[derive(Debug, Default)]
pub struct HudEditor {
    pub saved: HudLayout,
    loaded: bool,
    pub open: Option<Origin>,
    pub draft: HudLayout,
    pub focus: usize,
    pub editing: bool,
    pub asking: bool,
    pub coarse: bool,
    pub shown: Vec<Shown>,
    frozen: Vec<Frozen>,
    labels: Vec<String>,
    words: Words,
    spot: [f32; 2],
    extra: f32,
    moves: Repeat,
    fades: Repeat,
    sizes: Repeat,
    mouse: Option<Drag>,
}

#[derive(Clone, Copy, Debug)]
enum Drag {
    Move { from: [f32; 2], start: Placement, moved: bool },
    Fade { from: f32, start: u8 },
    Slider { row: usize },
}

/// One read of the pointer for the HUD's layout screen, in stage pixels.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pointer {
    pub at: [f32; 2],
    pub moved: bool,
    /// [went down, is down]
    pub left: [bool; 2],
    pub middle: [bool; 2],
    pub wheel: i32,
}

fn centre(r: &RectF) -> [f32; 2] {
    [(r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0]
}

impl HudEditor {
    pub fn live(&self) -> &HudLayout {
        if self.open.is_some() { &self.draft } else { &self.saved }
    }

    fn element(&self) -> &'static layout::Element {
        &ELEMENTS[self.focus.min(ELEMENTS.len() - 1)]
    }

    fn placement(&self) -> Placement {
        self.draft.get(self.element().id)
    }

    fn set(&mut self, p: Placement) {
        let pivot = p.pivot.or_else(|| self.anchor(self.focus));
        let id = self.element().id;
        self.draft.set(id, Placement { pivot, ..p });
    }

    fn changed(&self) -> bool {
        self.draft != self.saved
    }

    // PORT(choice): a part's box on the layout screen follows the part only until it has held still for a few frames
    // (or a few seconds have gone by) and is then held, so that the part's own animations (the score's and the trick
    // combo's) neither move nor size it.
    fn freeze(&mut self, shown: &[Shown]) {
        self.frozen.resize(ELEMENTS.len(), Frozen::default());
        for s in shown {
            let f = &mut self.frozen[s.element];
            if f.instance != s.instance || f.stand_in != s.stand_in {
                *f = Frozen { instance: s.instance, stand_in: s.stand_in, ..Frozen::default() };
            }
            if f.still >= STILL_FRAMES || f.frames >= SETTLE_MAX_FRAMES {
                continue;
            }
            f.frames += 1;
            let Some(r) = s.rect else { continue };
            let same = f
                .rect
                .is_some_and(|o| [o.x0 - r.x0, o.y0 - r.y0, o.x1 - r.x1, o.y1 - r.y1].iter().all(|d| d.abs() < 0.5));
            f.still = if same { f.still + 1 } else { 0 };
            f.rect = Some(r);
        }
    }

    fn rect(&self, s: &Shown) -> Option<RectF> {
        self.frozen.get(s.element).and_then(|f| f.rect).or(s.rect)
    }

    fn anchor(&self, element: usize) -> Option<[f32; 2]> {
        let s = self.shown.iter().find(|s| s.element == element)?;
        self.rect(s).as_ref().map(centre)
    }

    fn boxes(&self) -> Vec<(usize, [f32; 4], &Shown)> {
        self.shown
            .iter()
            .filter_map(|s| {
                let r = self.rect(s)?;
                let p = self.draft.get(ELEMENTS[s.element].id);
                let [px, py] = p.pivot.unwrap_or_else(|| centre(&r));
                let k = p.scale();
                let x0 = (r.x0 - px) * k + px + p.x;
                let y0 = (r.y0 - py) * k + py + p.y;
                let (w, h) = ((r.x1 - r.x0) * k, (r.y1 - r.y0) * k);
                Some((s.element, [x0, y0, w.max(4.0), h.max(4.0)], s))
            })
            .collect()
    }

    fn step(&self) -> f32 {
        if self.coarse { GRID * COARSE } else { GRID }
    }

    fn nudge(&mut self, [dx, dy]: [f32; 2], step: f32) -> bool {
        let p = self.placement();
        let x = if dx != 0.0 { layout::snap(p.x) + dx * step } else { p.x };
        let y = if dy != 0.0 { layout::snap(p.y) + dy * step } else { p.y };
        self.set(Placement { x, y, ..p });
        self.placement() != p
    }

    fn fade(&mut self, d: f32) -> bool {
        let p = self.placement();
        let opacity = if d > 0.0 {
            p.opacity.saturating_add(OPACITY_STEP).min(100)
        } else {
            p.opacity.saturating_sub(OPACITY_STEP)
        };
        self.set(Placement { opacity, ..p });
        self.placement().opacity != p.opacity
    }

    fn grow(&mut self, d: f32) -> bool {
        let p = self.placement();
        let size = if d > 0.0 { p.size.saturating_add(SIZE_STEP) } else { p.size.saturating_sub(SIZE_STEP) };
        self.set(Placement { size, ..p });
        self.placement().size != p.size
    }

    fn take(&mut self, k: usize) -> bool {
        let changed = self.focus != k;
        self.focus = k;
        changed
    }

    // PORT(choice): the layout screen's D-pad goes to the nearest part's box in that direction, measured from the
    // picked box's edge (boxes level with it first), and round to the far side when none is left that way; the
    // frame, a box over the whole screen, is reached with the bumpers or the pointer only.
    fn step_focus(&mut self, dx: f32, dy: f32) -> bool {
        let boxes: Vec<(usize, [f32; 4])> = self.boxes().into_iter().map(|b| (b.0, b.1)).collect();
        let Some(&(_, here)) = boxes.iter().find(|b| b.0 == self.focus) else {
            return self.cycle(1.0);
        };
        let frame = ELEMENTS.iter().position(|e| e.id == "frame");
        let span = |r: &[f32; 4], x: bool| if x { [r[0], r[0] + r[2]] } else { [r[1], r[1] + r[3]] };
        let horizontal = dx != 0.0;
        let way = if horizontal { dx } else { dy };
        let [h0, h1] = span(&here, horizontal);
        let [p0, p1] = span(&here, !horizontal);
        let mid = |r: &[f32; 4], x: bool| {
            let [a, b] = span(r, x);
            (a + b) / 2.0
        };
        let scored = |wrap: bool| {
            boxes
                .iter()
                .filter(|b| b.0 != self.focus && Some(b.0) != frame)
                .filter_map(|&(k, r)| {
                    let [b0, b1] = span(&r, horizontal);
                    let ahead = (mid(&r, horizontal) - mid(&here, horizontal)) * way;
                    let along = if way > 0.0 { b0 - h1 } else { h0 - b1 };
                    let [q0, q1] = span(&r, !horizontal);
                    let apart = (q0 - p1).max(p0 - q1).max(0.0);
                    let off = (mid(&r, !horizontal) - mid(&here, !horizontal)).abs();
                    let level = if apart > 0.0 { 1.0 } else { 0.0 };
                    if wrap {
                        (ahead < -1.0).then_some((level * 10_000.0 + apart * 2.0 + off * 0.25 - ahead.abs(), k))
                    } else {
                        (ahead > 1.0).then_some((level * 10_000.0 + along.max(0.0) + apart * 2.0 + off * 0.25, k))
                    }
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
        };
        scored(false).or_else(|| scored(true)).is_some_and(|(_, k)| self.take(k))
    }

    // PORT(choice): the bumpers (while no part is picked) step through every part's box in reading order (by its top,
    // then its left), round from the last to the first.
    fn cycle(&mut self, d: f32) -> bool {
        let mut order: Vec<(usize, [f32; 4])> = self.boxes().into_iter().map(|b| (b.0, b.1)).collect();
        if order.is_empty() {
            return false;
        }
        order.sort_by(|a, b| {
            let row = |r: &[f32; 4]| (r[1] / 40.0).floor();
            row(&a.1).total_cmp(&row(&b.1)).then(a.1[0].total_cmp(&b.1[0]))
        });
        let n = order.len();
        let next = match order.iter().position(|b| b.0 == self.focus) {
            Some(i) if d > 0.0 => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None => 0,
        };
        self.take(order[next].0)
    }

    // PORT(choice): the frame's box spans the screen, so the pointer takes it only near its edge (where its corners
    // draw); elsewhere a press over no other part lets the picked part go.
    fn part_at(&self, [x, y]: [f32; 2]) -> Option<usize> {
        self.boxes()
            .into_iter()
            .filter(|(_, r, _)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3])
            .filter(|(k, r, _)| {
                ELEMENTS[*k].id != "frame" || {
                    let edge = (x - r[0]).min(r[0] + r[2] - x).min(y - r[1]).min(r[1] + r[3] - y);
                    edge < FRAME_EDGE
                }
            })
            .min_by(|a, b| (a.1[2] * a.1[3]).total_cmp(&(b.1[2] * b.1[3])))
            .map(|b| b.0)
    }

    fn panel_rect(&self) -> Option<[f32; 4]> {
        (self.editing && !self.asking).then(|| [self.spot[0], self.spot[1], PANEL_W, PANEL_H])
    }

    fn slider_at(&self, [x, y]: [f32; 2]) -> Option<usize> {
        let [px, py, ..] = self.panel_rect()?;
        let (x0, x1) = (px + SLIDER[0] - 12.0, px + SLIDER[0] + SLIDER[1] + 12.0);
        (0..2).find(|&row| {
            let top = py + ROWS_Y + ROW_H * row as f32;
            x >= x0 && x <= x1 && y >= top && y < top + ROW_H
        })
    }

    fn slide(&mut self, row: usize, x: f32) -> bool {
        let f = ((x - self.spot[0] - SLIDER[0]) / SLIDER[1]).clamp(0.0, 1.0);
        let p = self.placement();
        let q = if row == 0 {
            Placement { opacity: (f * 100.0).round() as u8, ..p }
        } else {
            Placement { size: SIZES.0 + (f * f32::from(SIZES.1 - SIZES.0)).round() as u16, ..p }
        };
        self.set(q);
        self.placement() != p
    }

    fn has_box(&self, k: usize) -> bool {
        self.boxes().iter().any(|b| b.0 == k)
    }
}

pub fn load_once(fe: &mut FrontEnd) {
    if fe.ava.hud.loaded {
        return;
    }
    fe.ava.hud.loaded = true;
    let Some(path) = fe.ava.options.file.clone() else { return };
    match read_file(&path) {
        Ok(m) => {
            let mut problems = Vec::new();
            fe.ava.hud.saved = HudLayout::from_json(m.get(layout::MEMBER), &mut problems);
            for p in problems {
                fe.note(format!("hud layout: {p}"));
            }
        }
        Err(e) => fe.note(format!("hud layout: ERROR {e:#}; the HUD's own places kept")),
    }
}

pub fn open(fe: &mut FrontEnd, env: &mut FeEnv, origin: Origin) {
    load_once(fe);
    let h = &mut fe.ava.hud;
    h.draft = h.saved.clone();
    h.open = Some(origin);
    h.focus = 1;
    h.editing = false;
    h.asking = false;
    h.coarse = false;
    h.frozen.clear();
    h.labels = ELEMENTS.iter().map(|e| env.loc.text(e.label)).collect();
    h.words = Words {
        editing: env.loc.text("TXT_AVA_HUD_EDITING"),
        opacity: env.loc.text("TXT_AVA_HUD_OPACITY"),
        size: env.loc.text("TXT_AVA_HUD_SIZE"),
        position: env.loc.text("TXT_AVA_HUD_POSITION"),
        ask: env.loc.text("TXT_AVA_HUD_ASK"),
        ask_save: env.loc.text("TXT_AVA_HUD_ASK_SAVE"),
        ask_discard: env.loc.text("TXT_AVA_HUD_ASK_DISCARD"),
        ask_keep: env.loc.text("TXT_AVA_HUD_ASK_KEEP"),
        guide: [
            "TXT_AVA_HUD_CHOOSE",
            "TXT_AVA_HUD_NEXT",
            "TXT_AVA_HUD_EDIT",
            "TXT_AVA_HUD_RESET_ALL",
            "TXT_AVA_HUD_SAVE",
            "TXT_AVA_HUD_BACK",
            "TXT_AVA_HUD_MOUSE",
        ]
        .map(|k| env.loc.text(k)),
    };
    h.mouse = None;
    h.spot = [PANEL_X[1], PANEL_Y[0]];
    fe.publish.push(DP.into());
    fe.note(format!("hud layout: opened from {origin:?}"));
    env.nav_events.push(OPEN_PAUSE.into());
}

fn close(fe: &mut FrontEnd, env: &mut FeEnv) {
    if fe.ava.hud.open.take().is_none() {
        return;
    }
    fe.ava.hud.shown.clear();
    env.nav_events.push(CLOSE_PAUSE.into());
}

fn save(fe: &mut FrontEnd) {
    let layout = fe.ava.hud.draft.clone();
    fe.ava.hud.saved = layout.clone();
    if fe.ava.options.file.is_none() {
        fe.note("hud layout: ERROR no settings file named: the layout is kept until the game ends");
        return;
    }
    super::options::reload(fe);
    fe.ava.options.settings.hud_layout = layout;
    super::options::save(fe, super::options::BROKEN_POPUP);
    fe.note(format!("hud layout: saved ({})", fe.ava.hud.saved.to_json()));
}

pub fn action(fe: &mut FrontEnd, env: &mut FeEnv, action: &str, param: &ActionParam) {
    if fe.ava.hud.open.is_none() {
        return;
    }
    let d = if param.number.is_finite() { param.number.signum() as f32 } else { 0.0 };
    if fe.ava.hud.asking {
        match action {
            "A_AvaHudSelect" | "A_AvaHudSave" => {
                save(fe);
                fe.play_sound(SOUND_SAVE);
                close(fe, env);
            }
            "A_AvaHudReset" => {
                fe.note("hud layout: left without saving");
                close(fe, env);
            }
            "A_AvaHudBack" => {
                fe.ava.hud.asking = false;
                fe.publish.push(DP.into());
            }
            _ => {}
        }
        return;
    }
    fe.publish.push(DP.into());
    let h = &mut fe.ava.hud;
    let step = h.step();
    let p = h.placement();
    let changed = match action {
        "A_AvaHudSave" => {
            save(fe);
            fe.play_sound(SOUND_SAVE);
            close(fe, env);
            return;
        }
        "A_AvaHudBack" if h.editing => {
            h.editing = false;
            true
        }
        "A_AvaHudBack" => {
            if h.changed() {
                h.asking = true;
                fe.play_sound(SOUND_STEP);
            } else {
                close(fe, env);
            }
            return;
        }
        "A_AvaHudSelect" => {
            let has_box = h.boxes().iter().any(|b| b.0 == h.focus);
            if has_box {
                h.editing = !h.editing;
            }
            has_box
        }
        "A_AvaHudMoveX" | "A_AvaHudMoveY" if d != 0.0 && !h.editing => {
            if action == "A_AvaHudMoveX" {
                h.step_focus(d, 0.0)
            } else {
                h.step_focus(0.0, d)
            }
        }
        "A_AvaHudOpacity" if d != 0.0 && !h.editing => h.cycle(d),
        "A_AvaHudResetAll" if !h.editing => {
            let was = !h.draft.is_default();
            h.draft = HudLayout::default();
            was
        }
        _ if !h.editing => return,
        "A_AvaHudMoveX" if d != 0.0 => h.nudge([d, 0.0], step),
        "A_AvaHudMoveY" if d != 0.0 => h.nudge([0.0, d], step),
        "A_AvaHudOpacity" if d != 0.0 => h.fade(d),
        "A_AvaHudSize" if d != 0.0 => h.grow(d),
        "A_AvaHudStep" => {
            h.coarse = !h.coarse;
            true
        }
        "A_AvaHudReset" | "A_AvaHudResetAll" => {
            h.set(Placement::default());
            !p.is_default()
        }
        _ => return,
    };
    fe.play_sound(if changed { SOUND_STEP } else { SOUND_REFUSED });
}

pub fn held(pads: &[PadValues]) -> Held {
    use crate::game::input::reader as r;
    let (mut x, mut y, mut o, mut z) = ([false; 2], [false; 2], [false; 2], [false; 2]);
    for p in pads {
        let b = |s: usize| p.buttons[s] > 0.5;
        x[0] |= b(r::DPAD_LEFT) || p.sticks[0] < -0.4;
        x[1] |= b(r::DPAD_RIGHT) || p.sticks[0] > 0.4;
        y[0] |= b(r::DPAD_UP) || p.sticks[1] > 0.4;
        y[1] |= b(r::DPAD_DOWN) || p.sticks[1] < -0.4;
        o[0] |= b(r::LEFT_SHOULDER);
        o[1] |= b(r::RIGHT_SHOULDER);
        z[0] |= p.buttons[r::LEFT_TRIGGER] > 0.3;
        z[1] |= p.buttons[r::RIGHT_TRIGGER] > 0.3;
    }
    let way = |[less, more]: [bool; 2]| i8::from(more) - i8::from(less);
    Held { dir: [way(x), way(y)], opacity: way(o), size: way(z) }
}

// PORT(choice): on the HUD's layout screen a held bumper or trigger keeps fading or sizing the part being edited, and a
// held direction keeps moving it, faster after a second; the port's menus otherwise take one step a press.
pub fn hold(fe: Option<&mut FrontEnd>, held: Held, dt: f32) {
    let Some(fe) = fe else { return };
    let h = &mut fe.ava.hud;
    if h.open.is_none() || h.asking || !h.editing {
        h.moves = Repeat::default();
        h.fades = Repeat::default();
        h.sizes = Repeat::default();
        return;
    }
    let mut changed = false;
    for _ in 0..h.fades.fires([held.opacity, 0], dt, HOLD_DELAY, HOLD_EVERY) {
        changed |= h.fade(f32::from(held.opacity));
    }
    for _ in 0..h.sizes.fires([held.size, 0], dt, HOLD_DELAY, HOLD_EVERY) {
        changed |= h.grow(f32::from(held.size));
    }
    let n = h.moves.fires(held.dir, dt, MOVE_DELAY, MOVE_EVERY);
    let step = if h.moves.held >= MOVE_FAST_AFTER { h.step() * MOVE_FAST } else { h.step() };
    for _ in 0..n {
        changed |= h.nudge(held.dir.map(f32::from), step);
    }
    if changed {
        fe.play_sound(SOUND_STEP);
        fe.publish.push(DP.into());
    }
}

// PORT(choice): the pointer on the HUD's layout screen: the part under it is the one picked out, a left press picks it
// for editing and dragging moves it (snapped to the grid's step), the wheel sizes the part under it, and the middle
// button held and dragged left or right fades it; the window's sliders follow a press or a drag along them. A press
// on the window elsewhere (its button guide) goes on to the menus. The console has no pointer. Returns whether the
// read goes on to the menus.
pub fn pointer(fe: &mut FrontEnd, m: Pointer) -> bool {
    let h = &mut fe.ava.hud;
    if h.open.is_none() {
        return true;
    }
    if h.asking {
        h.mouse = None;
        return true;
    }
    let mut publish = false;
    let mut sound = None;
    let inside = |r: [f32; 4], [x, y]: [f32; 2]| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3];
    let on_panel = h.panel_rect().is_some_and(|r| inside(r, m.at));
    if m.left[0] {
        if let Some(row) = h.slider_at(m.at) {
            h.mouse = Some(Drag::Slider { row });
            publish |= h.slide(row, m.at[0]);
        } else if on_panel {
            h.mouse = None;
            return true;
        } else if let Some(k) = h.part_at(m.at) {
            publish |= h.take(k) || !h.editing;
            h.editing = true;
            h.mouse = Some(Drag::Move { from: m.at, start: h.placement(), moved: false });
            sound = Some(SOUND_STEP);
        } else if h.editing {
            h.editing = false;
            h.mouse = None;
            publish = true;
            sound = Some(SOUND_STEP);
        }
    } else if m.middle[0] && !on_panel {
        if let Some(k) = h.part_at(m.at).or_else(|| h.has_box(h.focus).then_some(h.focus)) {
            publish |= h.take(k) || !h.editing;
            h.editing = true;
            h.mouse = Some(Drag::Fade { from: m.at[0], start: h.placement().opacity });
        }
    }
    match h.mouse {
        Some(Drag::Move { from, start, moved }) if m.left[1] => {
            let step = h.step();
            let (dx, dy) = (m.at[0] - from[0], m.at[1] - from[1]);
            let moved = moved || dx.abs() >= 3.0 || dy.abs() >= 3.0;
            if moved {
                let snap = |v: f32| (v / step).round() * step;
                let before = h.placement();
                h.set(Placement { x: snap(start.x + dx), y: snap(start.y + dy), ..before });
                publish |= h.placement() != before;
            }
            h.mouse = Some(Drag::Move { from, start, moved });
        }
        Some(Drag::Slider { row }) if m.left[1] => {
            if m.moved {
                publish |= h.slide(row, m.at[0]);
            }
        }
        Some(Drag::Fade { from, start }) if m.middle[1] => {
            let before = h.placement();
            let opacity = (f32::from(start) + (m.at[0] - from) / 2.0).round().clamp(0.0, 100.0) as u8;
            h.set(Placement { opacity, ..before });
            publish |= h.placement() != before;
        }
        Some(Drag::Move { moved: true, .. }) | Some(Drag::Fade { .. }) => {
            h.mouse = None;
            sound = Some(SOUND_STEP);
        }
        Some(_) => h.mouse = None,
        None => {}
    }
    if m.wheel != 0
        && !on_panel
        && let Some(k) = h.part_at(m.at).or_else(|| (h.editing && h.has_box(h.focus)).then_some(h.focus))
    {
        publish |= h.take(k) || !h.editing;
        h.editing = true;
        let mut changed = false;
        for _ in 0..m.wheel.unsigned_abs() {
            changed |= h.grow(m.wheel.signum() as f32);
        }
        publish |= changed;
        sound = Some(if changed { SOUND_STEP } else { SOUND_REFUSED });
    }
    if m.moved
        && h.mouse.is_none()
        && !h.editing
        && let Some(k) = h.part_at(m.at)
    {
        publish |= h.take(k);
    }
    if let Some(s) = sound {
        fe.play_sound(s);
    }
    if publish {
        fe.publish.push(DP.into());
    }
    false
}

pub fn build(fe: &FrontEnd, cx: &mut Ctx) -> Option<Value> {
    let h = &fe.ava.hud;
    h.open?;
    let o = Value::Object(cx.new_object());
    let p = h.placement();
    let name = h.labels.get(h.focus).cloned().unwrap_or_default();
    let mode = if h.editing { format!("{} · {} px", h.words.editing, h.step()) } else { String::new() };
    let g = &h.words.guide;
    let fields: [(&str, Value); 21] = [
        ("part", Value::str(&name)),
        ("mode", Value::str(&mode)),
        ("opacityLabel", Value::str(&h.words.opacity)),
        ("opacity", Value::str(&format!("{}%", p.opacity))),
        ("sizeLabel", Value::str(&h.words.size)),
        ("size", Value::str(&format!("{}%", p.size))),
        ("posLabel", Value::str(&h.words.position)),
        ("pos", Value::str(&format!("{:+}, {:+}", p.x.round() as i32, p.y.round() as i32))),
        ("ask", Value::str(&h.words.ask)),
        ("askSave", Value::str(&h.words.ask_save)),
        ("askDiscard", Value::str(&h.words.ask_discard)),
        ("askKeep", Value::str(&h.words.ask_keep)),
        ("bAsk", Value::Bool(h.asking)),
        ("bGuide", Value::Bool(!h.editing && !h.asking)),
        ("guideChoose", Value::str(&g[0])),
        ("guideNext", Value::str(&g[1])),
        ("guideEdit", Value::str(&g[2])),
        ("guideResetAll", Value::str(&g[3])),
        ("guideSave", Value::str(&g[4])),
        ("guideBack", Value::str(&g[5])),
        ("guideMouse", Value::str(&g[6])),
    ];
    for (k, v) in fields {
        let _ = cx.set_member(&o, k, v);
    }
    Some(o)
}

pub fn deactivate(fe: &mut FrontEnd) {
    if fe.ava.hud.open.take().is_some() {
        fe.note("hud layout: the screen closed without saving");
    }
    fe.ava.hud.shown.clear();
}

// PORT(choice): every frame the parts of the HUD the player moved or faded (`hud::layout`) are told to the draw by
// their clips, and while the HUD's layout screen is up each part's box is measured for it; the console's HUD is drawn
// where its views place it.
pub fn place(fe: Option<&mut FrontEnd>, hud: &HudProvider, cx: &mut Ctx) {
    cx.player.hud_placements.clear();
    cx.player.on_top.clear();
    let Some(fe) = fe else { return };
    load_once(fe);
    let editing = fe.ava.hud.open.is_some();
    if !editing && fe.ava.hud.saved.is_default() {
        return;
    }
    let shown = layout::find(cx, hud.bound(), editing);
    let h = &mut fe.ava.hud;
    if editing {
        h.freeze(&shown);
        h.shown = shown.clone();
        h.extra = cx.player.hud_extra as f32;
        let boxes = h.boxes();
        if let Some(focused) = boxes.iter().find(|b| b.0 == h.focus).map(|b| b.1) {
            let others: Vec<[f32; 4]> =
                boxes.iter().filter(|b| b.0 != h.focus && b.1[2] < STAGE.0 / 2.0).map(|b| b.1).collect();
            h.spot = spot(h.spot, focused, &others, h.extra);
        }
    }
    let l = h.live();
    for s in &shown {
        let p = l.get(ELEMENTS[s.element].id);
        if p.is_default() && !s.example {
            continue;
        }
        let pivot = p.pivot.or_else(|| h.anchor(s.element)).or_else(|| s.rect.as_ref().map(centre)).unwrap_or_default();
        let example = s.example && !s.stand_in;
        let placed = HudPlaced { offset: [p.x, p.y], alpha: p.alpha(), scale: p.scale(), pivot, example };
        if let Some(instance) = s.instance {
            cx.player.hud_placements.insert(instance, placed);
        }
    }
    if editing {
        cx.player.on_top = view_ids(cx);
        put_panel(cx, if h.editing && !h.asking { h.spot } else { [PANEL_AWAY, PANEL_Y[0]] });
    } else {
        h.shown.clear();
    }
}

const VIEWS: [&str; 2] = ["ava_hudlayout", "ava_hudlayout_pause"];

// PORT(choice): the layout screen's window sits on the side of the screen away from the part being edited, so that the
// part shows, and off the screen while no part is being edited (kept shown, so that its button guide lays itself out);
// the port's views place their clips where the view's file puts them.
fn view_ids(cx: &Ctx) -> Vec<InstanceId> {
    let mut level: Vec<InstanceId> = cx.player.levels.values().copied().collect();
    for _ in 0..6 {
        let found: Vec<InstanceId> = level
            .iter()
            .copied()
            .filter(|&id| cx.player.get(id).is_some_and(|i| VIEWS.contains(&i.name.as_str())))
            .collect();
        if !found.is_empty() {
            return found;
        }
        level = level.iter().flat_map(|&id| cx.player.children(id)).map(|(_, c)| c).collect();
    }
    Vec::new()
}

fn find_in_view(cx: &Ctx, views: &[&str], names: &[&str]) -> Vec<(usize, InstanceId)> {
    let mut level: Vec<InstanceId> = cx.player.levels.values().copied().collect();
    let mut view = None;
    for _ in 0..6 {
        view = level.iter().copied().find(|&id| cx.player.get(id).is_some_and(|i| views.contains(&i.name.as_str())));
        if view.is_some() {
            break;
        }
        level = level.iter().flat_map(|&id| cx.player.children(id)).map(|(_, c)| c).collect();
    }
    let mut level: Vec<InstanceId> = view.into_iter().collect();
    for _ in 0..3 {
        level = level.iter().flat_map(|&id| cx.player.children(id)).map(|(_, c)| c).collect();
        let found: Vec<(usize, InstanceId)> = level
            .iter()
            .filter_map(|&c| {
                let name = cx.player.get(c)?.name.as_str();
                names.iter().position(|n| *n == name).map(|k| (k, c))
            })
            .collect();
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

fn put_panel(cx: &mut Ctx, [x, y]: [f32; 2]) {
    for (k, id) in find_in_view(cx, &VIEWS, &["mcPanel", "mcCallouts"]) {
        if let Some(i) = cx.player.get_mut(id) {
            let (dx, dy) = if k == 0 { (0.0, 0.0) } else { GUIDE };
            i.matrix.tx = (x + dx) * 20.0;
            i.matrix.ty = (y + dy) * 20.0;
        }
    }
}

fn cover(a: [f32; 4], b: [f32; 4]) -> f32 {
    let w = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
    let h = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
    w.max(0.0) * h.max(0.0)
}

fn gap(a: [f32; 4], b: [f32; 4]) -> f32 {
    let dx = (a[0] - (b[0] + b[2])).max(b[0] - (a[0] + a[2])).max(0.0);
    let dy = (a[1] - (b[1] + b[3])).max(b[1] - (a[1] + a[3])).max(0.0);
    dx.hypot(dy)
}

// PORT(choice): the editing window sits beside the picked part (below it, above it, or to a side, on screen), and
// stays put while the part (with a margin) stays clear of it and within reach of it; when the part being moved comes
// under it or goes too far, it goes to the place beside the part that covers the part least, then is nearest to it,
// then covers the other parts least, so it keeps close without following every step. The console's HUD has no layout
// screen.
fn spot(now: [f32; 2], part: [f32; 4], others: &[[f32; 4]], extra: f32) -> [f32; 2] {
    let near = [part[0] - SPOT_MARGIN, part[1] - SPOT_MARGIN, part[2] + 2.0 * SPOT_MARGIN, part[3] + 2.0 * SPOT_MARGIN];
    let window = |p: [f32; 2]| [p[0], p[1], PANEL_W, PANEL_H];
    let (x_lo, x_hi) = (SPOT_EDGE - extra, STAGE.0 + extra - SPOT_EDGE - PANEL_W);
    let (y_lo, y_hi) = (SPOT_EDGE, STAGE.1 - SPOT_EDGE - PANEL_H);
    let on_screen = |[x, y]: [f32; 2]| [x.clamp(x_lo, x_hi), y.clamp(y_lo, y_hi)];
    if on_screen(now) == now && cover(near, window(now)) <= 0.0 && gap(window(now), part) <= SPOT_REACH {
        return now;
    }
    let [x, y, w, h] = part;
    let g = SPOT_MARGIN + 4.0;
    let (mid_x, mid_y) = (x + w / 2.0 - PANEL_W / 2.0, y + h / 2.0 - PANEL_H / 2.0);
    let (below, above) = (y + h + g, y - g - PANEL_H);
    let (right, left) = (x + w + g, x - g - PANEL_W);
    let places = [
        [mid_x, below],
        [mid_x, above],
        [x, below],
        [x, above],
        [x + w - PANEL_W, below],
        [x + w - PANEL_W, above],
        [right, mid_y],
        [left, mid_y],
        [right, y],
        [left, y],
        [right, y + h - PANEL_H],
        [left, y + h - PANEL_H],
    ]
    .map(on_screen);
    let key = |p: &[f32; 2]| {
        let mine = cover(near, window(*p));
        let far = gap(window(*p), part);
        let theirs: f32 = others.iter().map(|o| cover(*o, window(*p))).sum();
        (mine, far + theirs * SPOT_COVER_COST)
    };
    places
        .iter()
        .min_by(|a, b| {
            let (a, b) = (key(a), key(b));
            a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
        })
        .copied()
        .unwrap_or(now)
}

fn overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

fn rect(out: &mut Vec<OverlayDraw>, r: [f32; 4], holes: &[[f32; 4]], color: [f32; 4]) {
    let [x, y, w, h] = r;
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let Some((&hole, rest)) = holes.split_first() else {
        out.push(OverlayDraw::Rect { x, y, w, h, color });
        return;
    };
    if !overlaps(r, hole) {
        rect(out, r, rest, color);
        return;
    }
    let [hx, hy, hw, hh] = hole;
    let (top, bottom) = (hy.max(y), (hy + hh).min(y + h));
    rect(out, [x, y, w, top - y], rest, color);
    rect(out, [x, bottom, w, y + h - bottom], rest, color);
    rect(out, [x, top, hx - x, bottom - top], rest, color);
    rect(out, [hx + hw, top, x + w - hx - hw, bottom - top], rest, color);
}

fn frame(out: &mut Vec<OverlayDraw>, r: [f32; 4], t: f32, holes: &[[f32; 4]], color: [f32; 4]) {
    let [x, y, w, h] = r;
    rect(out, [x - t, y - t, w + 2.0 * t, t], holes, color);
    rect(out, [x - t, y + h, w + 2.0 * t, t], holes, color);
    rect(out, [x - t, y, t, h], holes, color);
    rect(out, [x + w, y, t, h], holes, color);
}

#[allow(clippy::too_many_arguments)]
fn text(
    out: &mut Vec<OverlayDraw>,
    s: &str,
    x: f32,
    y: f32,
    size: f32,
    color: [f32; 4],
    align: Align,
    holes: &[[f32; 4]],
) {
    let w = s.chars().count() as f32 * size * 0.5;
    let x0 = match align {
        Align::Center => x - w / 2.0,
        Align::Right => x - w,
        _ => x,
    };
    if holes.iter().any(|&h| overlaps([x0, y, w, size * 1.2], h)) {
        return;
    }
    out.push(OverlayDraw::Text { text: s.to_string(), x, y, size, color, align, shadow: true, clip: None });
}

const GRID_LINE: [f32; 4] = [1.0, 1.0, 1.0, 0.07];
const GRID_MAJOR: [f32; 4] = [1.0, 1.0, 1.0, 0.16];
const GRID_CENTRE: [f32; 4] = [0.4, 0.8, 1.0, 0.45];
const CENTRE_W: f32 = 3.0;
const BOX: [f32; 4] = [1.0, 1.0, 1.0, 0.55];
const FOCUS: [f32; 4] = [1.0, 0.62, 0.1, 1.0];
const PICKED: [f32; 4] = [1.0, 0.8, 0.12, 1.0];
const STAND_IN: [f32; 4] = [0.35, 0.85, 1.0, 0.16];
const TRACK: [f32; 4] = [1.0, 1.0, 1.0, 0.2];
const MAJOR_EVERY: i32 = 8;
const FRAME_EDGE: f32 = 40.0;
const PANEL_X: [f32; 2] = [90.0, 590.0];
const PANEL_AWAY: f32 = -8000.0;
const GUIDE: (f32, f32) = (12.0, 158.0);
const PANEL_Y: [f32; 2] = [181.0, 470.0];
const SPOT_MARGIN: f32 = 12.0;
const SPOT_REACH: f32 = 140.0;
const SPOT_COVER_COST: f32 = 0.002;
const SPOT_EDGE: f32 = 12.0;
const PANEL_W: f32 = 600.0;
// (the button guide's bar while no part is picked: `mcGuide` in the view ava_hudlayout, with a margin)
const GUIDE_BAR: [f32; 4] = [115.0, 662.0, 1050.0, 48.0];
const PANEL_H: f32 = 200.0;
const SLIDER: [f32; 2] = [165.0, 315.0];
const ROWS_Y: f32 = 46.0;
const ROW_H: f32 = 34.0;

impl HudEditor {
    pub fn draws(&self) -> Vec<OverlayDraw> {
        let mut out = Vec::new();
        if self.open.is_none() || self.asking {
            return out;
        }
        let [px, py] = self.spot;
        let panel = [[px - 6.0, py - 5.0, PANEL_W + 12.0, PANEL_H + 12.0]];
        let bar = [GUIDE_BAR];
        let holes: &[[f32; 4]] = if self.editing { &panel } else { &bar };
        let line = |k: i32, n: i32| {
            if k * 2 == n {
                GRID_CENTRE
            } else if k.rem_euclid(MAJOR_EVERY) == 0 {
                GRID_MAJOR
            } else {
                GRID_LINE
            }
        };
        let (left, right) = (-self.extra, STAGE.0 + self.extra);
        let (cols, rows) = ((STAGE.0 / GRID) as i32, (STAGE.1 / GRID) as i32);
        for k in (left / GRID).ceil() as i32..=(right / GRID).floor() as i32 {
            let w = if k * 2 == cols { CENTRE_W } else { 1.0 };
            let x = k as f32 * GRID - (w - 1.0) / 2.0;
            rect(&mut out, [x, 0.0, w, STAGE.1], holes, line(k, cols));
        }
        for k in 1..rows {
            let h = if k * 2 == rows { CENTRE_W } else { 1.0 };
            let y = k as f32 * GRID - (h - 1.0) / 2.0;
            rect(&mut out, [left, y, right - left, h], holes, line(k, rows));
        }
        let mut boxes = self.boxes();
        boxes.sort_by_key(|b| b.0 == self.focus);
        for (k, r, s) in boxes {
            let focused = k == self.focus;
            let p = self.draft.get(ELEMENTS[k].id);
            let name = self.labels.get(k).map_or(ELEMENTS[k].id, String::as_str);
            if s.stand_in {
                rect(&mut out, r, holes, [STAND_IN[0], STAND_IN[1], STAND_IN[2], STAND_IN[3] * p.alpha()]);
                let size = (15.0 * p.scale()).clamp(10.0, 28.0);
                let (cx, cy) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0 - size * 0.6);
                text(&mut out, name, cx, cy, size, [1.0, 1.0, 1.0, p.alpha()], Align::Center, holes);
            }
            let (colour, t) = match (focused, self.editing) {
                (true, true) => (PICKED, 3.0),
                (true, false) => (FOCUS, 2.0),
                _ => (BOX, 1.0),
            };
            if focused && self.editing {
                rect(&mut out, r, holes, [PICKED[0], PICKED[1], PICKED[2], 0.08]);
            }
            frame(&mut out, r, t, holes, colour);
            let label = name;
            let ly = if r[1] > 18.0 { r[1] - 17.0 - t } else { r[1] + r[3] + 2.0 + t };
            text(&mut out, label, r[0], ly, 14.0, colour, Align::Left, holes);
        }
        if !self.editing {
            return out;
        }
        let p = self.placement();
        let c = PICKED;
        let opacity = p.alpha();
        let size = f32::from(p.size.saturating_sub(SIZES.0)) / f32::from(SIZES.1 - SIZES.0);
        for (row, f) in [opacity, size].into_iter().enumerate() {
            let (x, w) = (px + SLIDER[0], SLIDER[1]);
            let y = py + ROWS_Y + ROW_H * row as f32 + 13.0;
            out.push(OverlayDraw::Rect { x, y, w, h: 4.0, color: TRACK });
            out.push(OverlayDraw::Rect { x, y, w: w * f, h: 4.0, color: c });
            out.push(OverlayDraw::Rect { x: x + w * f - 3.0, y: y - 5.0, w: 6.0, h: 14.0, color: c });
        }
        out
    }
}

impl crate::game::GameUi {
    pub fn hud_editor_draws(&self) -> Vec<OverlayDraw> {
        self.fe.as_ref().map_or_else(Vec::new, |f| f.ava.hud.draws())
    }
}
