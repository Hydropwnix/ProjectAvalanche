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
    backdrop: bool,
    menu_hidden: bool,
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
        editing: env.loc.text("TXT_AVA_HUD_EDITING"),
        opacity: env.loc.text("TXT_AVA_HUD_OPACITY"),
        size: env.loc.text("TXT_AVA_HUD_SIZE"),
        position: env.loc.text("TXT_AVA_HUD_POSITION"),
        ask: env.loc.text("TXT_AVA_HUD_ASK"),
        ask_save: env.loc.text("TXT_AVA_HUD_ASK_SAVE"),
        ask_discard: env.loc.text("TXT_AVA_HUD_ASK_DISCARD"),
        ask_keep: env.loc.text("TXT_AVA_HUD_ASK_KEEP"),
    };
    h.spot = [PANEL_X[1], PANEL_Y[0]];
    h.backdrop = false;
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

pub fn build(fe: &FrontEnd, cx: &mut Ctx) -> Option<Value> {
    let h = &fe.ava.hud;
    h.open?;
    let o = Value::Object(cx.new_object());
    let p = h.placement();
    let name = h.labels.get(h.focus).cloned().unwrap_or_default();
    let mode = if h.editing { format!("{} · {} px", h.words.editing, h.step()) } else { String::new() };
    let fields: [(&str, Value); 13] = [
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
    let Some(fe) = fe else { return };
    load_once(fe);
    let editing = fe.ava.hud.open.is_some();
    if !editing && std::mem::take(&mut fe.ava.hud.menu_hidden) {
        show_menu(cx, true);
    }
    if !editing && fe.ava.hud.saved.is_default() {
        return;
    }
    let shown = layout::find(cx, hud.bound(), editing);
    let h = &mut fe.ava.hud;
    let mut under = Vec::new();
    if editing {
        h.freeze(&shown);
        h.shown = shown.clone();
        let focused = h.boxes().iter().find(|b| b.0 == h.focus).map(|b| b.1);
        h.spot = focused.map_or(h.spot, spot);
        if h.editing && !h.asking {
            let window = [h.spot[0], h.spot[1], PANEL_W, PANEL_H];
            under = h.boxes().iter().filter(|b| b.0 != h.focus && covered(b.1, window)).map(|b| b.0).collect();
        }
    }
    let l = h.live();
    for s in &shown {
        let p = l.get(ELEMENTS[s.element].id);
        let hidden = under.contains(&s.element);
        if p.is_default() && !s.example && !hidden {
            continue;
        }
        let pivot = p.pivot.or_else(|| h.anchor(s.element)).or_else(|| s.rect.as_ref().map(centre)).unwrap_or_default();
        let example = s.example && !s.stand_in;
        let alpha = if hidden { 0.0 } else { p.alpha() };
        let placed = HudPlaced { offset: [p.x, p.y], alpha, scale: p.scale(), pivot, example };
        if let Some(instance) = s.instance {
            cx.player.hud_placements.insert(instance, placed);
        }
    }
    if editing {
        h.extra = cx.player.hud_extra as f32;
        put_panel(cx, if h.editing && !h.asking { h.spot } else { [PANEL_AWAY, PANEL_Y[0]] });
        if h.open == Some(Origin::Options) {
            if !std::mem::replace(&mut h.menu_hidden, true) {
                show_menu(cx, false);
            }
            backdrop(fe, cx);
        }
    } else {
        h.shown.clear();
    }
}

const VIEWS: [&str; 2] = ["ava_hudlayout", "ava_hudlayout_pause"];
const BACKDROP_VIEW: &str = "ava_hudlayout_backdrop";
const BACKDROP_FILE: &str = "hud_backdrop.png";
const BACKDROP_PATH: &str = "ava/hud_backdrop.png";

// PORT(choice): the layout screen's window sits on the side of the screen away from the part being edited, so that the
// part shows, and off the screen while no part is being edited (kept shown, so that its button guide lays itself out);
// the port's views place their clips where the view's file puts them.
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

const MENU_LAYERS: [&str; 2] = ["ssx_screen", "ssx_dock"];

// PORT(choice): while the layout screen from the options is up the menu's own layers (the screens and the profile's
// dock) are hidden, so that the picture of a ride and the HUD over it stand in front of the menu; the console's HUD
// has no layout screen.
fn show_menu(cx: &mut Ctx, shown: bool) {
    let mut level: Vec<InstanceId> = cx.player.levels.values().copied().collect();
    for _ in 0..6 {
        let found: Vec<InstanceId> = level
            .iter()
            .copied()
            .filter(|&id| cx.player.get(id).is_some_and(|i| MENU_LAYERS.contains(&i.name.as_str())))
            .collect();
        if !found.is_empty() {
            for id in found {
                if let Some(i) = cx.player.get_mut(id) {
                    i.visible = shown;
                }
            }
            return;
        }
        level = level.iter().flat_map(|&id| cx.player.children(id)).map(|(_, c)| c).collect();
    }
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

// PORT(choice): the editing window goes on the side away from the picked part, at the top, or at the bottom when it
// would cover the part there (the least covering place when every place does); the console's HUD has no layout screen.
fn spot(part: [f32; 4]) -> [f32; 2] {
    let side = usize::from(part[0] + part[2] / 2.0 < STAGE.0 / 2.0);
    let places = [[side, 0], [1 - side, 0], [side, 1], [1 - side, 1]].map(|[x, y]| [PANEL_X[x], PANEL_Y[y]]);
    let cover = |p: &[f32; 2]| {
        let w = (part[0] + part[2]).min(p[0] + PANEL_W) - part[0].max(p[0]);
        let h = (part[1] + part[3]).min(p[1] + PANEL_H) - part[1].max(p[1]);
        w.max(0.0) * h.max(0.0)
    };
    places.into_iter().min_by(|a, b| cover(a).total_cmp(&cover(b))).unwrap_or(places[0])
}

fn read_backdrop(path: &std::path::Path) -> anyhow::Result<crate::assets::image::ImageData> {
    use ssx_content::texture::{Limits, decode_picture};
    let bytes = std::fs::read(path)?;
    let mut level = decode_picture(BACKDROP_FILE, &bytes, &Limits::default()).map_err(|e| anyhow::anyhow!("{e}"))?;
    let rgba = level.images.pop().unwrap_or_default();
    Ok(crate::assets::image::ImageData {
        width: level.width,
        height: level.height,
        rgba,
        source: BACKDROP_PATH.to_string(),
    })
}

// PORT(choice): the picture behind the layout screen from the options covers the window (its extra width included),
// centred; the console's HUD has no layout screen.
fn backdrop(fe: &mut FrontEnd, cx: &mut Ctx) {
    let Some((_, shot)) = find_in_view(cx, &[BACKDROP_VIEW], &["mcShot"]).first().copied() else { return };
    let extra = cx.player.hud_extra as f32;
    let drawn = crate::display::hit::drawn_bounds(cx.player, cx.lib, shot);
    let (w, h) = (drawn.width() / 20.0, drawn.height() / 20.0);
    if w > 1.0 && h > 1.0 {
        let k = ((STAGE.0 + 2.0 * extra) / w).max(STAGE.1 / h);
        if let Some(i) = cx.player.get_mut(shot) {
            i.matrix.a = k;
            i.matrix.d = k;
            i.matrix.tx = (STAGE.0 / 2.0 - (drawn.x0 / 20.0 + w / 2.0) * k) * 20.0;
            i.matrix.ty = (STAGE.1 / 2.0 - (drawn.y0 / 20.0 + h / 2.0) * k) * 20.0;
        }
    }
    if std::mem::replace(&mut fe.ava.hud.backdrop, true) {
        return;
    }
    let Some(file) = fe.ava.options.file.as_ref().and_then(|f| f.parent()).map(|d| d.join(BACKDROP_FILE)) else {
        return;
    };
    if !file.exists() {
        return;
    }
    let image = match read_backdrop(&file) {
        Ok(i) => i,
        Err(e) => {
            fe.note(format!("hud layout: ERROR {}: {e:#}", file.display()));
            return;
        }
    };
    if let Err(e) = cx.lib.add_image_movie(BACKDROP_PATH, image) {
        fe.note(format!("hud layout: {BACKDROP_PATH} kept from before ({e:#})"));
    }
    crate::game::clip::Clip::of(shot).invoke(cx, "LoadImage", &[Value::str(BACKDROP_PATH)]);
}

// PORT(choice): while a part is being edited, the parts the editing window covers by a third or more of their area are
// hidden (the game draws texts over every shape, so another part's text would show through the window); the console's
// HUD has no layout screen.
fn covered(part: [f32; 4], window: [f32; 4]) -> bool {
    let w = (part[0] + part[2]).min(window[0] + window[2]) - part[0].max(window[0]);
    let h = (part[1] + part[3]).min(window[1] + window[3]) - part[1].max(window[1]);
    w > 0.0 && h > 0.0 && w * h >= part[2] * part[3] / 3.0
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
const MAJOR_EVERY: i32 = 8;
const PANEL_X: [f32; 2] = [90.0, 590.0];
const PANEL_AWAY: f32 = -8000.0;
const GUIDE: (f32, f32) = (12.0, 158.0);
const PANEL_Y: [f32; 2] = [181.0, 470.0];
const PANEL_W: f32 = 600.0;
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
        let holes: &[[f32; 4]] = if self.editing { &panel } else { &[] };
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
            out.push(OverlayDraw::Rect { x: k as f32 * GRID, y: 0.0, w: 1.0, h: STAGE.1, color: line(k, cols) });
        }
        for k in 1..rows {
            out.push(OverlayDraw::Rect { x: left, y: k as f32 * GRID, w: right - left, h: 1.0, color: line(k, rows) });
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
