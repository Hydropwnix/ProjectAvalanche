use eframe::egui::{self, Color32, Id, Rect, Ui, pos2, vec2};

use super::css::{self, Block, Type};
use super::parts;
use super::settings::controls;
use super::settings::table::Button;
use super::style::{self as st, FG, FG_2, LINE_2, SURFACE};

// PORT(choice): the approved mockup's dialog, styles.css `.dialog` (480 wide in the middle of the window, --surface, a
// 1 px --line-2 border, r 10, padding 24, the shadow 0 30 80 rgba(0,0,0,.6); its title 18 px Geist 500 --fg and 10
// below it, its text 14 px / 1.55 --fg-2, the buttons 18 below at the right end, 8 apart) over `.scrim`
// (rgba(3,5,7,.6) on the whole window). The console had no launcher.
// PORT(choice): a dialog's text keeps its line breaks (CSS `white-space: pre-line`): the launcher's questions are
// written in lines (an install from the index: each package, then its facts, a blank line, the total), which the
// mockup's one-paragraph `.dialog p` would run together; a blank line is one line of the text's height. The console had
// no launcher.
const WIDTH: f32 = 480.0;
const PAD: f32 = 24.0;
const TITLE: Type = Type::sans(500, 18.0);
const TITLE_BELOW: f32 = 10.0;
pub const TEXT: Type = Type::sans(400, 14.0).line(21.7);
const ACTS_TOP: f32 = 18.0;
const ACTS_GAP: f32 = 8.0;
pub const SCRIM: Color32 = Color32::from_rgba_premultiplied(2, 3, 4, 153);
pub const GAP: f32 = 16.0;

pub const INNER_W: f32 = WIDTH - 2.0 - 2.0 * PAD;

pub struct Out<R> {
    pub clicked: Option<usize>,
    pub closed: bool,
    pub inner: R,
}

pub fn show<R>(
    ctx: &egui::Context,
    id: Id,
    title: &str,
    text: &str,
    buttons: &[(Button, Id)],
    content: impl FnOnce(&mut Ui, f32) -> R,
) -> Out<R> {
    show_wide(ctx, id, WIDTH, (title, text), buttons, content)
}

pub fn show_wide<R>(
    ctx: &egui::Context,
    id: Id,
    width: f32,
    (title, text): (&str, &str),
    buttons: &[(Button, Id)],
    content: impl FnOnce(&mut Ui, f32) -> R,
) -> Out<R> {
    let inner_w = width - 2.0 - 2.0 * PAD;
    let shadow = egui::epaint::Shadow { offset: [0, 30], blur: 160, spread: 0, color: Color32::from_black_alpha(153) };
    let frame = egui::Frame::new()
        .fill(SURFACE)
        .stroke(egui::Stroke::new(1.0, LINE_2))
        .corner_radius(st::R)
        .inner_margin(PAD)
        .shadow(shadow);
    let window = super::frame::Frame::of(ctx).inner;
    let modal = egui::Modal::new(id).frame(egui::Frame::NONE).backdrop_color(Color32::TRANSPARENT).show(ctx, |ui| {
        ui.painter().with_clip_rect(window).rect_filled(window, 0.0, SCRIM);
        frame.show(ui, |ui| body(ui, ctx, inner_w, (title, text), buttons, content)).inner
    });
    css::record(ctx, css::Element::area("scrim", window).with_look(&css::Look::fill(SCRIM)));
    let look = css::Look::fill(SURFACE).border(1.0, LINE_2).radius(st::R);
    css::record(ctx, css::Element::area("dialog", modal.response.rect).with_look(&look));
    let closed = modal.should_close();
    let (clicked, inner) = modal.inner;
    Out { clicked, closed, inner }
}

fn body<R>(
    ui: &mut Ui,
    ctx: &egui::Context,
    inner_w: f32,
    (title, text): (&str, &str),
    buttons: &[(Button, Id)],
    content: impl FnOnce(&mut Ui, f32) -> R,
) -> (Option<usize>, R) {
    ui.set_width(inner_w);
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let painter = ui.painter().clone();
    let title_h = css::line_height(ctx, title, &TITLE);
    let (r, _) = ui.allocate_exact_size(vec2(inner_w, title_h), egui::Sense::hover());
    css::text_block(&painter, "dialog.h3", r.min, inner_w, &super::widgets::shown(title), &TITLE, FG);
    ui.add_space(TITLE_BELOW);
    let shown = super::widgets::shown(text);
    if !shown.is_empty() {
        for line in shown.split('\n') {
            let h = match line.trim().is_empty() {
                true => css::paragraph_height(ctx, "x", &TEXT, inner_w, None),
                false => css::paragraph_height(ctx, line, &TEXT, inner_w, None),
            };
            let (r, _) = ui.allocate_exact_size(vec2(inner_w, h), egui::Sense::hover());
            let block = Block { at: r.min, width: inner_w, max_lines: None };
            css::paragraph(&painter, "dialog.p", block, line, &TEXT, FG_2);
        }
    }
    let room =
        ctx.content_rect().height() - 2.0 * (GAP + PAD + 1.0) - ui.min_rect().height() - ACTS_TOP - controls::BTN_H;
    let inner = content(ui, room.max(controls::BTN_H));
    ui.add_space(ACTS_TOP);
    let (row, _) = ui.allocate_exact_size(vec2(inner_w, controls::BTN_H), egui::Sense::hover());
    let widths: Vec<f32> = buttons.iter().map(|(b, _)| parts::button_w(ctx, &b.label)).collect();
    let mut x = row.max.x - widths.iter().sum::<f32>() - ACTS_GAP * widths.len().saturating_sub(1) as f32;
    let mut clicked = None;
    for (i, ((b, bid), w)) in buttons.iter().zip(&widths).enumerate() {
        let r = Rect::from_min_size(pos2(x, row.min.y), vec2(*w, controls::BTN_H));
        if controls::button(ui, *bid, r, b) {
            clicked = Some(i);
        }
        x += w + ACTS_GAP;
    }
    css::record(ctx, css::Element::area("dialog.acts", row));
    (clicked, inner)
}

// PORT(choice): what a dialog's question needs between its text and its buttons, in the approved mockup's parts: a
// choice is a `.field` row (at least 52 high under a 1 px --line, its label 14 px --fg and its `.switch` at the right;
// dim and taking nothing when it cannot be changed), a line 13 px / 1.5 (--fg-2, a warning --gold) 10 under what is
// above it, a path in 12 px Geist Mono --fg-3, buttons a `.toolbar` of `.btn`s 8 apart 12 under what is above. The
// mockup's one dialog has none of them. The console had no launcher.
const ROW_H: f32 = 52.0;
const ROW_LABEL: Type = Type::sans(400, 14.0);
pub const LINE: Type = Type::sans(400, 13.0).line(19.5);
const LINE_TOP: f32 = 10.0;
const PATH: Type = Type::mono(400, 12.0).line(18.0);
const BUTTONS_TOP: f32 = 12.0;

pub fn switch_row(ui: &mut Ui, id: Id, label: &str, on: &mut bool, enabled: bool) -> egui::Response {
    let ctx = ui.ctx().clone();
    let width = ui.available_width();
    let text_w = width - controls::SWITCH.x - 16.0;
    let label = super::widgets::shown(label);
    let h = ROW_H.max(1.0 + css::paragraph_height(&ctx, &label, &ROW_LABEL, text_w, None) + 16.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, h), egui::Sense::hover());
    let response = ui.interact(rect, id, if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let flip = enabled
        && (response.clicked()
            || (response.has_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space))));
    if flip {
        response.request_focus();
        *on = !*on;
    }
    let painter = ui.painter().clone();
    painter.hline(rect.x_range(), rect.min.y + 0.5, egui::Stroke::new(1.0, st::LINE));
    if enabled && (response.hovered() || response.has_focus()) {
        painter.rect_filled(rect.shrink2(vec2(0.0, 1.0)).translate(vec2(0.0, 0.5)), 0.0, st::SURFACE_2);
    }
    let body = Rect::from_min_max(pos2(rect.min.x, rect.min.y + 1.0), rect.max);
    let text_h = css::paragraph_height(&ctx, &label, &ROW_LABEL, text_w, None);
    let at = pos2(body.min.x, body.center().y - text_h / 2.0);
    let colour = if enabled { FG } else { st::FG_3 };
    css::paragraph(&painter, "dialog.row.l", Block { at, width: text_w, max_lines: None }, &label, &ROW_LABEL, colour);
    let s = Rect::from_min_size(
        pos2(body.max.x - controls::SWITCH.x, body.center().y - controls::SWITCH.y / 2.0),
        controls::SWITCH,
    );
    ui.scope(|ui| {
        if !enabled {
            ui.disable();
        }
        controls::draw(ui, id.with("switch"), s, &super::settings::table::Control::Switch(*on));
    });
    response
}

pub fn line(ui: &mut Ui, text: &str, warn: bool) {
    let ctx = ui.ctx().clone();
    let width = ui.available_width();
    let text = super::widgets::shown(text);
    ui.add_space(LINE_TOP);
    let h = css::paragraph_height(&ctx, &text, &LINE, width, None);
    let (r, _) = ui.allocate_exact_size(vec2(width, h), egui::Sense::hover());
    let colour = if warn { st::GOLD } else { FG_2 };
    css::paragraph(ui.painter(), "dialog.line", Block { at: r.min, width, max_lines: None }, &text, &LINE, colour);
}

pub fn path(ui: &mut Ui, path: &std::path::Path) {
    let ctx = ui.ctx().clone();
    let width = ui.available_width();
    let text = super::widgets::shown(&path.display().to_string());
    ui.add_space(LINE_TOP);
    let h = css::paragraph_height(&ctx, &text, &PATH, width, None);
    let (r, _) = ui.allocate_exact_size(vec2(width, h), egui::Sense::hover());
    css::paragraph(ui.painter(), "dialog.path", Block { at: r.min, width, max_lines: None }, &text, &PATH, st::FG_3);
}

pub fn buttons(ui: &mut Ui, id: Id, buttons: &[Button]) -> Option<usize> {
    let ctx = ui.ctx().clone();
    ui.add_space(BUTTONS_TOP);
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), controls::BTN_H), egui::Sense::hover());
    let mut x = row.min.x;
    let mut clicked = None;
    for (i, b) in buttons.iter().enumerate() {
        let w = parts::button_w(&ctx, &b.label);
        if controls::button(ui, id.with(i), Rect::from_min_size(pos2(x, row.min.y), vec2(w, controls::BTN_H)), b) {
            clicked = Some(i);
        }
        x += w + ACTS_GAP;
    }
    clicked
}

// PORT(choice): a part of a question shown on demand as the approved mockup's `.disclose` (13 px --fg-2, "▸" shut and
// "▾" open, --fg under the pointer or the keys' focus) 10 under what is above it. The console had no launcher.
const DISCLOSE: Type = Type::sans(400, 13.0);

pub fn disclosure(ui: &mut Ui, id: Id, label: &str) -> (egui::Response, bool) {
    let ctx = ui.ctx().clone();
    let open_id = id.with("open");
    let mut open = ctx.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
    let words = format!("{} {label}", if open { "\u{25be}" } else { "\u{25b8}" });
    ui.add_space(LINE_TOP);
    let line = css::line_height(&ctx, &words, &DISCLOSE);
    let (r, _) = ui.allocate_exact_size(vec2(css::width(&ctx, &words, &DISCLOSE), line), egui::Sense::hover());
    let response = ui.interact(r, id, egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let keys = response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space));
    if response.clicked() || keys {
        response.request_focus();
        open = !open;
        ctx.data_mut(|d| d.insert_temp(open_id, open));
    }
    let colour = if response.hovered() || response.has_focus() { FG } else { FG_2 };
    css::text(ui.painter(), "dialog.disclose", r.min, &words, &DISCLOSE, colour);
    (response, open)
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Context, Id, RawInput, Rect, pos2, vec2};

    use crate::ui::{css, theme};

    #[test]
    fn a_dialogs_text_keeps_its_line_breaks() {
        let ctx = Context::default();
        theme::install(&ctx);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0));
        let mut elements = Vec::new();
        for _ in 0..3 {
            css::start_dump(&ctx);
            let input = RawInput { screen_rect: Some(screen), ..Default::default() };
            let output = ctx.run_ui(input, |ui| {
                css::begin_frame(ui.ctx());
                super::show(ui.ctx(), Id::new("dialog"), "Install it?", "one\n  two\n\nthree", &[], |_, _| ());
                elements = css::dumped(ui.ctx(), pos2(0.0, 0.0));
            });
            output.drop_without_applying_deltas();
        }
        let lines: Vec<_> = elements.iter().filter(|e| e.path == "dialog.p").collect();
        let texts: Vec<_> = lines.iter().map(|e| e.text.as_deref().unwrap_or("").trim()).collect();
        assert_eq!(texts, ["one", "two", "", "three"], "{lines:?}");
        let line = super::TEXT.line.unwrap_or(21.7);
        assert!((lines[3].y - lines[0].y - 3.0 * line).abs() < 1.0, "a blank line is one line high: {lines:?}");
    }
}
