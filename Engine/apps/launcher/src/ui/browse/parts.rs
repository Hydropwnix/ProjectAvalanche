use eframe::egui::{self, Id, Pos2, Rect, Ui, pos2, vec2};

use crate::ui::css::{self, Block, Look, Type};
use crate::ui::parts::{self as page_parts, Picture};
use crate::ui::settings::controls;
use crate::ui::settings::page as side;
use crate::ui::settings::table::{Button, Control, Input};
use crate::ui::shell::{self, Anchor, Opt};
use crate::ui::style::{self as st, CYAN, FG, FG_2, FG_3, LINE, LINE_2};

pub fn line(text: &str, max: usize) -> String {
    crate::content_screen::shown(text, max)
}

// PORT(choice): a filter's count in the `.nav` count's place and type (mono 11, --cyan), --fg-3 when no entry would
// be left (the website dims a nought count; the mockup's counts are the search's and never nought). The console had
// no launcher.
pub fn side_nav(ui: &mut Ui, id: Id, r: Rect, label: &str, on: bool, count: Option<usize>) -> egui::Response {
    let count = count.map(|n| (crate::mods_entries::fmt_count(n as u64), if n == 0 { FG_3 } else { CYAN }));
    side::nav_item(ui, id, r, label, on, count)
}

pub const LINK: Type = Type::sans(400, 13.0);
pub const P: Type = Type::sans(400, 13.0).line(19.5);

pub fn link(ui: &mut Ui, path: &str, at: Pos2, text: &str) -> (Rect, bool) {
    let ctx = ui.ctx().clone();
    let r = Rect::from_min_size(at, vec2(css::width(&ctx, text, &LINK), css::line_height(&ctx, text, &LINK)));
    let clicked = page_parts::link_at(ui, path, r, text, &LINK);
    (r, clicked)
}

pub fn buttons_w(ctx: &egui::Context, buttons: &[Button]) -> f32 {
    controls::width(ctx, &Control::Buttons(buttons.to_vec()))
}

pub fn buttons(ui: &mut Ui, id: Id, at: Pos2, buttons: &[Button]) -> Option<usize> {
    let rect = Rect::from_min_size(at, vec2(buttons_w(ui.ctx(), buttons), controls::BTN_H));
    match controls::draw(ui, id, rect, &Control::Buttons(buttons.to_vec())).input {
        Some(Input::Press(i)) => Some(i),
        _ => None,
    }
}

fn seg_control(options: &[&str], on: Option<usize>) -> Control {
    Control::Segments { options: options.iter().map(|o| ((*o).to_owned(), true)).collect(), on }
}

pub fn seg_w(ctx: &egui::Context, options: &[&str]) -> f32 {
    controls::width(ctx, &seg_control(options, None))
}

pub fn seg(ui: &mut Ui, id: Id, at: Pos2, options: &[&str], on: Option<usize>) -> Option<usize> {
    let control = seg_control(options, on);
    let size = vec2(controls::width(ui.ctx(), &control), controls::height(ui.ctx(), &control));
    match controls::draw(ui, id, Rect::from_min_size(at, size), &control).input {
        Some(Input::Pick(i)) if Some(i) != on => Some(i),
        _ => None,
    }
}

fn select_control(shown: &str, options: &[String], on: Option<usize>) -> Control {
    Control::Select { shown: shown.to_owned(), options: options.to_vec(), on }
}

pub fn select_size(ctx: &egui::Context, shown: &str) -> egui::Vec2 {
    let control = select_control(shown, &[], None);
    vec2(controls::width(ctx, &control), controls::height(ctx, &control))
}

// PORT(choice): a dropdown's list as the Settings page opens one (the shell's `.pop` of `.opt`s, 6 under the box and as
// wide, the value now ticked, at most 400 high); the mockup draws only the closed box. The console had no launcher.
const LIST_GAP: f32 = 6.0;
const LIST_MAX_H: f32 = 400.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListState {
    pub open: bool,
    pub opened: bool,
}

pub fn select(
    ui: &mut Ui,
    id: Id,
    at: Pos2,
    (shown, options, on): (&str, &[String], Option<usize>),
    state: &mut ListState,
) -> Option<usize> {
    let ctx = ui.ctx().clone();
    let rect = Rect::from_min_size(at, select_size(&ctx, shown));
    if controls::draw(ui, id, rect, &select_control(shown, options, on)).list {
        *state = ListState { open: !state.open, opened: !state.open };
    }
    if !state.open {
        return None;
    }
    let opts: Vec<Opt> = options.iter().enumerate().map(|(i, o)| Opt::new(o.clone()).ticked(on == Some(i))).collect();
    let fit = shell::Fit {
        anchor: Anchor::TopLeft(pos2(rect.min.x, rect.max.y + LIST_GAP)),
        width: rect.width(),
        max_h: LIST_MAX_H,
        show: if state.opened { on } else { None },
    };
    let (chosen, closed) = shell::popover_in(ui, &format!("{id:?} list"), fit, &opts, rect);
    state.opened = false;
    if chosen.is_some() || closed {
        state.open = false;
        ctx.memory_mut(|m| m.request_focus(id));
    }
    chosen
}

fn pager_buttons(page: usize, pages: usize) -> Vec<(Button, Option<usize>)> {
    let mut out = vec![(Button::new("\u{2039} Previous").enabled(page > 1), Some(page.saturating_sub(1)))];
    for item in crate::mods_entries::page_list(page, pages) {
        match item {
            crate::mods_entries::PageItem::Number(n) => {
                let b = Button::new(n.to_string());
                out.push((if n == page { b.primary() } else { b }, (n != page).then_some(n)));
            }
            crate::mods_entries::PageItem::Gap => out.push((Button::new("\u{2026}").enabled(false), None)),
        }
    }
    out.push((Button::new("Next \u{203a}").enabled(page < pages), Some(page + 1)));
    out
}

// PORT(choice): the list's pager as a toolbar of `.btn`s 8 apart (‹ Previous, the pages with the open one
// `.btn.primary`, Next ›), 16 under the list; the mockup has no list long enough for pages. The console had no
// launcher.
pub const PAGER_TOP: f32 = 16.0;

pub fn pager(ui: &mut Ui, at: Pos2, page: usize, pages: usize) -> Option<usize> {
    if pages <= 1 {
        return None;
    }
    let all = pager_buttons(page, pages);
    let b: Vec<Button> = all.iter().map(|(b, _)| b.clone()).collect();
    let i = buttons(ui, Id::new("mods pager"), at, &b)?;
    all[i].1.filter(|n| (1..=pages).contains(n))
}

// PORT(choice): the gallery's entries as the approved mockup's news `.card` (styles.css, as the Play page draws it):
// 420 wide, --card inside a 1 px --line-2 border (cyan-tinted under the pointer) r 10, the picture 21:9 over the
// body (padding 14 18 16): the kind line (mono 500 11, .09em, upper case: the type --cyan, the installed state 10
// after it, an update --gold), 6 below it the title (500 17 px / 22.1, --fg) and 6 below that the summary (13 px /
// 19.5, --fg-2), each at most two lines; the cards 16 apart, as many as fit across. The mockup has no gallery of
// mods. The console had no launcher.
pub const CARD_W: f32 = 420.0;
pub const CARD_GAP: f32 = 16.0;
const CARD_PAD: [f32; 3] = [14.0, 18.0, 16.0];
const CARD_KIND: Type = Type::mono(500, 11.0).spacing(0.99).upper();
const CARD_H3: Type = Type::sans(500, 17.0).line(22.1);
const CARD_P: Type = Type::sans(400, 13.0).line(19.5);
const CARD_GAP_IN: f32 = 6.0;
const CARD_LINES: usize = 2;

pub struct CardText<'a> {
    pub kind: &'a str,
    pub state: &'a str,
    pub update: bool,
    pub title: &'a str,
    pub summary: &'a str,
    pub picture: Option<Picture>,
    pub tile: &'a str,
}

fn card_body_w() -> f32 {
    CARD_W - 2.0 - CARD_PAD[1] * 2.0
}

pub fn card_h(ctx: &egui::Context, c: &CardText<'_>) -> f32 {
    let img = (CARD_W - 2.0) * 9.0 / 21.0;
    let kind = css::line_height(ctx, c.kind, &CARD_KIND);
    let title = css::paragraph_height(ctx, c.title, &CARD_H3, card_body_w(), Some(CARD_LINES));
    let summary = css::paragraph_height(ctx, c.summary, &CARD_P, card_body_w(), Some(CARD_LINES));
    2.0 + img + CARD_PAD[0] + kind + CARD_GAP_IN + title + CARD_GAP_IN + summary + CARD_PAD[2]
}

pub fn card(ui: &mut Ui, id: Id, at: Pos2, c: &CardText<'_>) -> bool {
    let ctx = ui.ctx().clone();
    let rect = Rect::from_min_size(at, vec2(CARD_W, card_h(&ctx, c)));
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let response = ui.interact(rect, id, egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let t = st::transition(&ctx, id.with("hover"), response.hovered() || response.has_focus());
    css::boxed(
        &painter,
        "card",
        rect,
        Look::fill(st::CARD).border(1.0, st::mix(LINE_2, st::CARD_HOVER_LINE, t)).radius(st::R),
    );
    let img = Rect::from_min_size(at + vec2(1.0, 1.0), vec2(CARD_W - 2.0, (CARD_W - 2.0) * 9.0 / 21.0));
    let r = (st::R - 1.0) as u8;
    let top = egui::CornerRadius { nw: r, ne: r, sw: 0, se: 0 };
    painter.add(egui::epaint::RectShape::filled(css::snapped(&ctx, img), top, st::SURFACE_3));
    match c.picture {
        Some(p) => picture_top(&painter, img, p),
        None => {
            let ty = Type::mono(600, 14.0);
            let (w, h) = (css::width(&ctx, c.tile, &ty), css::line_height(&ctx, c.tile, &ty));
            css::draw_text(&painter, img.center() - vec2(w / 2.0, h / 2.0), c.tile, &ty, CYAN);
        }
    }
    css::record(&ctx, css::Element::area("card.img", img));
    let x = img.min.x + CARD_PAD[1];
    let mut y = img.max.y + CARD_PAD[0];
    let kind = css::text(&painter, "card.kind", pos2(x, y), c.kind, &CARD_KIND, CYAN);
    if !c.state.is_empty() {
        let colour = if c.update { st::GOLD } else { FG_2 };
        css::text(&painter, "card.state", pos2(kind.max.x + 10.0, y), c.state, &CARD_KIND, colour);
    }
    y += css::line_height(&ctx, c.kind, &CARD_KIND) + CARD_GAP_IN;
    let block = Block { at: pos2(x, y), width: card_body_w(), max_lines: Some(CARD_LINES) };
    let title = css::paragraph(&painter, "card.h3", block, c.title, &CARD_H3, FG);
    let block = Block { at: pos2(x, title.max.y + CARD_GAP_IN), width: card_body_w(), max_lines: Some(CARD_LINES) };
    css::paragraph(&painter, "card.p", block, c.summary, &CARD_P, FG_2);
    response.clicked()
}

fn picture_top(painter: &egui::Painter, rect: Rect, p: Picture) {
    let rect = css::snapped(painter.ctx(), rect);
    let uv = crate::ui::shapes::cover_uv(p.size, rect.size(), vec2(0.5, 0.5));
    let r = (st::R - 1.0) as u8;
    let top = egui::CornerRadius { nw: r, ne: r, sw: 0, se: 0 };
    painter.add(egui::epaint::RectShape::filled(rect, top, egui::Color32::WHITE).with_texture(p.texture, uv));
}

// PORT(choice): a page's facts in the approved mockup's `.panel` (a 1 px --line-2 border, r 10, --surface, padding 20
// 24, its h3 18 px 500 with 4 below) of `.field`s (at least 52 high under a 1 px --line: the fact's name 14 px --fg,
// its value as the label's second line, 12 px --fg-3 2 below it, a `.link` --cyan when it opens something, a word wider
// than the line broken inside as the website's `.mod-facts dd`); the panels 16 apart. The mockup has no project page.
// The console had no launcher.
use crate::ui::hosting::{FIELD_H, H3, H3_BELOW, LABEL as FIELD_LABEL, PANEL_PAD, SUB, SUB_TOP};
pub const PANEL_GAP: f32 = 16.0;
const VALUE: Type = SUB.anywhere();

pub struct Fact {
    pub name: String,
    pub value: String,
    pub link: bool,
}

impl Fact {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self { name: name.into(), value: value.into(), link: false }
    }

    pub fn link(self, link: bool) -> Self {
        Self { link, ..self }
    }
}

fn fact_h(ctx: &egui::Context, f: &Fact, width: f32) -> f32 {
    let value = match f.value.is_empty() {
        true => 0.0,
        false => SUB_TOP + css::paragraph_height(ctx, &f.value, &VALUE, width, None),
    };
    FIELD_H.max(1.0 + css::line_height(ctx, &f.name, &FIELD_LABEL) + value)
}

pub fn panel_h(ctx: &egui::Context, title: &str, facts: &[Fact], width: f32) -> f32 {
    let inner = width - 2.0 - 2.0 * PANEL_PAD.x;
    let title_h = css::line_height(ctx, title, &H3) + H3_BELOW;
    2.0 + 2.0 * PANEL_PAD.y + title_h + facts.iter().map(|f| fact_h(ctx, f, inner)).sum::<f32>()
}

pub fn panel(ui: &mut Ui, id: Id, at: Pos2, width: f32, title: &str, facts: &[Fact]) -> Option<usize> {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let h = panel_h(&ctx, title, facts, width);
    let inner_at = crate::ui::hosting::panel(&painter, at, width, h);
    let inner = width - 2.0 - 2.0 * PANEL_PAD.x;
    let t = css::text(&painter, "panel.h3", inner_at, title, &H3, st::FG_STRONG);
    let mut y = t.max.y + H3_BELOW;
    let mut clicked = None;
    for (i, f) in facts.iter().enumerate() {
        let fh = fact_h(&ctx, f, inner);
        let rect = Rect::from_min_size(pos2(inner_at.x, y), vec2(inner, fh));
        painter.hline(rect.x_range(), y + 0.5, egui::Stroke::new(1.0, LINE));
        css::record(&ctx, css::Element::area("field", rect).with_look(&Look::default().border(1.0, LINE)));
        let name_h = css::line_height(&ctx, &f.name, &FIELD_LABEL);
        let value_h =
            if f.value.is_empty() { 0.0 } else { SUB_TOP + css::paragraph_height(&ctx, &f.value, &VALUE, inner, None) };
        let top = y + 1.0 + (fh - 1.0 - name_h - value_h) / 2.0;
        css::text(&painter, "field.l", pos2(rect.min.x, top), &f.name, &FIELD_LABEL, FG);
        let value_at = pos2(rect.min.x, top + name_h + SUB_TOP);
        if f.link {
            if wrapped_link(ui, id.with(i), value_at, inner, &f.value) {
                clicked = Some(i);
            }
        } else if !f.value.is_empty() {
            let block = Block { at: value_at, width: inner, max_lines: None };
            css::paragraph(&painter, "field.sub", block, &f.value, &VALUE, FG_3);
        }
        y += fh;
    }
    clicked
}

fn wrapped_link(ui: &mut Ui, id: Id, at: Pos2, width: f32, text: &str) -> bool {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let lines = css::lines(&ctx, text, &VALUE, width);
    let line_h = VALUE.line_height();
    let boxes: Vec<Rect> = lines
        .iter()
        .enumerate()
        .map(|(k, l)| {
            let w = css::width(&ctx, l, &VALUE).min(width);
            Rect::from_min_size(pos2(at.x, at.y + k as f32 * line_h), vec2(w, line_h))
        })
        .collect();
    let all = boxes.iter().fold(Rect::NOTHING, |a, b| a.union(*b));
    if all == Rect::NOTHING {
        return false;
    }
    let response = ui.interact(all, id, egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let lit = response.hovered() || response.has_focus();
    for (l, r) in lines.iter().zip(&boxes) {
        css::draw_text(&painter, r.min, l, &VALUE, CYAN);
        if lit {
            css::underline(&painter, *r, &VALUE, line_h, CYAN);
        }
    }
    css::record(&ctx, css::Element::text("field.link", all, text, &VALUE, CYAN));
    response.clicked()
}
