use eframe::egui::{self, Id, Order, Rect, Ui, pos2, vec2};

use super::css::{self, Block, Type};
use super::frame::Frame;
use super::parts;
use super::settings::controls;
use super::settings::scroll;
use super::settings::table::Button;
use super::style::{self as st, BG_2, CYAN, FG, FG_2, FG_3, GOLD, LINE_2, SURFACE_3};

// PORT(choice): the approved mockup's drawer, styles.css `.drawer` (440 wide at the window's right, top to bottom,
// --bg-2, a 1 px --line-2 border on its left, padding 28, its content scrolling; sliding in over 220 ms with the
// mockup's ease, at once under Reduce motion) over `.scrim` (rgba(3,5,7,.6) on the whole window; a click on it closes
// the drawer, as Esc does): its `.label` (500 11 px Geist Mono, .09em, upper case, --fg-3), its h2 (26 px Geist 400,
// 6 above and 4 below), the notes as a list (14 px / 1.6 --fg-2, 18 in, 14 above and below; a note's lead before its
// first ": " 500 --fg), the paragraph (13 px / 1.5 --fg-2), the buttons 18 below it 8 apart, the link 13 px --cyan 16
// below them on a line of its own (`display: block`: the whole line takes the click). The console had no launcher.
const WIDTH: f32 = 440.0;
const PAD: f32 = 28.0;
const SLIDE_S: f32 = 0.220;
const LABEL: Type = Type::mono(500, 11.0).spacing(0.99).upper();
const H2: Type = Type::sans(400, 26.0);
const H2_TOP: f32 = 6.0;
const H2_BELOW: f32 = 4.0;
const LIST: Type = Type::sans(400, 14.0).line(22.4);
const LIST_IN: f32 = 18.0;
const LIST_GAP: f32 = 14.0;
const P: Type = Type::sans(400, 13.0).line(19.5);
const BUTTONS_TOP: f32 = 18.0;
const BUTTON_GAP: f32 = 8.0;
const LINK: Type = Type::sans(400, 13.0);
const LINK_TOP: f32 = 16.0;
const LEAD_MAX_CHARS: usize = 24;

// PORT(choice): a list item's marker as Chrome draws `list-style: disc` for 14 px Geist: a filled --fg-2 circle 5 px
// across, its centre 12.6 left of the item's text and on its first line's middle. The console had no launcher.
const DISC: f32 = 5.0;
const DISC_LEFT: f32 = 12.6;

// PORT(choice): what the mockup's drawer lacks drawn in its parts: an update's progress as the settings slider's bar
// (4 high, r 2, --surface-3 filled --cyan) 14 under the paragraph; a warning as a paragraph in --gold. The console had
// no launcher.
const BAR_H: f32 = 4.0;
const BAR_GAP: f32 = 14.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    Item(String),
    Para(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawer {
    pub label: String,
    pub title: String,
    pub notes: Vec<Note>,
    pub lines: Vec<(String, bool)>,
    pub progress: Option<f32>,
    pub buttons: Vec<Button>,
    pub link: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Out {
    pub clicked: Option<usize>,
    pub link: bool,
    pub closed: bool,
}

pub fn notes(text: &str) -> Vec<Note> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| match l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")) {
            Some(item) => Note::Item(item.trim().to_owned()),
            None => Note::Para(l.to_owned()),
        })
        .collect()
}

fn lead(item: &str) -> (&str, &str) {
    match item.find(": ") {
        Some(i) if item[..i].chars().count() <= LEAD_MAX_CHARS => (&item[..=i], &item[i + 1..]),
        _ => ("", item),
    }
}

fn pieces(item: &str) -> [css::Piece<'_>; 2] {
    let (lead, rest) = lead(item);
    [parts::piece(lead, LIST.weight(500), FG, Some("li.b")), parts::piece(rest, LIST, FG_2, None)]
}

fn content_h(ctx: &egui::Context, d: &Drawer, width: f32) -> f32 {
    let mut h = css::line_height(ctx, &d.label, &LABEL) + H2_TOP + css::line_height(ctx, &d.title, &H2) + H2_BELOW;
    let list_w = width - LIST_IN;
    let notes: f32 = d
        .notes
        .iter()
        .map(|n| match n {
            Note::Item(t) => css::rich_height(ctx, &pieces(t), list_w, LIST.line_height()),
            Note::Para(t) => css::paragraph_height(ctx, t, &LIST, width, None),
        })
        .sum();
    h += LIST_GAP + notes + LIST_GAP;
    h += d.lines.iter().map(|(t, _)| css::paragraph_height(ctx, t, &P, width, None)).sum::<f32>();
    if d.progress.is_some() {
        h += BAR_GAP + BAR_H;
    }
    if !d.buttons.is_empty() {
        h += BUTTONS_TOP + controls::BTN_H;
    }
    if let Some(link) = &d.link {
        h += LINK_TOP + css::line_height(ctx, link, &LINK);
    }
    h
}

pub fn show(ctx: &egui::Context, f: &Frame, d: &Drawer, open: bool) -> Out {
    let secs = if st::reduced(ctx) { 0.0 } else { SLIDE_S };
    let t = ctx.animate_bool_with_time_and_easing(Id::new("update drawer slide"), open, secs, st::ease);
    let mut out = Out::default();
    if t <= 0.0 && !open {
        return out;
    }
    let area = egui::Area::new(Id::new("update drawer")).order(Order::Foreground).fixed_pos(f.inner.min);
    area.show(ctx, |ui| {
        ui.set_min_size(f.inner.size());
        let painter = ui.painter().clone().with_clip_rect(f.inner);
        if open {
            painter.rect_filled(f.inner, 0.0, super::dialog::SCRIM);
            css::record(ctx, css::Element::area("scrim", f.inner).with_look(&css::Look::fill(super::dialog::SCRIM)));
        }
        let x = f.inner.max.x - WIDTH * t;
        let rect = Rect::from_min_size(pos2(x, f.inner.min.y), vec2(WIDTH, f.inner.height()));
        painter.rect_filled(rect, 0.0, BG_2);
        painter.vline(rect.min.x + 0.5, rect.y_range(), egui::Stroke::new(1.0, LINE_2));
        css::record(ctx, css::Element::area("drawer", rect).with_look(&css::Look::fill(BG_2)));
        let scrim = ui.interact(f.inner, Id::new("update drawer scrim"), egui::Sense::click());
        let inside = ui.interact(rect, Id::new("update drawer box"), egui::Sense::click());
        let outside = scrim.clicked() && !inside.hovered();
        let inner = Rect::from_min_max(
            pos2(rect.min.x + 1.0 + PAD, rect.min.y + PAD),
            pos2(rect.max.x - PAD, rect.max.y - PAD),
        );
        let first = content_h(ctx, d, inner.width());
        let width = scroll::content_width(inner.width(), inner.height(), first);
        let total = if width == inner.width() { first } else { content_h(ctx, d, width) };
        scroll::show(ui, "update drawer", inner, total, None::<scroll::Jump>, |ui, origin| {
            let since = crate::ui::panel::widgets_so_far(ui);
            content(ui, origin, width, d, &mut out);
            crate::ui::panel::keep_focus_in_view(ui, since);
        });
        let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
        out.closed |= open && (outside || esc);
    });
    out
}

fn content(ui: &mut Ui, origin: egui::Pos2, width: f32, d: &Drawer, out: &mut Out) {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let x = origin.x;
    let mut y = origin.y;
    css::text_block(&painter, "drawer.label", pos2(x, y), width, &d.label, &LABEL, FG_3);
    y += css::line_height(&ctx, &d.label, &LABEL) + H2_TOP;
    let block = |y: f32, w: f32| Block { at: pos2(x, y), width: w, max_lines: None };
    css::text_block(&painter, "drawer.h2", pos2(x, y), width, &d.title, &H2, FG);
    y += css::line_height(&ctx, &d.title, &H2) + H2_BELOW + LIST_GAP;
    let list_top = y;
    for note in &d.notes {
        match note {
            Note::Item(t) => {
                let p = pieces(t);
                let at = pos2(x + LIST_IN, y);
                let (r, _) = css::rich(
                    &painter,
                    Block { at, width: width - LIST_IN, max_lines: None },
                    &p,
                    &LIST,
                    LIST.line_height(),
                );
                let centre = pos2(at.x - DISC_LEFT, y + LIST.line_height() / 2.0);
                painter.circle_filled(centre, DISC / 2.0, FG_2);
                css::record(&ctx, css::Element::text("li", r, lead(t).1.trim(), &LIST, FG_2));
                y += css::rich_height(&ctx, &p, width - LIST_IN, LIST.line_height());
            }
            Note::Para(t) => {
                y = css::paragraph(&painter, "drawer.note", block(y, width), t, &LIST, FG_2).max.y;
            }
        }
    }
    if !d.notes.is_empty() {
        css::record(
            &ctx,
            css::Element::area("drawer.ul", Rect::from_min_size(pos2(x, list_top), vec2(width, y - list_top))),
        );
    }
    y += LIST_GAP;
    for (text, warn) in &d.lines {
        let colour = if *warn { GOLD } else { FG_2 };
        y = css::paragraph(&painter, "drawer.p", block(y, width), text, &P, colour).max.y;
    }
    if let Some(fraction) = d.progress {
        y += BAR_GAP;
        let bar = Rect::from_min_size(pos2(x, y), vec2(width, BAR_H));
        css::fill_box(&painter, bar, css::Look::fill(SURFACE_3).radius(BAR_H / 2.0));
        let fill = Rect::from_min_size(bar.min, vec2(width * fraction.clamp(0.0, 1.0), BAR_H));
        if fill.width() > 0.0 {
            css::fill_box(&painter, fill, css::Look::fill(CYAN).radius(BAR_H / 2.0));
        }
        css::record(&ctx, css::Element::area("drawer.bar", bar));
        y += BAR_H;
    }
    if !d.buttons.is_empty() {
        y += BUTTONS_TOP;
        css::record(
            &ctx,
            css::Element::area("drawer.acts", Rect::from_min_size(pos2(x, y), vec2(width, controls::BTN_H))),
        );
        let mut bx = x;
        for (i, b) in d.buttons.iter().enumerate() {
            let w = parts::button_w(&ctx, &b.label);
            if controls::button(
                ui,
                Id::new(("drawer button", i)),
                Rect::from_min_size(pos2(bx, y), vec2(w, controls::BTN_H)),
                b,
            ) {
                out.clicked = Some(i);
            }
            bx += w + BUTTON_GAP;
        }
        y += controls::BTN_H;
    }
    if let Some(link) = &d.link {
        y += LINK_TOP;
        let r = Rect::from_min_size(pos2(x, y), vec2(width, css::line_height(&ctx, link, &LINK)));
        out.link = parts::link_block(ui, "drawer.link", r, link, &LINK);
    }
}
