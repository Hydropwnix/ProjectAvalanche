use super::port_settings::read_file;
use crate::avm1::Ctx;
use crate::display::{HudPlaced, InstanceId};
use crate::draw::render::overlay::OverlayDraw;
use crate::game::fe::{ActionParam, FeEnv, FrontEnd};
use crate::game::hud::HudProvider;
use crate::game::hud::layout::{self, ELEMENTS, GRID, HudLayout, OPACITY_STEP, Placement, SIZE_STEP, STAGE, Shown};
use crate::geom::RectF;
use crate::text::Align;

pub const PROVIDER: &str = "avahudlayout";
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
    help_pick: String,
    help_edit: String,
    editing: String,
    opacity: String,
    size: String,
    example: String,
    ask: String,
    ask_keys: String,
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
        help_pick: env.loc.text("TXT_AVA_HUD_HELP_PICK"),
        help_edit: env.loc.text("TXT_AVA_HUD_HELP_EDIT"),
        editing: env.loc.text("TXT_AVA_HUD_EDITING"),
        opacity: env.loc.text("TXT_AVA_HUD_OPACITY"),
        size: env.loc.text("TXT_AVA_HUD_SIZE"),
        example: env.loc.text("TXT_AVA_HUD_EXAMPLE"),
        ask: env.loc.text("TXT_AVA_HUD_ASK"),
        ask_keys: env.loc.text("TXT_AVA_HUD_ASK_KEYS"),
    };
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
            "A_AvaHudBack" => fe.ava.hud.asking = false,
            _ => {}
        }
        return;
    }
    let h = &mut fe.ava.hud;
    let step = if h.coarse { GRID * COARSE } else { GRID };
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
        "A_AvaHudMoveX" if d != 0.0 => {
            h.set(Placement { x: layout::snap(p.x) + d * step, ..p });
            h.placement() != p
        }
        "A_AvaHudMoveY" if d != 0.0 => {
            h.set(Placement { y: layout::snap(p.y) + d * step, ..p });
            h.placement() != p
        }
        "A_AvaHudOpacity" if d != 0.0 => {
            let opacity = if d > 0.0 {
                p.opacity.saturating_add(OPACITY_STEP).min(100)
            } else {
                p.opacity.saturating_sub(OPACITY_STEP)
            };
            h.set(Placement { opacity, ..p });
            h.placement().opacity != p.opacity
        }
        "A_AvaHudSize" if d != 0.0 => {
            let size = if d > 0.0 { p.size.saturating_add(SIZE_STEP) } else { p.size.saturating_sub(SIZE_STEP) };
            h.set(Placement { size, ..p });
            h.placement().size != p.size
        }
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
    if !editing {
        h.shown.clear();
    }
}

fn rect(out: &mut Vec<OverlayDraw>, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
    out.push(OverlayDraw::Rect { x, y, w, h, color });
}

fn frame(out: &mut Vec<OverlayDraw>, r: [f32; 4], t: f32, color: [f32; 4]) {
    let [x, y, w, h] = r;
    rect(out, x - t, y - t, w + 2.0 * t, t, color);
    rect(out, x - t, y + h, w + 2.0 * t, t, color);
    rect(out, x - t, y, t, h, color);
    rect(out, x + w, y, t, h, color);
}

fn text(out: &mut Vec<OverlayDraw>, s: &str, x: f32, y: f32, size: f32, color: [f32; 4], align: Align) {
    out.push(OverlayDraw::Text { text: s.to_string(), x, y, size, color, align, shadow: true, clip: None });
}

const GRID_LINE: [f32; 4] = [1.0, 1.0, 1.0, 0.07];
const GRID_MAJOR: [f32; 4] = [1.0, 1.0, 1.0, 0.16];
const GRID_CENTRE: [f32; 4] = [0.4, 0.8, 1.0, 0.35];
const BOX: [f32; 4] = [1.0, 1.0, 1.0, 0.55];
const FOCUS: [f32; 4] = [0.35, 0.85, 1.0, 1.0];
const PICKED: [f32; 4] = [1.0, 0.8, 0.1, 1.0];
const PANEL: [f32; 4] = [0.0, 0.0, 0.0, 0.72];
const DIM: [f32; 4] = [0.0, 0.0, 0.0, 0.55];
const TRACK: [f32; 4] = [1.0, 1.0, 1.0, 0.2];
const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const MAJOR_EVERY: usize = 8;
const ROW: f32 = 26.0;
const PANEL_W: f32 = 360.0;

impl HudEditor {
    pub fn draws(&self) -> Vec<OverlayDraw> {
        let mut out = Vec::new();
        if self.open.is_none() {
            return out;
        }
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
            rect(&mut out, k as f32 * GRID, 0.0, 1.0, STAGE.1, line(k, cols));
        }
        for k in 1..rows {
            rect(&mut out, 0.0, k as f32 * GRID, STAGE.0, 1.0, line(k, rows));
        }
        let mut focus_box = None;
        let mut boxes = self.boxes();
        boxes.sort_by_key(|b| b.0 == self.focus);
        for (k, r, s) in boxes {
            let focused = k == self.focus;
            if s.stand_in {
                let p = self.draft.get(ELEMENTS[k].id);
                rect(&mut out, r[0], r[1], r[2], r[3], [0.35, 0.85, 1.0, 0.16 * p.alpha()]);
                let name = self.labels.get(k).map_or(ELEMENTS[k].id, String::as_str);
                let size = (15.0 * p.scale()).clamp(10.0, 28.0);
                text(
                    &mut out,
                    name,
                    r[0] + r[2] / 2.0,
                    r[1] + r[3] / 2.0 - size * 0.6,
                    size,
                    [1.0, 1.0, 1.0, p.alpha()],
                    Align::Center,
                );
            }
            let (colour, t) = match (focused, self.editing) {
                (true, true) => (PICKED, 3.0),
                (true, false) => (FOCUS, 2.0),
                _ => (BOX, 1.0),
            };
            frame(&mut out, r, t, colour);
            let mut label = self.labels.get(k).cloned().unwrap_or_else(|| ELEMENTS[k].id.to_string());
            if s.example {
                label = format!("{label} · {}", self.words.example);
            }
            let ly = if r[1] > 18.0 { r[1] - 17.0 - t } else { r[1] + r[3] + 2.0 + t };
            text(&mut out, &label, r[0], ly, 14.0, colour, Align::Left);
            if focused {
                focus_box = Some(r);
            }
        }
        let p = self.placement();
        let lines = if self.editing { &self.words.help_edit } else { &self.words.help_pick };
        let h = ROW * 4.6 + 17.0 * lines.lines().count() as f32;
        let x = match focus_box {
            Some(r) if r[0] + r[2] / 2.0 < STAGE.0 / 2.0 => STAGE.0 - PANEL_W - 120.0,
            _ => 120.0,
        };
        let y = (STAGE.1 - h) / 2.0;
        rect(&mut out, x, y, PANEL_W, h, PANEL);
        text(&mut out, &self.words.title, x + 12.0, y + 6.0, 20.0, WHITE, Align::Left);
        if self.editing {
            let step = if self.coarse { GRID * COARSE } else { GRID };
            text(
                &mut out,
                &format!("{} · {step} px", self.words.editing),
                x + PANEL_W - 12.0,
                y + 9.0,
                14.0,
                PICKED,
                Align::Right,
            );
        }
        let c = if self.editing { PICKED } else { FOCUS };
        let name = self.labels.get(self.focus).map_or(self.element().id, String::as_str);
        text(&mut out, name, x + 12.0, y + ROW * 1.2, 17.0, c, Align::Left);
        let ry = y + ROW * 2.2;
        text(&mut out, &self.words.opacity, x + 12.0, ry, 15.0, WHITE, Align::Left);
        let (bx, bw) = (x + 120.0, 160.0);
        rect(&mut out, bx, ry + 8.0, bw, 4.0, TRACK);
        rect(&mut out, bx, ry + 8.0, bw * p.alpha(), 4.0, c);
        rect(&mut out, bx + bw * p.alpha() - 3.0, ry + 4.0, 6.0, 12.0, c);
        text(&mut out, &format!("{}%", p.opacity), x + PANEL_W - 12.0, ry, 15.0, WHITE, Align::Right);
        let ry = y + ROW * 3.2;
        text(&mut out, &self.words.size, x + 12.0, ry, 15.0, WHITE, Align::Left);
        text(&mut out, &format!("{}%", p.size), x + 120.0, ry, 15.0, WHITE, Align::Left);
        let at = format!("{:+} , {:+}", p.x.round() as i32, p.y.round() as i32);
        text(&mut out, &at, x + PANEL_W - 12.0, ry, 15.0, WHITE, Align::Right);
        for (k, l) in lines.lines().enumerate() {
            text(&mut out, l, x + 12.0, y + ROW * 4.3 + k as f32 * 17.0, 13.0, WHITE, Align::Left);
        }
        if self.asking {
            rect(&mut out, 0.0, 0.0, STAGE.0, STAGE.1, DIM);
            let (w, h) = (560.0, 120.0);
            let (x, y) = ((STAGE.0 - w) / 2.0, (STAGE.1 - h) / 2.0);
            rect(&mut out, x, y, w, h, [0.0, 0.0, 0.0, 0.85]);
            frame(&mut out, [x, y, w, h], 2.0, FOCUS);
            text(&mut out, &self.words.ask, STAGE.0 / 2.0, y + 22.0, 24.0, WHITE, Align::Center);
            text(&mut out, &self.words.ask_keys, STAGE.0 / 2.0, y + 72.0, 16.0, FOCUS, Align::Center);
        }
        out
    }
}

impl crate::game::GameUi {
    pub fn hud_editor_draws(&self) -> Vec<OverlayDraw> {
        self.fe.as_ref().map_or_else(Vec::new, |f| f.ava.hud.draws())
    }
}
