use super::port_settings::read_file;
use crate::avm1::Ctx;
use crate::draw::render::overlay::OverlayDraw;
use crate::game::fe::{ActionParam, FeEnv, FrontEnd};
use crate::game::hud::HudProvider;
use crate::game::hud::layout::{self, ELEMENTS, GRID, HudLayout, OPACITY_STEP, Placement, SIZE_STEP, STAGE, Shown};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Options,
    Pause,
}

#[derive(Debug, Default)]
pub struct HudEditor {
    pub saved: HudLayout,
    loaded: bool,
    pub open: Option<Origin>,
    pub draft: HudLayout,
    pub selected: usize,
    pub coarse: bool,
    pub sizing: bool,
    pub shown: Vec<Shown>,
    labels: Vec<String>,
    help: String,
    move_word: String,
    size_word: String,
    title: String,
}

impl HudEditor {
    pub fn live(&self) -> &HudLayout {
        if self.open.is_some() { &self.draft } else { &self.saved }
    }

    fn element(&self) -> &'static layout::Element {
        &ELEMENTS[self.selected.min(ELEMENTS.len() - 1)]
    }

    fn placement(&self) -> Placement {
        self.draft.get(self.element().id)
    }

    fn set(&mut self, p: Placement) {
        let id = self.element().id;
        self.draft.set(id, p);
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
    h.coarse = false;
    h.sizing = false;
    h.labels = ELEMENTS.iter().map(|e| env.loc.text(e.label)).collect();
    h.help = env.loc.text("TXT_AVA_HUD_HELP");
    h.move_word = env.loc.text("TXT_AVA_HUD_MOVE");
    h.size_word = env.loc.text("TXT_AVA_HUD_SIZE");
    h.title = env.loc.text("TXT_AVA_HUD_TITLE");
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
    let d = if param.number.is_finite() { param.number.signum() } else { 0.0 };
    let step = if fe.ava.hud.coarse { GRID * COARSE } else { GRID };
    let p = fe.ava.hud.placement();
    let changed = match action {
        "A_AvaHudSelect" if d != 0.0 => {
            let n = ELEMENTS.len() as i64;
            let k = (fe.ava.hud.selected as i64 + d as i64).rem_euclid(n);
            fe.ava.hud.selected = k as usize;
            true
        }
        "A_AvaHudMoveX" | "A_AvaHudMoveY" if d != 0.0 && fe.ava.hud.sizing => {
            let grow = if action == "A_AvaHudMoveX" { d > 0.0 } else { d < 0.0 };
            let size = if grow { p.size.saturating_add(SIZE_STEP) } else { p.size.saturating_sub(SIZE_STEP) };
            fe.ava.hud.set(Placement { size, ..p });
            fe.ava.hud.placement() != p
        }
        "A_AvaHudMode" => {
            fe.ava.hud.sizing = !fe.ava.hud.sizing;
            true
        }
        "A_AvaHudMoveX" if d != 0.0 => {
            fe.ava.hud.set(Placement { x: layout::snap(p.x) + d as f32 * step, ..p });
            fe.ava.hud.placement() != p
        }
        "A_AvaHudMoveY" if d != 0.0 => {
            fe.ava.hud.set(Placement { y: layout::snap(p.y) + d as f32 * step, ..p });
            fe.ava.hud.placement() != p
        }
        "A_AvaHudOpacity" if d != 0.0 => {
            let o = if d > 0.0 {
                p.opacity.saturating_add(OPACITY_STEP).min(100)
            } else {
                p.opacity.saturating_sub(OPACITY_STEP)
            };
            fe.ava.hud.set(Placement { opacity: o, ..p });
            o != p.opacity
        }
        "A_AvaHudStep" => {
            fe.ava.hud.coarse = !fe.ava.hud.coarse;
            true
        }
        "A_AvaHudReset" => {
            fe.ava.hud.set(Placement::default());
            !p.is_default()
        }
        "A_AvaHudResetAll" => {
            let was = !fe.ava.hud.draft.is_default();
            fe.ava.hud.draft = HudLayout::default();
            was
        }
        "A_AvaHudSave" => {
            save(fe);
            fe.play_sound(SOUND_SAVE);
            close(fe, env);
            return;
        }
        "A_AvaHudBack" => {
            fe.note("hud layout: left without saving");
            close(fe, env);
            return;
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
    let shown = layout::find(cx, hud.bound());
    let l = fe.ava.hud.live();
    for s in &shown {
        let p = l.get(ELEMENTS[s.element].id);
        if !p.is_default() {
            let (cx_, cy_) = s.rect.map_or((0.0, 0.0), |r| ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0));
            cx.player.hud_placements.insert(s.instance, [p.x, p.y, p.alpha(), p.scale(), cx_, cy_]);
        }
    }
    fe.ava.hud.shown = if editing { shown } else { Vec::new() };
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
const BOX: [f32; 4] = [1.0, 1.0, 1.0, 0.7];
const BOX_HIDDEN: [f32; 4] = [1.0, 1.0, 1.0, 0.3];
const PICKED: [f32; 4] = [1.0, 0.8, 0.1, 1.0];
const PANEL: [f32; 4] = [0.0, 0.0, 0.0, 0.72];
const TRACK: [f32; 4] = [1.0, 1.0, 1.0, 0.2];
const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const MAJOR_EVERY: usize = 8;
const ROW: f32 = 24.0;
const PANEL_W: f32 = 380.0;

impl HudEditor {
    pub fn draws(&self) -> Vec<OverlayDraw> {
        let mut out = Vec::new();
        if self.open.is_none() {
            return out;
        }
        let (cols, rows) = ((STAGE.0 / GRID) as usize, (STAGE.1 / GRID) as usize);
        for k in 1..cols {
            let c = if k * 2 == cols {
                GRID_CENTRE
            } else if k % MAJOR_EVERY == 0 {
                GRID_MAJOR
            } else {
                GRID_LINE
            };
            rect(&mut out, k as f32 * GRID, 0.0, 1.0, STAGE.1, c);
        }
        for k in 1..rows {
            let c = if k * 2 == rows {
                GRID_CENTRE
            } else if k % MAJOR_EVERY == 0 {
                GRID_MAJOR
            } else {
                GRID_LINE
            };
            rect(&mut out, 0.0, k as f32 * GRID, STAGE.0, 1.0, c);
        }
        let mut picked_rect = None;
        for s in &self.shown {
            let Some(r) = s.rect else { continue };
            let p = self.draft.get(ELEMENTS[s.element].id);
            let (w, h) = ((r.x1 - r.x0) * p.scale(), (r.y1 - r.y0) * p.scale());
            let (mx, my) = ((r.x0 + r.x1) / 2.0 + p.x, (r.y0 + r.y1) / 2.0 + p.y);
            let r = [mx - w / 2.0, my - h / 2.0, w.max(4.0), h.max(4.0)];
            let picked = s.element == self.selected;
            let colour = if picked {
                PICKED
            } else if s.visible {
                BOX
            } else {
                BOX_HIDDEN
            };
            frame(&mut out, r, if picked { 2.0 } else { 1.0 }, colour);
            let label = self.labels.get(s.element).map_or(ELEMENTS[s.element].id, String::as_str);
            let ly = if r[1] > 18.0 { r[1] - 17.0 } else { r[1] + r[3] + 2.0 };
            text(&mut out, label, r[0], ly, 14.0, colour, Align::Left);
            if picked {
                picked_rect = Some(r);
            }
        }
        let h = ROW * (ELEMENTS.len() as f32 + 4.0);
        let x = match picked_rect {
            Some(r) if r[0] + r[2] / 2.0 < STAGE.0 / 2.0 => STAGE.0 - PANEL_W - 140.0,
            _ => 140.0,
        };
        let y = (STAGE.1 - h) / 2.0;
        rect(&mut out, x, y, PANEL_W, h, PANEL);
        text(&mut out, &self.title, x + 12.0, y + 6.0, 20.0, WHITE, Align::Left);
        let step = if self.coarse { GRID * COARSE } else { GRID };
        let mode = if self.sizing { self.size_word.clone() } else { format!("{} · {step} px", self.move_word) };
        text(&mut out, &mode, x + PANEL_W - 12.0, y + 9.0, 14.0, PICKED, Align::Right);
        for (k, e) in ELEMENTS.iter().enumerate() {
            let ry = y + ROW * (k as f32 + 1.5);
            let p = self.draft.get(e.id);
            let picked = k == self.selected;
            if picked {
                rect(&mut out, x + 4.0, ry - 2.0, PANEL_W - 8.0, ROW, [1.0, 0.8, 0.1, 0.22]);
            }
            let c = if picked { PICKED } else { WHITE };
            let label = self.labels.get(k).map_or(e.id, String::as_str);
            text(&mut out, label, x + 12.0, ry, 15.0, c, Align::Left);
            let (bx, bw) = (x + 170.0, 150.0);
            rect(&mut out, bx, ry + 8.0, bw, 4.0, TRACK);
            rect(&mut out, bx, ry + 8.0, bw * p.alpha(), 4.0, c);
            rect(&mut out, bx + bw * p.alpha() - 3.0, ry + 4.0, 6.0, 12.0, c);
            text(&mut out, &format!("{}%", p.opacity), x + PANEL_W - 12.0, ry, 15.0, c, Align::Right);
            if p.size != 100 {
                text(&mut out, &format!("×{:.2}", p.scale()), x + 166.0, ry, 13.0, c, Align::Right);
            }
        }
        for (k, line) in self.help.lines().enumerate() {
            text(&mut out, line, x + 12.0, y + h - ROW * 1.9 + k as f32 * 17.0, 13.0, WHITE, Align::Left);
        }
        out
    }
}

impl crate::game::GameUi {
    pub fn hud_editor_draws(&self) -> Vec<OverlayDraw> {
        self.fe.as_ref().map_or_else(Vec::new, |f| f.ava.hud.draws())
    }
}
