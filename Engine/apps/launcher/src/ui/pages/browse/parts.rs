use std::sync::Arc;

use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    self, Color32, CursorIcon, FontId, Galley, Id, Painter, Rect, Response, Sense, Stroke, Ui, pos2, vec2,
};
use ssx_modindex::ProjectType;

use crate::markdown::{Block, Markdown, Run, Table};
use crate::mods_entries::{self, Entry, PageItem, by_line, fmt_count, fmt_date, tags};
use crate::ui::shapes::{self, Cut};
use crate::ui::text::{self, Fit, Style};
use crate::ui::theme::{self, Face, size};
use crate::ui::widgets;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Download,
    Clock,
    Search,
    List,
    Grid,
    Arrow,
    Flag,
}

pub fn mark(painter: &Painter, mark: Mark, rect: Rect, colour: Color32) {
    let s = rect.width() / 16.0;
    let p = |x: f32, y: f32| rect.min + vec2(x, y) * s;
    let stroke = Stroke::new(1.7 * s, colour);
    let line = |points: Vec<egui::Pos2>| painter.add(egui::Shape::line(points, stroke));
    match mark {
        Mark::Download => {
            line(vec![p(8.0, 1.0), p(8.0, 10.0)]);
            line(vec![p(4.0, 6.0), p(8.0, 10.0), p(12.0, 6.0)]);
            line(vec![p(1.0, 11.0), p(1.0, 14.0), p(15.0, 14.0), p(15.0, 11.0)]);
        }
        Mark::Clock => {
            painter.add(egui::Shape::circle_stroke(p(8.0, 8.0), 6.6 * s, stroke));
            line(vec![p(8.0, 4.0), p(8.0, 8.5), p(11.0, 10.0)]);
        }
        Mark::Search => {
            painter.add(egui::Shape::circle_stroke(p(7.0, 7.0), 4.3 * s, stroke));
            line(vec![p(10.5, 10.5), p(14.5, 14.5)]);
        }
        Mark::List => {
            for y in [3.5, 8.0, 12.5] {
                line(vec![p(1.5, y), p(3.0, y)]);
                line(vec![p(5.5, y), p(14.5, y)]);
            }
        }
        Mark::Grid => {
            for (x, y) in [(1.5, 1.5), (9.0, 1.5), (1.5, 9.0), (9.0, 9.0)] {
                painter.rect_stroke(
                    Rect::from_min_size(p(x, y), vec2(5.5, 5.5) * s),
                    0.0,
                    stroke,
                    egui::StrokeKind::Inside,
                );
            }
        }
        Mark::Arrow => {
            line(vec![p(2.0, 13.0), p(13.0, 2.0)]);
            line(vec![p(6.0, 2.0), p(13.0, 2.0), p(13.0, 9.0)]);
        }
        Mark::Flag => {
            line(vec![p(3.0, 14.5), p(3.0, 1.5)]);
            line(vec![p(3.0, 2.0), p(12.5, 2.0), p(10.0, 5.5), p(12.5, 9.0), p(3.0, 9.0)]);
        }
    }
}

pub fn checkbox(ui: &Ui, rect: Rect, on: bool, dim: bool) -> Rect {
    let ppp = ui.pixels_per_point();
    let snap = |v: f32| (v * ppp).round() / ppp;
    let r = Rect::from_min_size(pos2(snap(rect.left()), snap(rect.center().y - 8.0)), vec2(16.0, 16.0));
    let points = shapes::chamfered(r, Cut::default());
    let alpha = if dim { 0.42 } else { 1.0 };
    shapes::fill(ui.painter(), &points, if on { theme::CYAN } else { theme::W_REST });
    shapes::outline(
        ui.painter(),
        &points,
        1.0 / ppp,
        (if on { theme::CYAN } else { theme::TEXT_DIM }).gamma_multiply(alpha),
    );
    if on {
        let c = r.center();
        let tick = vec![pos2(c.x - 4.0, c.y), pos2(c.x - 1.0, c.y + 3.0), pos2(c.x + 4.5, c.y - 3.5)];
        ui.painter().add(egui::Shape::line(tick, Stroke::new(1.8, theme::NIGHT)));
    }
    r
}

pub fn option(ui: &mut Ui, id: Id, label: &str, count: usize, on: bool, radio: bool, dim: bool) -> bool {
    let (rect, response) = row_frame(ui, id, 24.0);
    let box_at = Rect::from_min_size(pos2(rect.left() + 2.0, rect.center().y - 8.0), vec2(16.0, 16.0));
    if radio {
        let c = box_at.center();
        let stroke = Stroke::new(1.5, if on { theme::CYAN } else { theme::TEXT_DIM });
        ui.painter().add(egui::Shape::circle_stroke(c, 7.0, stroke));
        if on {
            ui.painter().add(egui::Shape::circle_filled(c, 3.5, theme::CYAN));
        }
    } else {
        checkbox(ui, box_at, on, dim);
    }
    let left = box_at.right() + 10.0;
    let count_text = count.to_string();
    let count_style = Style::new(Face::Text, size::SMALL, theme::TEXT_DIM);
    let count_ink = text::layout(ui.painter(), &count_text, &count_style, Fit::Free);
    let count_w = text::width(&count_ink, &count_style);
    text::paint(
        ui.painter(),
        pos2(rect.right() - count_w, rect.center().y + size::SMALL * theme::CAP_HEIGHT / 2.0),
        count_ink,
    );
    let colour = match (on, dim, response.hovered() || response.has_focus()) {
        (true, _, _) | (_, _, true) => theme::TEXT,
        (false, true, false) => theme::TEXT_DIM.gamma_multiply(0.6),
        _ => theme::TEXT_SOFT,
    };
    let style = Style::new(Face::Text, size::WIDGET, colour);
    let galley = text::layout(ui.painter(), label, &style, Fit::Cut(rect.right() - count_w - 8.0 - left));
    text::paint(ui.painter(), pos2(left, rect.center().y + size::WIDGET * theme::CAP_HEIGHT / 2.0), galley);
    ground(ui, rect, &response);
    response.clicked()
}

fn row_frame(ui: &mut Ui, id: Id, height: f32) -> (Rect, Response) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let sense = Sense::click();
    let response = ui.interact(rect, id, sense);
    if response.clicked() && !response.has_focus() {
        response.request_focus();
    }
    (rect, response)
}

fn ground(ui: &Ui, rect: Rect, response: &Response) {
    let ppp = ui.pixels_per_point();
    let snap = |v: f32| (v * ppp).round() / ppp;
    let r =
        Rect::from_min_max(pos2(snap(rect.left()), snap(rect.top())), pos2(snap(rect.right()), snap(rect.bottom())));
    let points = shapes::chamfered(r, Cut::default());
    let painter = ui.painter();
    if response.has_focus() {
        shapes::glow(painter, &points, 10.0, theme::CYAN.gamma_multiply(0.35));
        shapes::fill(painter, &points, theme::W_HOVER);
        shapes::outline(painter, &points, 1.0 / ppp, theme::CYAN);
    } else if response.hovered() {
        shapes::fill(painter, &points, theme::W_HOVER.gamma_multiply(0.45));
    }
}

pub fn focus_frame(ui: &Ui, rect: Rect, response: &Response) {
    if !response.has_focus() {
        return;
    }
    let ppp = ui.pixels_per_point();
    let snap = |v: f32| (v * ppp).round() / ppp;
    let r = Rect::from_min_max(
        pos2(snap(rect.left() - 1.0), snap(rect.top() - 1.0)),
        pos2(snap(rect.right() + 1.0), snap(rect.bottom() + 1.0)),
    );
    let points = shapes::chamfered(r, Cut::default());
    shapes::glow(ui.painter(), &points, 10.0, theme::CYAN.gamma_multiply(0.35));
    shapes::outline(ui.painter(), &points, 1.0 / ppp, theme::CYAN);
}

pub fn group_heading(ui: &mut Ui, label: &str) {
    let style = Style::new(Face::Title, size::CAPS + 1.0, theme::TEXT).spaced(0.6);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    let base = rect.top() + 6.0 + size::CAPS * theme::CAP_HEIGHT;
    text::draw(ui.painter(), pos2(rect.left(), base), label, &style);
    let ppp = ui.pixels_per_point();
    let y = ((base - size::CAPS * theme::CAP_HEIGHT / 2.0) * ppp).round() / ppp;
    let rule = Rect::from_min_max(pos2(rect.left(), y), pos2(rect.right(), y + 1.0 / ppp));
    ui.painter().rect_filled(rule, 0.0, theme::LINE_FAINT);
    ui.add_space(2.0);
}

pub fn hint(ui: &mut Ui, words: &str) {
    let style = Style::new(Face::Text, size::SMALL - 1.0, theme::TEXT_DIM).leading(16.0);
    let galley = text::layout(ui.painter(), words, &style, Fit::Wrap(ui.available_width()));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), galley.rect.height() + 2.0), Sense::hover());
    text::paint(ui.painter(), pos2(rect.left(), rect.top() + size::SMALL * theme::CAP_HEIGHT + 1.0), galley);
}

pub fn inline_button(ui: &mut Ui, label: &str) -> bool {
    inline_button_response(ui, label).clicked()
}

pub fn inline_button_response(ui: &mut Ui, label: &str) -> Response {
    let style = Style::new(Face::Title, size::SMALL + 1.0, theme::CYAN);
    let galley = text::layout(ui.painter(), label, &style, Fit::Free);
    let w = text::width(&galley, &style);
    let (rect, response) = ui.allocate_exact_size(vec2(w + 4.0, 22.0), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    focus_frame(ui, rect, &response);
    let colour = if response.hovered() || response.has_focus() { theme::TEXT } else { theme::CYAN };
    let galley = text::layout(ui.painter(), label, &style.color(colour), Fit::Free);
    text::paint(ui.painter(), pos2(rect.left() + 2.0, rect.bottom() - 5.0), galley);
    let y = rect.bottom() - 3.0;
    let under =
        Rect::from_min_max(pos2(rect.left() + 2.0, y), pos2(rect.left() + 2.0 + w, y + 1.0 / ui.pixels_per_point()));
    ui.painter().rect_filled(under, 0.0, colour.gamma_multiply(0.5));
    if response.clicked() {
        response.request_focus();
    }
    response
}

pub fn chip(ui: &Ui, right: f32, centre_y: f32, word: &str, colour: Color32) -> Rect {
    let ppp = ui.pixels_per_point();
    let snap = |v: f32| (v * ppp).round() / ppp;
    let style = Style::new(Face::Bold, size::CHIP, colour).spaced(1.3);
    let galley = text::layout(ui.painter(), word, &style, Fit::Free);
    let w = text::width(&galley, &style) + 14.0;
    let rect = Rect::from_min_max(pos2(snap(right - w), snap(centre_y - 9.0)), pos2(snap(right), snap(centre_y + 9.0)));
    let points = shapes::chamfered(rect, Cut::default());
    shapes::outline(ui.painter(), &points, 1.0 / ppp, colour.gamma_multiply(0.5));
    text::paint(ui.painter(), pos2(rect.left() + 7.0, centre_y + size::CHIP * theme::CAP_HEIGHT / 2.0), galley);
    rect
}

pub fn letter(ui: &Ui, rect: Rect, title: &str, big: bool) {
    let ppp = ui.pixels_per_point();
    let snap = |v: f32| (v * ppp).round() / ppp;
    let r =
        Rect::from_min_max(pos2(snap(rect.left()), snap(rect.top())), pos2(snap(rect.right()), snap(rect.bottom())));
    let points = shapes::chamfered(r, Cut::default());
    shapes::fill(ui.painter(), &points, theme::PANEL);
    shapes::outline(ui.painter(), &points, 1.0 / ppp, theme::LINE);
    let letter = title.trim().chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    let s = if big { size::HERO_TITLE } else { size::TITLE };
    let style = Style::new(Face::Bold, s, theme::TEXT_DIM);
    let galley = text::layout(ui.painter(), &letter, &style, Fit::Free);
    let w = text::width(&galley, &style);
    text::paint(ui.painter(), pos2(r.center().x - w / 2.0, r.center().y + s * theme::CAP_HEIGHT / 2.0), galley);
}

pub fn picture(ui: &Ui, rect: Rect, texture: Option<egui::TextureId>, title: &str, big: bool) {
    match texture {
        Some(texture) => {
            let ppp = ui.pixels_per_point();
            let snap = |v: f32| (v * ppp).round() / ppp;
            let r = Rect::from_min_max(
                pos2(snap(rect.left()), snap(rect.top())),
                pos2(snap(rect.right()), snap(rect.bottom())),
            );
            ui.painter().image(texture, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        None => letter(ui, rect, title, big),
    }
}

pub fn picture_cover(ui: &Ui, rect: Rect, texture: Option<egui::TextureId>, title: &str, source: egui::Vec2) {
    match texture {
        Some(texture) => {
            let ppp = ui.pixels_per_point();
            let snap = |v: f32| (v * ppp).round() / ppp;
            let r = Rect::from_min_max(
                pos2(snap(rect.left()), snap(rect.top())),
                pos2(snap(rect.right()), snap(rect.bottom())),
            );
            let uv = shapes::cover_uv(source, r.size(), vec2(0.5, 0.5));
            ui.painter().image(texture, r, uv, Color32::WHITE);
        }
        None => letter(ui, rect, title, false),
    }
}

pub fn choice(ui: &mut Ui, id: Id, label: &str, selected: bool) -> bool {
    let (rect, response) = row_frame(ui, id, 28.0);
    ground(ui, rect, &response);
    if selected {
        let c = rect.left_center() + vec2(10.0, 0.0);
        ui.painter().add(egui::Shape::line(
            vec![pos2(c.x - 4.0, c.y), pos2(c.x - 1.0, c.y + 3.0), pos2(c.x + 4.5, c.y - 3.5)],
            Stroke::new(1.8, theme::CYAN),
        ));
    }
    let style = Style::new(Face::Text, size::WIDGET, if selected { theme::TEXT } else { theme::TEXT_SOFT });
    let galley = text::layout(ui.painter(), label, &style, Fit::Cut(rect.width() - 32.0));
    text::paint(
        ui.painter(),
        pos2(rect.left() + 26.0, rect.center().y + size::WIDGET * theme::CAP_HEIGHT / 2.0),
        galley,
    );
    response.clicked()
}

pub fn dropdown(ui: &mut Ui, label: &str, value: &str) -> Response {
    let label_style = Style::new(Face::Text, size::SMALL, theme::TEXT_DIM);
    let value_style = Style::new(Face::Title, size::SMALL + 1.0, theme::TEXT);
    let pad = 4.0;
    let gap = 8.0;
    let label_g = text::layout(ui.painter(), label, &label_style, Fit::Free);
    let value_g = text::layout(ui.painter(), value, &value_style, Fit::Free);
    let label_w = text::width(&label_g, &label_style);
    let width = pad + label_w + gap + text::width(&value_g, &value_style) + 26.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    focus_frame(ui, rect, &response);
    let base = rect.center().y + size::SMALL * theme::CAP_HEIGHT / 2.0;
    text::paint(ui.painter(), pos2(rect.left() + pad, base), label_g);
    text::paint(ui.painter(), pos2(rect.left() + pad + label_w + gap, base), value_g);
    let c = slot_center(rect);
    let stroke =
        Stroke::new(1.5, if response.hovered() || response.has_focus() { theme::CYAN } else { theme::TEXT_DIM });
    ui.painter().add(egui::Shape::line(
        vec![pos2(c.x - 4.0, c.y - 2.0), pos2(c.x, c.y + 2.0), pos2(c.x + 4.0, c.y - 2.0)],
        stroke,
    ));
    response
}

fn slot_center(rect: Rect) -> egui::Pos2 {
    pos2(rect.right() - 12.0, rect.center().y)
}

pub fn lines(text: &str, max: usize) -> String {
    ssx_core::text::shown_lines(text, max).to_string()
}

fn rows(painter: &Painter, words: &str, style: &Style, width: f32, max_rows: usize) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(
        words.to_owned(),
        TextFormat {
            font_id: style.face.id(style.size),
            color: style.color,
            extra_letter_spacing: style.spacing,
            line_height: style.leading,
            ..Default::default()
        },
    );
    job.wrap =
        TextWrapping { max_width: width.max(8.0), max_rows, break_anywhere: false, overflow_character: Some('…') };
    painter.layout_job(job)
}

pub fn tags_line(ui: &mut Ui, entry: &Entry, max: usize) {
    let parts = tags(entry, max);
    let style = Style::new(Face::Text, size::SMALL, theme::TEXT_DIM);
    let joined = parts.join("  ·  ");
    let galley = text::layout(ui.painter(), &joined, &style, Fit::Cut(ui.available_width()));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::SMALL + 2.0), Sense::hover());
    text::paint(ui.painter(), pos2(rect.left(), rect.top() + size::SMALL * theme::CAP_HEIGHT), galley);
}

fn stats(ui: &Ui, right: f32, top: f32, entry: &Entry, horizontal: bool) {
    let style = Style::new(Face::Text, size::SMALL, theme::TEXT_SOFT);
    let draw = |glyph: Mark, words: &str, x_end: f32, y: f32| -> f32 {
        let galley = text::layout(ui.painter(), words, &style, Fit::Free);
        let w = text::width(&galley, &style);
        text::paint(ui.painter(), pos2(x_end - w, y + size::SMALL * theme::CAP_HEIGHT), galley);
        mark(
            ui.painter(),
            glyph,
            Rect::from_min_size(pos2(x_end - w - 20.0, y + 1.0), vec2(13.0, 13.0)),
            theme::TEXT_DIM,
        );
        w
    };
    if horizontal {
        let date = fmt_date(&entry.updated);
        let w = draw(Mark::Clock, &date, right, top);
        draw(Mark::Download, &fmt_count(entry.downloads), right - w - 22.0, top);
    } else {
        draw(Mark::Download, &fmt_count(entry.downloads), right, top);
        draw(Mark::Clock, &fmt_date(&entry.updated), right, top + 19.0);
    }
}

use crate::mods_browse::InstalledState as Installed;

pub fn row(ui: &mut Ui, id: Id, entry: &Entry, texture: Option<egui::TextureId>, installed: &Installed) -> Response {
    let height = 92.0;
    let (rect, response) = row_frame(ui, id, height);
    ground(ui, rect, &response);
    let icon = Rect::from_min_size(pos2(rect.left() + 4.0, rect.center().y - 32.0), vec2(64.0, 64.0));
    picture(ui, icon, texture, &entry.title, false);
    let left = icon.right() + 16.0;
    let stats_right = rect.right() - 6.0;
    let room = (stats_right - 118.0 - left).max(120.0);
    let title = Style::new(Face::Title, size::TITLE - 4.0, theme::TEXT);
    let by = Style::new(Face::Text, size::SMALL, theme::TEXT_DIM);
    let summary = Style::new(Face::Text, size::WIDGET, theme::TEXT_SOFT).leading(18.0);
    let top = rect.top() + 8.0;
    let name = text::layout(ui.painter(), &lines(&entry.title, 120), &title, Fit::Cut(room));
    text::paint(ui.painter(), pos2(left, top + size::TITLE * theme::CAP_HEIGHT), name);
    let authors = format!("by {}", by_line(&entry.authors));
    let galley = text::layout(ui.painter(), &lines(&authors, 120), &by, Fit::Cut(room));
    text::paint(ui.painter(), pos2(left, top + 24.0 + size::SMALL * theme::CAP_HEIGHT), galley);
    let galley = rows(ui.painter(), &lines(&entry.summary, 400), &summary, room, 2);
    text::paint(ui.painter(), pos2(left, top + 44.0 + size::WIDGET * theme::CAP_HEIGHT), galley);
    let parts = tags(entry, 3);
    let tag_style = Style::new(Face::Text, size::SMALL, theme::TEXT_DIM);
    let galley = text::layout(ui.painter(), &lines(&parts.join("  ·  "), 200), &tag_style, Fit::Cut(room));
    text::paint(ui.painter(), pos2(left, rect.bottom() - 8.0), galley);
    stats(ui, stats_right, top + 4.0, entry, false);
    match installed {
        Installed::No => {}
        Installed::Version(v) => {
            chip(ui, stats_right, rect.bottom() - 14.0, &format!("INSTALLED {v}"), theme::GOOD);
        }
        Installed::Update(v) => {
            chip(ui, stats_right, rect.bottom() - 14.0, &format!("UPDATE {v}"), theme::WARN);
        }
    }
    response
}

pub fn card(
    ui: &mut Ui,
    id: Id,
    entry: &Entry,
    texture: Option<egui::TextureId>,
    width: f32,
    installed: &Installed,
) -> Response {
    let shot_h = width * 9.0 / 16.0;
    let height = shot_h + 128.0;
    let (outer, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let rect = Rect::from_min_size(outer.min, vec2(width, height));
    let response = ui.interact(rect, id, Sense::click());
    if response.clicked() && !response.has_focus() {
        response.request_focus();
    }
    ground(ui, rect, &response);
    let shot = Rect::from_min_size(rect.min + vec2(4.0, 4.0), vec2(width - 8.0, shot_h - 4.0));
    picture(ui, shot, texture, &entry.title, true);
    let left = rect.left() + 6.0;
    let room = width - 12.0;
    let title = Style::new(Face::Title, size::TEXT + 2.0, theme::TEXT);
    let by = Style::new(Face::Text, size::SMALL, theme::TEXT_DIM);
    let summary = Style::new(Face::Text, size::WIDGET, theme::TEXT_SOFT).leading(17.0);
    let top = shot.bottom() + 8.0;
    let galley = text::layout(ui.painter(), &lines(&entry.title, 90), &title, Fit::Cut(room));
    text::paint(ui.painter(), pos2(left, top + size::TEXT * theme::CAP_HEIGHT), galley);
    let authors = format!("by {}", by_line(&entry.authors));
    let galley = text::layout(ui.painter(), &lines(&authors, 90), &by, Fit::Cut(room));
    text::paint(ui.painter(), pos2(left, top + 20.0 + size::SMALL * theme::CAP_HEIGHT), galley);
    let galley = rows(ui.painter(), &lines(&entry.summary, 300), &summary, room, 2);
    text::paint(ui.painter(), pos2(left, top + 38.0 + size::WIDGET * theme::CAP_HEIGHT), galley);
    let tag_style = Style::new(Face::Text, size::SMALL, theme::TEXT_DIM);
    let galley = text::layout(ui.painter(), &lines(&tags(entry, 2).join("  ·  "), 120), &tag_style, Fit::Cut(room));
    text::paint(ui.painter(), pos2(left, rect.bottom() - 38.0), galley);
    stats(ui, rect.right() - 6.0, rect.bottom() - 18.0, entry, true);
    match installed {
        Installed::No => {}
        Installed::Version(v) => {
            chip(ui, rect.right() - 6.0, rect.top() + 16.0, &format!("INSTALLED {v}"), theme::GOOD);
        }
        Installed::Update(v) => {
            chip(ui, rect.right() - 6.0, rect.top() + 16.0, &format!("UPDATE {v}"), theme::WARN);
        }
    }
    response
}

pub fn type_tabs(
    ui: &mut Ui,
    current: Option<ProjectType>,
    counts: &[(Option<ProjectType>, usize)],
    focus: Option<Option<ProjectType>>,
) -> Option<Option<ProjectType>> {
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for (kind, n) in counts {
            let label = match kind {
                None => "All".to_string(),
                Some(k) => mods_entries::type_info(*k).1.to_string(),
            };
            let here = *kind == current;
            let style = Style::new(Face::Title, size::TEXT + 1.0, if here { theme::NIGHT } else { theme::TEXT_SOFT });
            let count_style = Style::new(Face::Text, size::SMALL, if here { theme::NIGHT } else { theme::TEXT_DIM });
            let galley = text::layout(ui.painter(), &label, &style, Fit::Free);
            let w = text::width(&galley, &style);
            let count = text::layout(ui.painter(), &n.to_string(), &count_style, Fit::Free);
            let cw = text::width(&count, &count_style);
            let width = w + cw + 34.0;
            let (rect, response) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
            let response = response.on_hover_cursor(CursorIcon::PointingHand);
            if focus == Some(*kind) {
                response.request_focus();
            }
            let ppp = ui.pixels_per_point();
            let snap = |v: f32| (v * ppp).round() / ppp;
            let r = Rect::from_min_max(
                pos2(snap(rect.left()), snap(rect.top())),
                pos2(snap(rect.right()), snap(rect.bottom())),
            );
            let cut = Rect::from_min_max(pos2(r.left() + 6.0, r.top()), pos2(r.right() - 6.0, r.bottom()));
            let points = shapes::chamfered(cut, Cut::default());
            let fill = match (here, response.hovered()) {
                (true, _) => theme::CYAN,
                (false, true) => theme::W_HOVER,
                (false, false) => theme::W_REST,
            };
            shapes::fill(ui.painter(), &points, fill);
            shapes::outline(ui.painter(), &points, 1.0 / ppp, if here { theme::CYAN } else { theme::LINE_FAINT });
            focus_frame(ui, r, &response);
            let base = r.center().y + size::TEXT * theme::CAP_HEIGHT / 2.0;
            let ink = text::paint(ui.painter(), pos2(r.left() + 12.0, base), galley);
            let base = r.center().y + size::SMALL * theme::CAP_HEIGHT / 2.0;
            text::paint(ui.painter(), pos2(ink.right() + 8.0, base), count);
            if response.clicked() && !here {
                clicked = Some(*kind);
            }
        }
    });
    clicked
}

pub fn pager(ui: &mut Ui, page: usize, count: usize) -> Option<usize> {
    if count <= 1 {
        ui.add_space(4.0);
        return None;
    }
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        let cell = |ui: &mut Ui, label: &str, here: bool| -> bool {
            let style = Style::new(Face::Title, size::SMALL + 1.0, if here { theme::NIGHT } else { theme::TEXT_SOFT });
            let galley = text::layout(ui.painter(), label, &style, Fit::Free);
            let w = text::width(&galley, &style).max(28.0) + 12.0;
            let (rect, response) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
            let response = response.on_hover_cursor(CursorIcon::PointingHand);
            let ppp = ui.pixels_per_point();
            let snap = |v: f32| (v * ppp).round() / ppp;
            let r = Rect::from_min_max(
                pos2(snap(rect.left()), snap(rect.top())),
                pos2(snap(rect.right()), snap(rect.bottom())),
            );
            let points = shapes::chamfered(r, Cut::default());
            let fill = match (here, response.hovered()) {
                (true, _) => theme::CYAN,
                (false, true) => theme::W_HOVER,
                (false, false) => theme::W_REST,
            };
            shapes::fill(ui.painter(), &points, fill);
            focus_frame(ui, r, &response);
            let galley = text::layout(ui.painter(), label, &style, Fit::Free);
            let gw = text::width(&galley, &style);
            text::paint(
                ui.painter(),
                pos2(r.center().x - gw / 2.0, r.center().y + size::SMALL * theme::CAP_HEIGHT / 2.0),
                galley,
            );
            response.clicked()
        };
        if page > 1 && cell(ui, "Previous", false) {
            clicked = Some(page - 1);
        }
        for item in mods_entries::page_list(page, count) {
            match item {
                PageItem::Gap => {
                    let (rect, _) = ui.allocate_exact_size(vec2(18.0, 30.0), Sense::hover());
                    let style = Style::new(Face::Text, size::WIDGET, theme::TEXT_DIM);
                    text::draw(ui.painter(), pos2(rect.left() + 6.0, rect.center().y + 5.0), "…", &style);
                }
                PageItem::Number(n) => {
                    if cell(ui, &n.to_string(), n == page) && n != page {
                        clicked = Some(n);
                    }
                }
            }
        }
        if page < count && cell(ui, "Next", false) {
            clicked = Some(page + 1);
        }
    });
    clicked
}

pub fn view_switch(ui: &mut Ui, current: mods_entries::View) -> Option<mods_entries::View> {
    let mut chosen = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 0.0);
        for (view, label, glyph) in
            [(mods_entries::View::List, "List", Mark::List), (mods_entries::View::Gallery, "Gallery", Mark::Grid)]
        {
            let here = current == view;
            let style = Style::new(Face::Title, size::SMALL + 1.0, if here { theme::TEXT } else { theme::TEXT_DIM });
            let galley = text::layout(ui.painter(), label, &style, Fit::Free);
            let w = text::width(&galley, &style) + 40.0;
            let (rect, response) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
            let response = response.on_hover_cursor(CursorIcon::PointingHand);
            let ppp = ui.pixels_per_point();
            let snap = |v: f32| (v * ppp).round() / ppp;
            let r = Rect::from_min_max(
                pos2(snap(rect.left()), snap(rect.top())),
                pos2(snap(rect.right()), snap(rect.bottom())),
            );
            let points = shapes::chamfered(r, Cut::default());
            shapes::fill(ui.painter(), &points, if here { theme::W_ACTIVE } else { theme::W_REST });
            shapes::outline(ui.painter(), &points, 1.0 / ppp, if here { theme::CYAN } else { theme::LINE_FAINT });
            focus_frame(ui, r, &response);
            mark(
                ui.painter(),
                glyph,
                Rect::from_min_size(pos2(r.left() + 10.0, r.center().y - 8.0), vec2(16.0, 16.0)),
                if here { theme::CYAN } else { theme::TEXT_DIM },
            );
            let galley = text::layout(ui.painter(), label, &style, Fit::Free);
            text::paint(
                ui.painter(),
                pos2(r.left() + 32.0, r.center().y + size::SMALL * theme::CAP_HEIGHT / 2.0),
                galley,
            );
            if response.clicked() && !here {
                chosen = Some(view);
            }
        }
    });
    chosen
}

pub fn fact(ui: &mut Ui, name: &str, value: &str) -> bool {
    let name_style = Style::new(Face::Title, size::SMALL - 1.0, theme::TEXT_DIM).spaced(0.5);
    let value_style = Style::new(Face::Text, size::SMALL, theme::TEXT).leading(17.0);
    let width = ui.available_width();
    let galley = text::layout(ui.painter(), &widgets::shown(value), &value_style, Fit::Wrap(width));
    let h = galley.rect.height();
    let (rect, response) = ui.allocate_exact_size(vec2(width, h + 26.0), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    focus_frame(ui, rect, &response);
    text::draw(ui.painter(), pos2(rect.left(), rect.top() + 11.0), name, &name_style);
    text::paint(ui.painter(), pos2(rect.left(), rect.top() + 26.0 + size::SMALL * theme::CAP_HEIGHT), galley);
    let ppp = ui.pixels_per_point();
    let y = ((rect.bottom() - 4.0) * ppp).round() / ppp;
    ui.painter().rect_filled(
        Rect::from_min_max(pos2(rect.left(), y), pos2(rect.right(), y + 1.0 / ppp)),
        0.0,
        theme::LINE_FAINT,
    );
    response.clicked()
}

pub fn fact_note(ui: &mut Ui, words: &str) {
    let style = Style::new(Face::Text, size::SMALL - 1.0, theme::TEXT_DIM).leading(16.0);
    let galley = text::layout(ui.painter(), &widgets::shown(words), &style, Fit::Wrap(ui.available_width()));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), galley.rect.height()), Sense::hover());
    text::paint(ui.painter(), pos2(rect.left(), rect.top() + size::SMALL * theme::CAP_HEIGHT), galley);
}

pub fn link_row(ui: &mut Ui, label: &str, url: Option<&str>, flag: bool) -> Option<String> {
    let style = Style::new(Face::Title, size::SMALL + 1.0, theme::TEXT);
    let galley = text::layout(ui.painter(), label, &style, Fit::Free);
    let w = text::width(&galley, &style);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    focus_frame(ui, rect, &response);
    let colour = if response.hovered() || response.has_focus() { theme::CYAN } else { theme::TEXT };
    let galley = text::layout(ui.painter(), label, &style.color(colour), Fit::Free);
    let mut x = rect.left();
    if flag {
        mark(
            ui.painter(),
            Mark::Flag,
            Rect::from_min_size(pos2(x, rect.center().y - 6.0), vec2(12.0, 12.0)),
            theme::TEXT_DIM,
        );
        x += 18.0;
    }
    text::paint(ui.painter(), pos2(x, rect.center().y + size::SMALL * theme::CAP_HEIGHT / 2.0), galley);
    if !flag {
        mark(
            ui.painter(),
            Mark::Arrow,
            Rect::from_min_size(pos2(x + w + 8.0, rect.center().y - 5.0), vec2(11.0, 11.0)),
            theme::TEXT_DIM,
        );
    }
    if response.clicked() { url.map(str::to_string) } else { None }
}

pub fn inline(ui: &mut Ui, runs: &[Run], base: f32, width: f32) -> Option<String> {
    if runs.is_empty() {
        return None;
    }
    let (job, links) = inline_job(runs, base, width);
    let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
    let sense = if links.is_empty() { Sense::hover() } else { Sense::click() };
    let (rect, response) = ui.allocate_exact_size(vec2(width, galley.rect.height()), sense);
    ui.painter().galley(rect.min, galley.clone(), Color32::PLACEHOLDER);
    if links.is_empty() {
        return None;
    }
    focus_frame(ui, rect, &response);
    let over = response.hover_pos().map(|p| p - rect.min).and_then(|p| link_at(&galley, p, &links));
    if let Some((_, url)) = over.clone() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        response.clone().on_hover_text(url.clone());
        if response.clicked() {
            return Some(url);
        }
    }
    None
}

fn inline_job(runs: &[Run], base: f32, width: f32) -> (LayoutJob, Vec<(std::ops::Range<usize>, String)>) {
    let mut job = LayoutJob { wrap: TextWrapping::wrap_at_width(width), ..Default::default() };
    let mut links = Vec::new();
    let mut at = 0usize;
    for run in runs {
        let (face, size) = if run.format.code {
            (None, base - 1.0)
        } else if run.format.bold {
            (Some(Face::Bold), base)
        } else {
            (Some(Face::Text), base)
        };
        let font = match face {
            Some(face) => face.id(size),
            None => FontId::monospace(base - 1.0),
        };
        let colour = if run.format.code {
            theme::CYAN_SOFT
        } else if run.link.is_some() {
            theme::CYAN
        } else if run.format.strike {
            theme::TEXT_DIM
        } else {
            theme::TEXT_SOFT
        };
        let format = TextFormat {
            font_id: font,
            color: colour,
            italics: run.format.italic,
            underline: if run.link.is_some() { Stroke::new(1.0, colour.gamma_multiply(0.6)) } else { Stroke::NONE },
            strikethrough: if run.format.strike { Stroke::new(1.0, theme::TEXT_DIM) } else { Stroke::NONE },
            background: if run.format.code { theme::W_REST } else { Color32::TRANSPARENT },
            ..Default::default()
        };
        let chars = run.text.chars().count();
        if let Some(url) = &run.link {
            links.push((at..at + chars, url.clone()));
        }
        at += chars;
        job.append(&run.text, 0.0, format);
    }
    (job, links)
}

fn link_at(galley: &Galley, pos: egui::Vec2, links: &[(std::ops::Range<usize>, String)]) -> Option<(usize, String)> {
    let cursor = galley.cursor_from_pos(pos);
    let at = cursor.index.0;
    links.iter().position(|(range, _)| range.contains(&at)).map(|i| (i, links[i].1.clone()))
}

pub fn markdown(ui: &mut Ui, md: &Markdown) -> Option<String> {
    let width = ui.available_width();
    let mut clicked = None;
    for block in &md.blocks {
        if let Some(url) = block_ui(ui, block, width, 0) {
            clicked = Some(url);
        }
    }
    if md.truncated {
        let style = Style::new(Face::Text, size::SMALL, theme::TEXT_DIM);
        ui.add_space(4.0);
        text::draw(ui.painter(), pos2(ui.cursor().left(), ui.cursor().top() + 12.0), "…", &style);
        ui.add_space(16.0);
    }
    clicked
}

fn block_ui(ui: &mut Ui, block: &Block, width: f32, depth: usize) -> Option<String> {
    match block {
        Block::Heading { level, runs } => {
            let base = match level {
                1 => size::HERO_TITLE,
                2 => size::TITLE,
                3 => size::TILE_TITLE + 1.0,
                4 => size::HERO_TEXT,
                _ => size::TEXT,
            };
            ui.add_space(if *level <= 2 { 14.0 } else { 10.0 });
            let clicked = inline(ui, runs, base, width);
            ui.add_space(2.0);
            clicked
        }
        Block::Paragraph(runs) => {
            let clicked = inline(ui, runs, size::WIDGET, width);
            ui.add_space(6.0);
            clicked
        }
        Block::Code(text) => {
            let style = Style::new(Face::Text, size::SMALL + 1.0, theme::CYAN_SOFT);
            egui::ScrollArea::horizontal().id_salt(("code", depth, text.len())).auto_shrink([false, true]).show(
                ui,
                |ui| {
                    let lines = text.lines().count().max(1);
                    let h = lines as f32 * 18.0 + 16.0;
                    let (rect, _) = ui.allocate_exact_size(vec2(width.max(320.0), h), Sense::hover());
                    let points = shapes::chamfered(rect, Cut::default());
                    shapes::fill(ui.painter(), &points, theme::W_REST);
                    shapes::outline(ui.painter(), &points, 1.0 / ui.pixels_per_point(), theme::LINE_FAINT);
                    for (i, line) in text.lines().enumerate() {
                        text::draw(
                            ui.painter(),
                            pos2(rect.left() + 10.0, rect.top() + 14.0 + i as f32 * 18.0),
                            line,
                            &style,
                        );
                    }
                },
            );
            ui.add_space(6.0);
            None
        }
        Block::Quote(blocks) => {
            let out = std::cell::RefCell::new(None);
            let inner = ui.indent(("quote", depth), |ui| {
                for b in blocks {
                    if let Some(url) = block_ui(ui, b, width - 16.0, depth + 1) {
                        *out.borrow_mut() = Some(url);
                    }
                }
            });
            let r = inner.response.rect;
            let bar = Rect::from_min_max(pos2(r.left() - 8.0, r.top()), pos2(r.left() - 6.0, r.bottom()));
            ui.painter().rect_filled(bar, 0.0, theme::LINE);
            ui.add_space(4.0);
            out.into_inner()
        }
        Block::List { start, items } => {
            let mut out = None;
            for (i, item) in items.iter().enumerate() {
                let bullet = match (start, item.task) {
                    (_, Some(true)) => "[x]".to_string(),
                    (_, Some(false)) => "[ ]".to_string(),
                    (Some(start), None) => format!("{}.", start + i as u64),
                    (None, None) => "•".to_string(),
                };
                let style = Style::new(Face::Title, size::WIDGET, theme::TEXT_DIM);
                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    let galley = text::layout(ui.painter(), &bullet, &style, Fit::Free);
                    let w = text::width(&galley, &style).max(16.0);
                    let (rect, _) = ui.allocate_exact_size(vec2(w + 6.0, 18.0), Sense::hover());
                    text::paint(ui.painter(), pos2(rect.left(), rect.top() + size::WIDGET * theme::CAP_HEIGHT), galley);
                    let inner_width = (width - w - 14.0).max(80.0);
                    ui.vertical(|ui| {
                        for b in &item.blocks {
                            if let Some(url) = block_ui(ui, b, inner_width, depth + 1) {
                                out = Some(url);
                            }
                        }
                    });
                });
            }
            ui.add_space(4.0);
            out
        }
        Block::Rule => {
            let (rect, _) = ui.allocate_exact_size(vec2(width, 9.0), Sense::hover());
            let y = ((rect.center().y) * ui.pixels_per_point()).round() / ui.pixels_per_point();
            ui.painter().rect_filled(
                Rect::from_min_max(pos2(rect.left(), y), pos2(rect.right(), y + 1.0 / ui.pixels_per_point())),
                0.0,
                theme::LINE,
            );
            ui.add_space(4.0);
            None
        }
        Block::Table(table) => {
            ui.add_space(4.0);
            egui::ScrollArea::horizontal().id_salt(("table", depth)).auto_shrink([false, true]).show(ui, |ui| {
                table_ui(ui, table);
            });
            ui.add_space(6.0);
            None
        }
        Block::Footnote { label, blocks } => {
            let style = Style::new(Face::Title, size::SMALL, theme::TEXT_DIM);
            text::draw(ui.painter(), pos2(ui.cursor().left(), ui.cursor().top() + 12.0), &format!("[{label}]"), &style);
            ui.add_space(16.0);
            let mut out = None;
            for b in blocks {
                if let Some(url) = block_ui(ui, b, width - 20.0, depth + 1) {
                    out = Some(url);
                }
            }
            out
        }
        Block::Elided => {
            let style = Style::new(Face::Text, size::SMALL, theme::TEXT_DIM);
            text::draw(ui.painter(), pos2(ui.cursor().left(), ui.cursor().top() + 12.0), "…", &style);
            ui.add_space(16.0);
            None
        }
    }
}

fn table_ui(ui: &mut Ui, table: &Table) {
    let columns = table.head.len().max(table.rows.first().map_or(0, Vec::len));
    if columns == 0 {
        return;
    }
    let cell_w = |i: usize| match table.align.get(i) {
        Some(pulldown_cmark::Alignment::Right) => 90.0,
        Some(pulldown_cmark::Alignment::Center) => 110.0,
        _ => 180.0,
    };
    let row_h = 24.0;
    let width: f32 = (0..columns).map(cell_w).sum();
    let (rect, _) =
        ui.allocate_exact_size(vec2(width + 8.0, row_h * (table.rows.len() + 1) as f32 + 8.0), Sense::hover());
    let head = Rect::from_min_size(rect.min, vec2(rect.width(), row_h));
    ui.painter().rect_filled(head, 0.0, theme::W_REST);
    let mut x = rect.left() + 4.0;
    for (i, cell) in table.head.iter().enumerate() {
        let (job, _) = inline_job(cell, size::SMALL, f32::INFINITY);
        let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
        let cr = Rect::from_min_size(pos2(x, head.top()), vec2(cell_w(i), row_h));
        ui.painter().galley(pos2(cr.left(), cr.center().y - galley.rect.height() / 2.0), galley, Color32::PLACEHOLDER);
        x += cell_w(i);
    }
    for (r, row) in table.rows.iter().enumerate() {
        let top = head.bottom() + r as f32 * row_h;
        let mut x = rect.left() + 4.0;
        for (i, cell) in row.iter().enumerate() {
            let (job, _) = inline_job(cell, size::SMALL, f32::INFINITY);
            let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
            let cr = Rect::from_min_size(pos2(x, top), vec2(cell_w(i), row_h));
            ui.painter().galley(
                pos2(cr.left(), cr.center().y - galley.rect.height() / 2.0),
                galley,
                Color32::PLACEHOLDER,
            );
            x += cell_w(i);
        }
    }
    let ppp = ui.pixels_per_point();
    for r in 1..=table.rows.len() {
        let y = ((head.bottom() + r as f32 * row_h) * ppp).round() / ppp;
        ui.painter().rect_filled(
            Rect::from_min_max(pos2(rect.left(), y), pos2(rect.right(), y + 1.0 / ppp)),
            0.0,
            theme::LINE_FAINT,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use eframe::egui::{
        self, Context, Event, Id, Key, Layout, Modifiers, Rangef, RawInput, Rect, RichText, Sense, Ui, pos2, vec2,
    };

    use super::*;
    use crate::markdown::Run;
    use crate::mods_browse::InstalledState;
    use crate::mods_entries::View;
    use crate::ui::nav::{self, Dir, Pass};
    use crate::ui::panel;
    use crate::ui::text;
    use crate::ui::theme;
    use crate::ui::widgets::{self, Kind};

    const AREA: Rect = Rect { min: pos2(100.0, 100.0), max: pos2(900.0, 600.0) };

    fn an_entry() -> Entry {
        Entry {
            name: "neon-board".into(),
            repo: "someone/neon-board".into(),
            kind: ProjectType::Mod,
            title: "Neon board".into(),
            summary: "A board.".into(),
            authors: vec!["Someone".into()],
            contains: Vec::new(),
            online: ssx_modindex::Online::Looks,
            needs: Vec::new(),
            categories: Vec::new(),
            open: true,
            downloads: 3,
            updated: "2026-11-25T12:00:00Z".into(),
            published: "2026-10-30T12:00:00Z".into(),
            version: "1.0.0".into(),
            icon: None,
            thumb: None,
        }
    }

    fn draw(ctx: &Context, events: Vec<Event>) -> (Vec<(Id, Rect)>, bool) {
        let toggled = Cell::new(false);
        let mut controls = Vec::new();
        let input = RawInput { events, screen_rect: Some(AREA), ..Default::default() };
        let output = ctx.run_ui(input, |ui| {
            panel::body(ui, AREA, "browse test", |ui| {
                let counts = [(None, 3), (Some(ProjectType::Map), 1)];
                type_tabs(ui, None, &counts, None);
                ui.add_space(8.0);
                toggled.set(option(ui, Id::new("test-option"), "Boards", 2, false, false, false));
                ui.add_space(8.0);
                row(ui, Id::new("test-row"), &an_entry(), None, &InstalledState::No);
            });
            let column = Rect::from_x_y_ranges(AREA.x_range(), Rangef::EVERYTHING);
            controls = nav::controls(ui.ctx(), Pass::This, ui.layer_id(), column);
        });
        output.drop_without_applying_deltas();
        (controls, toggled.get())
    }

    #[test]
    fn the_page_takes_the_keys_and_enter_presses_its_controls() {
        let ctx = Context::default();
        theme::install(&ctx);
        let (controls, _) = draw(&ctx, Vec::new());
        assert_eq!(controls.len(), 4, "two tabs, the filter option and the row: {controls:?}");
        let first = nav::first(controls.iter().copied(), AREA).expect("the page has a first control");
        let at = controls.iter().find(|(id, _)| *id == first).expect("found").1;
        let top = controls.iter().map(|(_, r)| r.top()).reduce(f32::min).expect("controls");
        assert!((at.top() - top).abs() < 0.5, "the type tabs are the page's first row");
        let below = nav::next(at, Dir::Down, controls.iter().copied().filter(|(id, _)| *id != first));
        assert!(below.is_some(), "nothing below the tabs");
        let option_id = Id::new("test-option");
        ctx.memory_mut(|m| m.request_focus(option_id));
        draw(&ctx, Vec::new());
        assert_eq!(ctx.memory(|m| m.focused()), Some(option_id), "the option took the keys");
        let enter = Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let (_, toggled) = draw(&ctx, vec![enter]);
        assert!(toggled, "Enter did not press the option");
    }

    fn flood_over(all: &[(Id, Rect)], area: Rect) -> (usize, usize) {
        let mut reached: Vec<Id> = nav::first(all.iter().copied(), area).into_iter().collect();
        let mut at = 0;
        while at < reached.len() {
            let id = reached[at];
            at += 1;
            let Some(&(_, from)) = all.iter().find(|(c, _)| *c == id) else { continue };
            for dir in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
                if let Some(to) = nav::next(from, dir, all.iter().copied().filter(|(c, _)| *c != id))
                    && !reached.contains(&to)
                {
                    reached.push(to);
                }
            }
        }
        (all.len(), reached.len())
    }

    fn flood(ctx: &Context, layer: egui::LayerId, area: Rect) -> (usize, usize) {
        let column = Rect::from_x_y_ranges(area.x_range(), Rangef::EVERYTHING);
        let all = nav::controls(ctx, Pass::This, layer, column);
        flood_over(&all, area)
    }

    fn flood_all(ctx: &Context, area: Rect) -> (usize, usize) {
        let layers: Vec<egui::LayerId> = ctx.viewport(|v| v.this_pass.widgets.layer_ids().collect());
        let column = Rect::from_x_y_ranges(area.x_range(), Rangef::EVERYTHING);
        let mut all: Vec<(Id, Rect)> = Vec::new();
        for layer in layers {
            all.extend(nav::controls(ctx, Pass::This, layer, column));
        }
        flood_over(&all, area)
    }

    fn assert_all_reached(name: &str, (all, reached): (usize, usize)) {
        assert!(all >= 2, "{name}: only {all} controls laid out");
        assert_eq!(reached, all, "{name}: only {reached} of the {all} controls can be reached from the first");
    }

    const SCREEN: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1280.0, 900.0) };
    const BODY: Rect = Rect { min: pos2(72.0, 200.0), max: pos2(1194.0, 860.0) };

    fn crumb(ui: &mut Ui) {
        let rect = Rect::from_min_size(pos2(BODY.right() - 140.0, BODY.top() - 44.0), vec2(130.0, 24.0));
        ui.interact(rect, Id::new("scene-crumb"), Sense::CLICK);
    }

    fn list_scene(ctx: &Context, view: View) -> (usize, usize) {
        let mut counts = (0, 0);
        let output = ctx.run_ui(RawInput { screen_rect: Some(SCREEN), ..Default::default() }, |ui| {
            crumb(ui);
            panel::body(ui, BODY, "scene-list", |ui| {
                let counts = [(None, 3), (Some(ProjectType::Map), 1)];
                type_tabs(ui, None, &counts, None);
                ui.add_space(8.0);
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(vec2(210.0, 0.0), Layout::top_down(egui::Align::Min), |ui| {
                        group_heading(ui, "Contains");
                        option(ui, Id::new("scene-filter-boards"), "Boards", 2, false, false, false);
                        option(ui, Id::new("scene-filter-textures"), "Textures", 1, true, false, false);
                        inline_button(ui, "Show 2 more");
                        group_heading(ui, "On servers");
                        option(ui, Id::new("scene-filter-looks"), "Looks only", 3, false, true, false);
                    });
                    ui.add_space(20.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            let mut q = String::new();
                            let edit = egui::TextEdit::singleline(&mut q)
                                .id(ui.id().with("scene-search"))
                                .frame(egui::Frame::NONE);
                            let response = ui.add_sized(vec2(320.0, 30.0), edit);
                            crate::ui::nav::single_line(ui.ctx(), response.id);
                            ui.add_space(8.0);
                            let _ = dropdown(ui, "Sort", "Downloads");
                            ui.add_space(8.0);
                            let _ = view_switch(ui, view);
                        });
                        ui.add_space(6.0);
                        match view {
                            View::List => {
                                for i in 0..4 {
                                    row(ui, Id::new(("scene-row", i)), &an_entry(), None, &InstalledState::No);
                                }
                            }
                            View::Gallery => {
                                let cell = 250.0;
                                ui.with_layout(Layout::left_to_right(egui::Align::Min).with_main_wrap(true), |ui| {
                                    ui.spacing_mut().item_spacing = vec2(16.0, 16.0);
                                    for i in 0..4 {
                                        card(
                                            ui,
                                            Id::new(("scene-card", i)),
                                            &an_entry(),
                                            None,
                                            cell,
                                            &InstalledState::No,
                                        );
                                    }
                                });
                            }
                        }
                        ui.add_space(8.0);
                        let _ = pager(ui, 2, 5);
                    });
                });
            });
            counts = flood(ui.ctx(), ui.layer_id(), BODY);
        });
        output.drop_without_applying_deltas();
        counts
    }

    fn project_scene(ctx: &Context, tab: usize) -> (usize, usize) {
        let mut counts = (0, 0);
        let output = ctx.run_ui(RawInput { screen_rect: Some(SCREEN), ..Default::default() }, |ui| {
            crumb(ui);
            panel::body(ui, BODY, "scene-project", |ui| {
                let width = ui.available_width();
                ui.with_layout(Layout::right_to_left(egui::Align::Min), |ui| {
                    let _ = widgets::button(ui, "Install v1.0.0", Kind::Primary, true);
                    let _ = widgets::button(ui, "Beta v1.1.0", Kind::Plain, true);
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                    for label in ["Overview", "Gallery", "Versions", "Changelog"] {
                        let style = Style::new(Face::Title, size::WIDGET + 1.0, theme::TEXT_DIM);
                        let galley = text::layout(ui.painter(), label, &style, Fit::Free);
                        let w = text::width(&galley, &style) + 20.0;
                        let (rect, response) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
                        let _ = text::paint(ui.painter(), pos2(rect.left() + 10.0, rect.bottom() - 9.0), galley);
                        focus_frame(ui, rect, &response);
                    }
                });
                ui.add_space(8.0);
                let body_w = width - 300.0;
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.allocate_ui_with_layout(vec2(body_w, 0.0), Layout::top_down(egui::Align::Min), |ui| match tab {
                        0 => {
                            let runs = [Run {
                                text: "open an issue".to_string(),
                                format: crate::markdown::Format::default(),
                                link: Some("https://example.com".to_string()),
                            }];
                            let _ = inline(ui, &runs, size::WIDGET, body_w - 8.0);
                        }
                        1 => {
                            let cell = ((body_w - 16.0) / 2.0).floor();
                            ui.with_layout(Layout::left_to_right(egui::Align::Min).with_main_wrap(true), |ui| {
                                ui.spacing_mut().item_spacing = vec2(16.0, 18.0);
                                for i in 0..3 {
                                    ui.allocate_ui_with_layout(
                                        vec2(cell, 0.0),
                                        Layout::top_down(egui::Align::Min),
                                        |ui| {
                                            let (rect, response) = ui.allocate_exact_size(
                                                vec2(cell, (cell * 9.0 / 16.0).floor()),
                                                Sense::click(),
                                            );
                                            focus_frame(ui, rect, &response);
                                            ui.label(format!("Sam, picture {}", i + 1));
                                        },
                                    );
                                }
                            });
                        }
                        2 => {
                            for _ in 0..3 {
                                let (rect, response) = ui.allocate_exact_size(vec2(body_w, 30.0), Sense::click());
                                focus_frame(ui, rect, &response);
                            }
                        }
                        _ => {
                            for _ in 0..2 {
                                let (rect, response) = ui.allocate_exact_size(vec2(120.0, 22.0), Sense::click());
                                focus_frame(ui, rect, &response);
                            }
                        }
                    });
                    ui.add_space(20.0);
                    ui.allocate_ui_with_layout(vec2(280.0, 0.0), Layout::top_down(egui::Align::Min), |ui| {
                        fact(ui, "Script API level", "1");
                        fact(ui, "Checked with", "Project Avalanche v0.4.0");
                        link_row(ui, "Source", Some("https://example.com"), false);
                        link_row(ui, "Issues", Some("https://example.com"), false);
                        fact(ui, "Licence", "MIT");
                    });
                });
            });
            counts = flood(ui.ctx(), ui.layer_id(), BODY);
        });
        output.drop_without_applying_deltas();
        counts
    }

    fn lightbox_scene(ctx: &Context) -> (usize, usize) {
        let mut counts = (0, 0);
        for pass in 0..2 {
            let output = ctx.run_ui(RawInput { screen_rect: Some(SCREEN), ..Default::default() }, |ui| {
                let frame = egui::Frame::new()
                    .fill(theme::NIGHT)
                    .stroke(egui::Stroke::new(1.0, theme::LINE))
                    .inner_margin(12.0);
                let _modal = egui::Modal::new(Id::new("scene-lightbox")).frame(frame).show(ui.ctx(), |ui| {
                    ui.set_width(880.0);
                    ui.horizontal(|ui| {
                        ui.label("1 of 12");
                        ui.label("Sam, picture 1");
                        ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                            let _ = widgets::button(ui, "Close", Kind::Plain, true);
                            let _ = widgets::button(ui, "Open in browser", Kind::Plain, true);
                        });
                    });
                    ui.horizontal(|ui| {
                        let _ = widgets::button(ui, "‹ Previous", Kind::Plain, true);
                        let _ = widgets::button(ui, "Next ›", Kind::Plain, true);
                    });
                });
                if pass == 1 {
                    counts = flood_all(ui.ctx(), Rect::EVERYTHING);
                }
            });
            output.drop_without_applying_deltas();
        }
        counts
    }

    #[test]
    fn an_installed_projects_channel_line_reads_its_label_before_the_button() {
        let ctx = Context::default();
        theme::install(&ctx);
        let column = Rect::from_min_size(pos2(400.0, 100.0), vec2(250.0, 120.0));
        let (mut label, mut button) = (Rect::NOTHING, Rect::NOTHING);
        let output = ctx.run_ui(RawInput { screen_rect: Some(SCREEN), ..Default::default() }, |ui| {
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(column).layout(Layout::top_down(egui::Align::Max)),
                |ui| {
                    ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;
                        button = inline_button_response(ui, "Release").rect;
                        label = ui.label(RichText::new("Updates follow").color(theme::TEXT_DIM)).rect;
                    });
                },
            );
        });
        output.drop_without_applying_deltas();
        assert!(label.right() <= button.left() - 10.0, "the label {label:?} is clear of the button {button:?}");
        assert!(label.left() < button.left(), "the label reads before the button: {label:?} {button:?}");
        assert!(
            (button.right() - column.right()).abs() <= 1.0,
            "the button at the column's edge: {button:?} vs {column:?}"
        );
    }

    fn row_texts(galley: &Galley) -> Vec<String> {
        galley.rows.iter().map(|row| row.row.glyphs.iter().map(|g| g.chr).collect::<String>()).collect()
    }

    #[test]
    fn a_summary_wraps_at_words_unless_a_word_is_wider_than_its_box() {
        let ctx = Context::default();
        theme::install(&ctx);
        let style = Style::new(Face::Text, size::WIDGET, theme::TEXT_SOFT).leading(18.0);
        let mut texts = Vec::new();
        let mut broken = Vec::new();
        let output = ctx.run_ui(RawInput { screen_rect: Some(SCREEN), ..Default::default() }, |ui| {
            let galley = rows(
                ui.painter(),
                "Elise's first board in neon green, and a trick counter on the screen while you ride.",
                &style,
                200.0,
                8,
            );
            texts = row_texts(&galley);
            broken = row_texts(&rows(ui.painter(), "supercalifragilisticexpialidocious", &style, 80.0, 8));
        });
        output.drop_without_applying_deltas();
        assert!(texts.len() > 1, "the summary did not wrap: {texts:?}");
        for word in ["board", "counter", "screen"] {
            assert!(texts.iter().any(|row| row.contains(word)), "{word:?} was split across rows: {texts:?}");
        }
        assert!(broken.len() > 1, "a word wider than its box is broken: {broken:?}");
        assert!(broken.iter().any(|row| row.contains("supercali")), "the long word is laid out: {broken:?}");
    }

    #[test]
    fn every_control_of_the_pages_is_reachable_from_the_first() {
        let ctx = Context::default();
        theme::install(&ctx);
        for view in [View::List, View::Gallery] {
            assert_all_reached(&format!("the list, {view:?}"), list_scene(&ctx, view));
        }
        for (tab, name) in [(0, "Overview"), (1, "Gallery"), (2, "Versions"), (3, "Changelog")] {
            assert_all_reached(&format!("a project's page, {name}"), project_scene(&ctx, tab));
        }
        assert_all_reached("the large picture view", lightbox_scene(&ctx));
    }
}
