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
pub const OPEN: &str = "go_to_ava_hud_layout";
pub const OPEN_PAUSE: &str = "go_to_ava_hud_layout_pause";
pub const CLOSE: &str = "ava_hud_layout_close";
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
    Options,
    Pause,
}

#[derive(Clone, Copy, Debug, Default)]
struct Frozen {
    instance: Option<InstanceId>,
    rect: Option<RectF>,
    frames: u32,
    still: u32,
}

#[derive(Debug, Default)]
struct Words {
    title: String,
    editing: String,
    opacity: String,
    size: String,
    position: String,
    example: String,
    ask: String,
    ask_save: String,
    ask_discard: String,
    ask_keep: String,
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
    left: bool,
    guide: bool,
    moves: Repeat,
    fades: Repeat,
    sizes: Repeat,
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
            if f.instance != s.instance {
                *f = Frozen { instance: s.instance, ..Frozen::default() };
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

    fn step_focus(&mut self, dx: f32, dy: f32) -> bool {
        let boxes: Vec<(usize, [f32; 4])> = self.boxes().into_iter().map(|b| (b.0, b.1)).collect();
        let mid = |r: &[f32; 4]| [r[0] + r[2] / 2.0, r[1] + r[3] / 2.0];
        let Some(here) = boxes.iter().find(|b| b.0 == self.focus).map(|b| mid(&b.1)) else {
            return boxes.first().is_some_and(|b| {
                self.focus = b.0;
                true
            });
        };
        let next = boxes
            .iter()
            .filter(|b| b.0 != self.focus)
            .filter_map(|b| {
                let [x, y] = mid(&b.1);
                let (ax, ay) = (x - here[0], y - here[1]);
                let along = ax * dx + ay * dy;
                (along > 1.0).then(|| (along + 2.0 * (ax * dy - ay * dx).abs(), b.0))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        next.is_some_and(|(_, k)| {
            self.focus = k;
            true
        })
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
        title: env.loc.text("TXT_AVA_HUD_TITLE"),
        editing: env.loc.text("TXT_AVA_HUD_EDITING"),
        opacity: env.loc.text("TXT_AVA_HUD_OPACITY"),
        size: env.loc.text("TXT_AVA_HUD_SIZE"),
        position: env.loc.text("TXT_AVA_HUD_POSITION"),
        example: env.loc.text("TXT_AVA_HUD_EXAMPLE"),
        ask: env.loc.text("TXT_AVA_HUD_ASK"),
        ask_save: env.loc.text("TXT_AVA_HUD_ASK_SAVE"),
        ask_discard: env.loc.text("TXT_AVA_HUD_ASK_DISCARD"),
        ask_keep: env.loc.text("TXT_AVA_HUD_ASK_KEEP"),
    };
    h.left = false;
    h.guide = true;
    fe.publish.push(DP.into());
    fe.note(format!("hud layout: opened from {origin:?}"));
    env.nav_events.push(if origin == Origin::Pause { OPEN_PAUSE } else { OPEN }.into());
}

fn close(fe: &mut FrontEnd, env: &mut FeEnv) {
    let Some(origin) = fe.ava.hud.open.take() else { return };
    fe.ava.hud.shown.clear();
    env.nav_events.push(if origin == Origin::Pause { CLOSE_PAUSE } else { CLOSE }.into());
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
        "A_AvaHudReset" => {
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

pub fn build(fe: &FrontEnd, cx: &mut Ctx) -> Option<Value> {
    let h = &fe.ava.hud;
    h.open?;
    let o = Value::Object(cx.new_object());
    let p = h.placement();
    let name = h.labels.get(h.focus).cloned().unwrap_or_default();
    let mode = if h.editing { format!("{} · {} px", h.words.editing, h.step()) } else { String::new() };
    let pick = !h.editing && !h.asking;
    let edit = h.editing && !h.asking;
    let fields: [(&str, Value); 19] = [
        ("title", Value::str(&h.words.title)),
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
        ("bLeft", Value::Bool(h.left && !h.asking)),
        ("bRight", Value::Bool(!h.left && !h.asking)),
        ("bPick", Value::Bool(pick)),
        ("bEdit", Value::Bool(edit)),
        ("bMove", Value::Bool(pick || edit)),
        ("bAsk", Value::Bool(h.asking)),
    ];
    for (k, v) in fields {
        let _ = cx.set_member(&o, k, v);
    }
    let _ = cx.set_member(&o, "bGuide", Value::Bool(!h.asking && h.guide));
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
        let focused = h.boxes().iter().find(|b| b.0 == h.focus).map(|b| b.1);
        let left = focused.is_some_and(|r| r[0] + r[2] / 2.0 >= STAGE.0 / 2.0);
        let guide = !focused.is_some_and(|r| overlaps(r, GUIDE));
        if (left, guide) != (h.left, h.guide) {
            (h.left, h.guide) = (left, guide);
            fe.publish.push(DP.into());
        }
    } else {
        h.shown.clear();
    }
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
const GRID_CENTRE: [f32; 4] = [0.4, 0.8, 1.0, 0.35];
const BOX: [f32; 4] = [1.0, 1.0, 1.0, 0.55];
const FOCUS: [f32; 4] = [1.0, 0.62, 0.1, 1.0];
const PICKED: [f32; 4] = [1.0, 0.8, 0.12, 1.0];
const STAND_IN: [f32; 4] = [0.35, 0.85, 1.0, 0.16];
const TRACK: [f32; 4] = [1.0, 1.0, 1.0, 0.2];
const TEAL: [f32; 4] = [0.76, 0.99, 0.98, 1.0];
const MAJOR_EVERY: usize = 8;
const PANEL_X: [f32; 2] = [90.0, 690.0];
const PANEL_Y: f32 = 181.0;
const PANEL_W: f32 = 500.0;
const PANEL_H: f32 = 200.0;
// PORT(choice): the space the screen's button guide takes at the game's place for it (bottom left); while the part
// picked overlaps it the guide is hidden so that the part shows.
const GUIDE: [f32; 4] = [80.0, 628.0, 560.0, 44.0];
const SLIDER: [f32; 2] = [165.0, 215.0];
const ROWS_Y: f32 = 84.0;
const ROW_H: f32 = 34.0;

impl HudEditor {
    pub fn draws(&self) -> Vec<OverlayDraw> {
        let mut out = Vec::new();
        if self.open.is_none() || self.asking {
            return out;
        }
        let px = PANEL_X[usize::from(!self.left)];
        let panel = [px - 6.0, PANEL_Y - 5.0, PANEL_W + 12.0, PANEL_H + 12.0];
        let both = [panel, GUIDE];
        let holes: &[[f32; 4]] = if self.guide { &both } else { &both[..1] };
        let (cols, rows) = ((STAGE.0 / GRID) as usize, (STAGE.1 / GRID) as usize);
        let line = |k: usize, n: usize| {
            if k * 2 == n {
                GRID_CENTRE
            } else if k.is_multiple_of(MAJOR_EVERY) {
                GRID_MAJOR
            } else {
                GRID_LINE
            }
        };
        for k in 1..cols {
            rect(&mut out, [k as f32 * GRID, 0.0, 1.0, STAGE.1], holes, line(k, cols));
        }
        for k in 1..rows {
            rect(&mut out, [0.0, k as f32 * GRID, STAGE.0, 1.0], holes, line(k, rows));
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
            let label = if s.example { format!("{name} · {}", self.words.example) } else { name.to_string() };
            let ly = if r[1] > 18.0 { r[1] - 17.0 - t } else { r[1] + r[3] + 2.0 + t };
            text(&mut out, &label, r[0], ly, 14.0, colour, Align::Left, holes);
        }
        let p = self.placement();
        let c = if self.editing { PICKED } else { TEAL };
        let opacity = p.alpha();
        let size = f32::from(p.size.saturating_sub(SIZES.0)) / f32::from(SIZES.1 - SIZES.0);
        for (row, f) in [opacity, size].into_iter().enumerate() {
            let (x, w) = (px + SLIDER[0], SLIDER[1]);
            let y = PANEL_Y + ROWS_Y + ROW_H * row as f32 + 13.0;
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
