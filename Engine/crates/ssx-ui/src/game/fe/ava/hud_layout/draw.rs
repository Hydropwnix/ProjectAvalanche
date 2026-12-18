use super::HudEditor;
use super::focus::{Box4, PANEL, box4};
use crate::draw::render::overlay::OverlayDraw;
use crate::game::hud::layout::{ELEMENTS, GRID, SIZES, STAGE};
use crate::text::Align;

pub(super) const SPOT_START: [f32; 2] = [590.0, 181.0];
const GUIDE_BAR: Box4 = [115.0, 662.0, 1050.0, 48.0];
pub(super) const SLIDER: [f32; 2] = [165.0, 315.0];
pub(super) const ROWS_Y: f32 = 46.0;
pub(super) const ROW_H: f32 = 34.0;

const GRID_LINE: [f32; 4] = [1.0, 1.0, 1.0, 0.07];
const GRID_MAJOR: [f32; 4] = [1.0, 1.0, 1.0, 0.16];
const GRID_CENTRE: [f32; 4] = [0.4, 0.8, 1.0, 0.45];
const CENTRE_W: f32 = 3.0;
const MAJOR_EVERY: i32 = 8;
const BOX: [f32; 4] = [1.0, 1.0, 1.0, 0.55];
const FOCUS: [f32; 4] = [1.0, 0.62, 0.1, 1.0];
const PICKED: [f32; 4] = [1.0, 0.8, 0.12, 1.0];
const TRACK: [f32; 4] = [1.0, 1.0, 1.0, 0.2];
const LABEL_SIZE: f32 = 14.0;

fn overlaps(a: Box4, b: Box4) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

fn rect(out: &mut Vec<OverlayDraw>, r: Box4, holes: &[Box4], color: [f32; 4]) {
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

fn frame(out: &mut Vec<OverlayDraw>, r: Box4, t: f32, holes: &[Box4], color: [f32; 4]) {
    let [x, y, w, h] = r;
    rect(out, [x - t, y - t, w + 2.0 * t, t], holes, color);
    rect(out, [x - t, y + h, w + 2.0 * t, t], holes, color);
    rect(out, [x - t, y, t, h], holes, color);
    rect(out, [x + w, y, t, h], holes, color);
}

fn label(out: &mut Vec<OverlayDraw>, s: &str, r: Box4, t: f32, holes: &[Box4], color: [f32; 4]) {
    let y = if r[1] > 18.0 { r[1] - 17.0 - t } else { r[1] + r[3] + 2.0 + t };
    let w = s.chars().count() as f32 * LABEL_SIZE * 0.5;
    if holes.iter().any(|&h| overlaps([r[0], y, w, LABEL_SIZE * 1.2], h)) {
        return;
    }
    let text = s.to_string();
    out.push(OverlayDraw::Text {
        text,
        x: r[0],
        y,
        size: LABEL_SIZE,
        color,
        align: Align::Left,
        shadow: true,
        clip: None,
    });
}

impl HudEditor {
    // PORT(choice): the HUD layout screen draws a grid of the editor's step over the stage the window shows (every
    // eighth line brighter, the middle lines blue), each part's box with its name (the picked part's in orange, the
    // one being edited thicker and lit), and the edited part's opacity and size as sliders in its window; the console's
    // HUD has no layout screen.
    pub fn draws(&self) -> Vec<OverlayDraw> {
        let mut out = Vec::new();
        if !self.open || self.asking {
            return out;
        }
        let [px, py] = self.spot;
        let panel = [[px - 6.0, py - 5.0, PANEL.0 + 12.0, PANEL.1 + 12.0]];
        let bar = [GUIDE_BAR];
        let holes: &[Box4] = if self.editing { &panel } else { &bar };
        let line = |k: i32, n: i32| {
            if k * 2 == n {
                GRID_CENTRE
            } else if k.rem_euclid(MAJOR_EVERY) == 0 {
                GRID_MAJOR
            } else {
                GRID_LINE
            }
        };
        let (left, right) = (self.visible.x0, self.visible.x1);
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
        let mut parts: Vec<(usize, Box4)> = self.parts.iter().map(|p| (p.element, box4(&p.drawn))).collect();
        parts.sort_by_key(|b| b.0 == self.focus);
        for (k, r) in parts {
            let (colour, t) = match (k == self.focus, self.editing) {
                (true, true) => (PICKED, 3.0),
                (true, false) => (FOCUS, 2.0),
                _ => (BOX, 1.0),
            };
            if k == self.focus && self.editing {
                rect(&mut out, r, holes, [PICKED[0], PICKED[1], PICKED[2], 0.08]);
            }
            frame(&mut out, r, t, holes, colour);
            let name = self.words.labels.get(k).map_or(ELEMENTS[k].id, String::as_str);
            label(&mut out, name, r, t, holes, colour);
        }
        if !self.editing {
            return out;
        }
        let p = self.placement();
        let size = f32::from(p.size.saturating_sub(SIZES.0)) / f32::from(SIZES.1 - SIZES.0);
        for (row, f) in [p.alpha(), size].into_iter().enumerate() {
            let (x, w) = (px + SLIDER[0], SLIDER[1]);
            let y = py + ROWS_Y + ROW_H * row as f32 + 13.0;
            out.push(OverlayDraw::Rect { x, y, w, h: 4.0, color: TRACK });
            out.push(OverlayDraw::Rect { x, y, w: w * f, h: 4.0, color: PICKED });
            out.push(OverlayDraw::Rect { x: x + w * f - 3.0, y: y - 5.0, w: 6.0, h: 14.0, color: PICKED });
        }
        out
    }
}

impl crate::game::GameUi {
    pub fn hud_editor_draws(&self) -> Vec<OverlayDraw> {
        self.fe.as_ref().map_or_else(Vec::new, |f| f.ava.hud.draws())
    }
}
