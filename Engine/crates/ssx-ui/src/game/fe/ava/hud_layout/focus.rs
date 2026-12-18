use super::HudEditor;
use crate::game::hud::layout::{ELEMENTS, STAGE};
use crate::geom::RectF;

pub(super) type Box4 = [f32; 4];

pub(super) fn box4(r: &RectF) -> Box4 {
    [r.x0, r.y0, (r.x1 - r.x0).max(4.0), (r.y1 - r.y0).max(4.0)]
}

const FRAME_EDGE: f32 = 40.0;

impl HudEditor {
    pub(super) fn boxes(&self) -> Vec<(usize, Box4)> {
        self.parts.iter().map(|p| (p.element, box4(&p.drawn))).collect()
    }

    // PORT(choice): the layout screen's D-pad goes to the nearest part's box in that direction, measured from the
    // picked box's edge (boxes level with it first), and round to the far side when none is left that way; the
    // frame, a box over the whole screen, is reached with the bumpers or the pointer only. The console has no layout
    // screen.
    pub(super) fn step_focus(&mut self, dx: f32, dy: f32) -> bool {
        let boxes = self.boxes();
        let Some(&(_, here)) = boxes.iter().find(|b| b.0 == self.focus) else {
            return self.cycle(1.0);
        };
        let frame = ELEMENTS.iter().position(|e| e.id == "frame");
        let span = |r: &Box4, x: bool| if x { [r[0], r[0] + r[2]] } else { [r[1], r[1] + r[3]] };
        let horizontal = dx != 0.0;
        let way = if horizontal { dx } else { dy };
        let [h0, h1] = span(&here, horizontal);
        let [p0, p1] = span(&here, !horizontal);
        let mid = |r: &Box4, x: bool| {
            let [a, b] = span(r, x);
            (a + b) / 2.0
        };
        let scored = |wrap: bool| {
            boxes
                .iter()
                .filter(|b| b.0 != self.focus && Some(b.0) != frame)
                .filter_map(|&(k, r)| {
                    let ahead = (mid(&r, horizontal) - mid(&here, horizontal)) * way;
                    let [b0, b1] = span(&r, horizontal);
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

    // PORT(choice): the bumpers (while no part is picked) step through every part's box in reading order (by its top
    // in rows of 40 pixels, then its left), round from the last to the first. The console has no layout screen.
    pub(super) fn cycle(&mut self, d: f32) -> bool {
        let mut order = self.boxes();
        if order.is_empty() {
            return false;
        }
        order.sort_by(|a, b| {
            let row = |r: &Box4| (r[1] / 40.0).floor();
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

    // PORT(choice): the pointer takes the smallest box under it; the frame's box spans the screen, so the pointer
    // takes it only near its edge (where its corners draw). The console has no pointer.
    pub(super) fn part_at(&self, [x, y]: [f32; 2]) -> Option<usize> {
        self.boxes()
            .into_iter()
            .filter(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3])
            .filter(|(k, r)| {
                ELEMENTS[*k].id != "frame" || {
                    let edge = (x - r[0]).min(r[0] + r[2] - x).min(y - r[1]).min(r[1] + r[3] - y);
                    edge < FRAME_EDGE
                }
            })
            .min_by(|a, b| (a.1[2] * a.1[3]).total_cmp(&(b.1[2] * b.1[3])))
            .map(|b| b.0)
    }
}

fn cover(a: Box4, b: Box4) -> f32 {
    let w = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
    let h = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
    w.max(0.0) * h.max(0.0)
}

fn gap(a: Box4, b: Box4) -> f32 {
    let dx = (a[0] - (b[0] + b[2])).max(b[0] - (a[0] + a[2])).max(0.0);
    let dy = (a[1] - (b[1] + b[3])).max(b[1] - (a[1] + a[3])).max(0.0);
    dx.hypot(dy)
}

pub(super) const PANEL: (f32, f32) = (600.0, 200.0);
const SPOT_MARGIN: f32 = 12.0;
const SPOT_REACH: f32 = 140.0;
const SPOT_COVER_COST: f32 = 0.002;
const SPOT_EDGE: f32 = 12.0;

// PORT(choice): the editing window sits beside the picked part (below it, above it, or to a side, on screen), and stays
// put while the part (with a margin) stays clear of it and within reach of it; when the part being moved comes under it
// or goes too far, it goes to the place beside the part that covers the part least, then is nearest to it, then covers
// the other parts least, so it keeps close without following every step. The console's HUD has no layout screen.
pub(super) fn spot(now: [f32; 2], part: Box4, others: &[Box4], visible: RectF) -> [f32; 2] {
    let (pw, ph) = PANEL;
    let near = [part[0] - SPOT_MARGIN, part[1] - SPOT_MARGIN, part[2] + 2.0 * SPOT_MARGIN, part[3] + 2.0 * SPOT_MARGIN];
    let window = |p: [f32; 2]| [p[0], p[1], pw, ph];
    let (x_lo, x_hi) = (visible.x0 + SPOT_EDGE, (visible.x1 - SPOT_EDGE - pw).max(visible.x0 + SPOT_EDGE));
    let (y_lo, y_hi) = (SPOT_EDGE, STAGE.1 - SPOT_EDGE - ph);
    let on_screen = |[x, y]: [f32; 2]| [x.clamp(x_lo, x_hi), y.clamp(y_lo, y_hi)];
    if on_screen(now) == now && cover(near, window(now)) <= 0.0 && gap(window(now), part) <= SPOT_REACH {
        return now;
    }
    let [x, y, w, h] = part;
    let g = SPOT_MARGIN + 4.0;
    let (mid_x, mid_y) = (x + w / 2.0 - pw / 2.0, y + h / 2.0 - ph / 2.0);
    let (below, above) = (y + h + g, y - g - ph);
    let (right, left) = (x + w + g, x - g - pw);
    let places = [
        [mid_x, below],
        [mid_x, above],
        [x, below],
        [x, above],
        [x + w - pw, below],
        [x + w - pw, above],
        [right, mid_y],
        [left, mid_y],
        [right, y],
        [left, y],
        [right, y + h - ph],
        [left, y + h - ph],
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
