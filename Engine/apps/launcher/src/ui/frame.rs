use eframe::egui::{self, Pos2, Rect, pos2, vec2};

use super::style;

// PORT(choice): the window's bands of the approved mockup, styles.css: `.titlebar` 32 px, `.topbar` 56 px from 32,
// `.page` from 88 px to 28 px above the bottom, `.footer` 28 px; the page's left margin 56 px (`.topbar` padding, `.hero`,
// `.news`, `.playblock`), the top bar's right padding 40 px. The console had no launcher.
pub const TITLEBAR_H: f32 = 32.0;
pub const TOPBAR_H: f32 = 56.0;
pub const PAGE_TOP: f32 = 88.0;
pub const FOOTER_H: f32 = 28.0;
pub const MARGIN_L: f32 = 56.0;
pub const MARGIN_R: f32 = 40.0;

// PORT(choice): the window's frame of the approved mockup, styles.css `.win`: a 1 px border #3a4148 around the content,
// which the reference measures inside (a 1280 × 800 window lays out 1278 × 798, as the mockup's); none while maximized
// or fullscreen, where the screen's edges are the window's. The console had no launcher.
pub const BORDER: f32 = 1.0;

// PORT(choice): the smallest window's rules (styles.css `.small`, the mockup's 960 × 600) apply when the inner window is
// less than the default window's 798 px high (1280 × 800 with its frame): below it the news and the play block no longer
// fit one above the other (the reference's update-failed notice leaves 1 px at 798). The console had no launcher.
pub const SMALL_BELOW_H: f32 = 798.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub xs: [f32; 4],
    pub ys: [f32; 2],
    pub gx: Vec<f32>,
    pub gy: Vec<f32>,
    pub base: f32,
}

impl Grid {
    pub fn crosses(&self) -> Vec<(f32, f32, eframe::egui::Color32)> {
        let mut out = Vec::new();
        for y in self.ys {
            out.extend(self.xs.iter().map(|x| (*x, y, style::CROSS)));
        }
        for y in self.ys.iter().chain(self.gy.iter()) {
            out.extend(self.gx.iter().map(|x| (*x, *y, style::CROSS_GRID)));
        }
        for y in &self.gy {
            out.extend([self.xs[1], self.xs[2]].map(|x| (x, *y, style::CROSS_GRID)));
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub window: Rect,
    pub inner: Rect,
    pub border: bool,
    pub ppp: f32,
    pub small: bool,
}

impl Frame {
    pub fn of(ctx: &egui::Context) -> Self {
        let (maximized, fullscreen) =
            ctx.input(|i| (i.viewport().maximized.unwrap_or(false), i.viewport().fullscreen.unwrap_or(false)));
        Self::new(ctx.content_rect(), ctx.pixels_per_point(), maximized || fullscreen)
    }

    pub fn new(window: Rect, ppp: f32, edge_to_edge: bool) -> Self {
        let inner = if edge_to_edge { window } else { window.shrink(BORDER) };
        Self { window, inner, border: !edge_to_edge, ppp, small: inner.height() < SMALL_BELOW_H - 0.5 }
    }

    pub fn w(&self) -> f32 {
        self.inner.width()
    }

    pub fn h(&self) -> f32 {
        self.inner.height()
    }

    pub fn at(&self, x: f32, y: f32) -> Pos2 {
        self.inner.min + vec2(x, y)
    }

    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(self.at(x, y), vec2(w, h))
    }

    pub fn titlebar(&self) -> Rect {
        self.rect(0.0, 0.0, self.w(), TITLEBAR_H)
    }

    pub fn topbar(&self) -> Rect {
        self.rect(0.0, TITLEBAR_H, self.w(), TOPBAR_H)
    }

    pub fn page(&self) -> Rect {
        Rect::from_min_max(self.at(0.0, PAGE_TOP), self.at(self.w(), self.h() - FOOTER_H))
    }

    pub fn footer(&self) -> Rect {
        self.rect(0.0, self.h() - FOOTER_H, self.w(), FOOTER_H)
    }

    // PORT(choice): app.js `rails()`: verticals at 16, 40, W − 40, W − 16; rules at 88 and H − 28; the Play page's grid
    // the inner frame (40 … W − 40, 88 … H − 28) split evenly into cells of about 200 px (round((W − 80) / 200) columns,
    // round((H − 116) / 200) rows, each line rounded to a pixel). The console had no launcher.
    pub fn grid(w: f32, h: f32, play: bool) -> Grid {
        let (mut gx, mut gy) = (Vec::new(), Vec::new());
        if play {
            let nc = ((w - 80.0) / 200.0).round().max(1.0);
            let nr = ((h - 116.0) / 200.0).round().max(1.0);
            gx = (1..nc as i32).map(|i| (40.0 + i as f32 * (w - 80.0) / nc).round()).collect();
            gy = (1..nr as i32).map(|j| (88.0 + j as f32 * (h - 116.0) / nr).round()).collect();
        }
        let target = h * 0.67;
        let base = gy.iter().copied().reduce(|a, b| if (b - target).abs() < (a - target).abs() { b } else { a });
        Grid { xs: [16.0, 40.0, w - 40.0, w - 16.0], ys: [88.0, h - 28.0], gx, gy, base: base.unwrap_or(h - 28.0) }
    }

    pub fn local(&self, p: Pos2) -> Pos2 {
        pos2(p.x - self.inner.min.x, p.y - self.inner.min.y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_is_the_references() {
        let g = Frame::grid(1278.0, 798.0, true);
        assert_eq!(g.xs, [16.0, 40.0, 1238.0, 1262.0]);
        assert_eq!(g.ys, [88.0, 770.0]);
        assert_eq!(g.gx, vec![240.0, 439.0, 639.0, 839.0, 1038.0]);
        assert_eq!(g.gy, vec![315.0, 543.0]);
        assert_eq!(g.base, 543.0);
        let s = Frame::grid(958.0, 598.0, true);
        assert_eq!((s.gx.len() + 1, s.gy.len() + 1), (4, 2));
        let o = Frame::grid(1278.0, 798.0, false);
        assert!(o.gx.is_empty() && o.gy.is_empty() && o.base == 770.0);
    }

    #[test]
    fn the_crosses_are_the_references() {
        let g = Frame::grid(1278.0, 798.0, true);
        let c = g.crosses();
        assert_eq!(c.len(), 8 + 5 * 4 + 4);
        assert_eq!((c[0].0, c[0].1), (16.0, 88.0));
        assert_eq!((c[8].0, c[8].1), (240.0, 88.0));
        assert_eq!((c[c.len() - 1].0, c[c.len() - 1].1), (1238.0, 543.0));
    }

    #[test]
    fn the_frame_and_the_small_rules() {
        let f = Frame::new(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0)), 1.0, false);
        assert_eq!((f.w(), f.h(), f.small), (1278.0, 798.0, false));
        assert_eq!(f.page(), Rect::from_min_max(pos2(1.0, 89.0), pos2(1279.0, 771.0)));
        let s = Frame::new(Rect::from_min_size(Pos2::ZERO, vec2(960.0, 600.0)), 1.0, false);
        assert!(s.small);
        let max = Frame::new(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0)), 1.0, true);
        assert_eq!((max.w(), max.border, max.small), (1280.0, false, false));
    }
}
