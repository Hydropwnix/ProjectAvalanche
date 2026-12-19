use std::sync::Arc;

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{Color32, Galley, Painter, Pos2, Rect, pos2};

use super::theme::Face;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub face: Face,
    pub size: f32,
    pub color: Color32,
    pub spacing: f32,
}

impl Style {
    pub const fn new(face: Face, size: f32, color: Color32) -> Self {
        Self { face, size, color, spacing: 0.0 }
    }

    pub const fn spaced(mut self, spacing: f32) -> Self {
        self.spacing = spacing;
        self
    }

    fn format(&self) -> TextFormat {
        TextFormat {
            font_id: self.face.id(self.size),
            color: self.color,
            extra_letter_spacing: self.spacing,
            ..Default::default()
        }
    }
}

pub fn layout(painter: &Painter, text: &str, style: &Style) -> Arc<Galley> {
    painter.layout_job(LayoutJob::single_section(text.to_owned(), style.format()))
}

pub fn baseline(galley: &Galley) -> f32 {
    galley.rows.first().map_or(0.0, |r| r.pos.y + r.glyphs.first().map_or(0.0, |g| g.pos.y))
}

fn snapped(painter: &Painter, p: Pos2) -> Pos2 {
    let ppp = painter.pixels_per_point();
    pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp)
}

pub fn paint(painter: &Painter, at: Pos2, galley: Arc<Galley>) -> Rect {
    let pos = snapped(painter, pos2(at.x, at.y - baseline(&galley)));
    let rect = Rect::from_min_size(pos, galley.rect.size());
    painter.galley(pos, galley, Color32::PLACEHOLDER);
    rect
}
