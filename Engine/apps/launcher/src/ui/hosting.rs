use eframe::egui::{self, Color32, Id, Rect, Ui, pos2, vec2};

use super::css::{self, Block, Look, Type};
use super::frame::Frame;
use super::parts::{self, Notice};
use super::settings::controls;
use super::settings::scroll;
use super::settings::table::{Button, Control, Input};
use super::style::{self as st, BG_2, CYAN, FG, FG_2, FG_3, GOLD, LINE, LINE_2, SURFACE};

// PORT(choice): the approved mockup's two panels, styles.css `.cols` (a grid of 1.15fr and 1fr, 16 apart, each as high
// as its content) and `.panel` (a 1 px --line-2 border, r 10, --surface, padding 20 24; its h3 18 px 500 with 4 below,
// its p 13 px / 1.5 --fg-2 with 12 below). The console had no launcher.
pub const COL_GAP: f32 = 16.0;
const LEFT_FR: f32 = 1.15;
pub const PANEL_PAD: egui::Vec2 = vec2(24.0, 20.0);
pub const H3: Type = Type::sans(500, 18.0);
pub const H3_BELOW: f32 = 4.0;
pub const P: Type = Type::sans(400, 13.0).line(19.5);
pub const P_BELOW: f32 = 12.0;

// PORT(choice): the approved mockup's `.field` (at least 52 high under a 1 px --line, its label 14 px --fg left and its
// control right, 16 apart; the label's second line 12 px --fg-3 2 below it) and the controls' boxes (styles.css
// `.input` 220 wide at least, the port's measured at 209, the `.stepper` 130); `.disclose` 13 px --fg-2 12 below the
// fields. A field's warning is its second line in --gold. The console had no launcher.
pub const FIELD_H: f32 = 52.0;
const FIELD_GAP: f32 = 16.0;
pub const LABEL: Type = Type::sans(400, 14.0);
pub const SUB: Type = Type::sans(400, 12.0);
pub const SUB_TOP: f32 = 2.0;
const PORT_W: f32 = 209.0;
const DISCLOSE: Type = Type::sans(400, 13.0);
const DISCLOSE_TOP: f32 = 12.0;

// PORT(choice): the approved mockup's status parts: `.chip` (500 12 px Geist Mono, .06em, --fg-2, a 1 px --line-2
// border, r 999, padding 4 10, a 7 px dot 8 before the word), the full-width primary button 44 high, the `.label`s (500
// 11 px Geist Mono, .09em, upper case, --fg-3; 18 above the first), `.addr` (12 above and under it, the read-only
// `.input.mono` and Copy 8 apart) and `.log` (12 px / 1.6 Geist Mono --fg-3 on --bg-2 in a 1 px --line border, r 6,
// padding 10 12, 12 below its label). The console had no launcher.
const CHIP: Type = Type::mono(500, 12.0).spacing(0.72);
const CHIP_PAD: egui::Vec2 = vec2(10.0, 4.0);
const DOT: f32 = 7.0;
const DOT_GAP: f32 = 8.0;
const START_H: f32 = 44.0;
const TAG: Type = Type::mono(500, 11.0).spacing(0.99).upper();
const TAG_TOP: f32 = 18.0;
const ADDR_GAP: f32 = 12.0;
const ADDR_INNER_GAP: f32 = 8.0;
const LOG: Type = Type::mono(400, 12.0).line(19.2);
const LOG_PAD: egui::Vec2 = vec2(12.0, 10.0);
const LOG_TOP: f32 = 12.0;
const INPUT_H: f32 = 36.0;
const INPUT_PAD: f32 = 12.0;

// PORT(choice): what the mockup's Status panel lacks drawn in its parts: the buttons for a running server (Show
// status, Join with the game) as a toolbar of `.btn`s 12 under Start server; the log's three sources (the server, the
// folder's preparation, its check) as `.label`-style words at the right of its label, the shown one --fg; the outcome
// of the last action as a 13 px line (--gold when it failed) under the panel's text, a word wider than the line (a
// path, a downloaded file's name in a failure's reason) broken inside (`overflow-wrap: anywhere`); the log's last lines
// that fit in 12 rows, wrapped as `ui::log_rows` says (the last line's last 12 rows when it alone takes more). The
// console had no launcher.
const MORE_TOP: f32 = 12.0;
const NOTE: Type = P.anywhere();
const LOG_LINES: usize = 12;
const LOG_TAB_GAP: f32 = 14.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Name,
    Drop,
    Map,
    Mode,
    Players,
    Password,
    Port,
    Listen,
    Lan,
    Public,
    Mapping,
    Folder,
    Maps,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub key: Key,
    pub label: String,
    pub sub: String,
    pub warn: bool,
    pub control: Control,
    pub enabled: bool,
}

impl Field {
    pub fn new(key: Key, label: impl Into<String>, sub: impl Into<String>, control: Control) -> Self {
        Self { key, label: label.into(), sub: sub.into(), warn: false, control, enabled: true }
    }

    pub fn warn(mut self, warn: bool) -> Self {
        self.warn = warn;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub chip: (&'static str, Color32),
    pub text: String,
    pub notes: Vec<(bool, String)>,
    pub primary: Button,
    pub more: Vec<Button>,
    pub link: String,
    pub link_note: String,
    pub log_tabs: [&'static str; 3],
    pub log_on: usize,
    pub log: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct View<'a> {
    pub lead: &'a str,
    pub edited: bool,
    pub panel_text: &'a str,
    pub fields: Vec<Field>,
    pub advanced: Vec<Field>,
    pub problems: Vec<String>,
    pub status: Status,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub advanced: bool,
    list: Option<(Key, bool)>,
    list_at: Option<Rect>,
    pub port_typed: Option<String>,
    pub lan: Option<(std::time::Instant, Option<std::net::Ipv4Addr>)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asked {
    pub input: Option<(Key, Input)>,
    pub edited: Option<bool>,
    pub primary: bool,
    pub more: Option<usize>,
    pub copy: bool,
    pub log_tab: Option<usize>,
}

const TITLE: &str = "Hosting";
const DISCLOSE_SHUT: &str = "\u{25b8} Advanced: network, public list";
const DISCLOSE_OPEN: &str = "\u{25be} Advanced: network, public list";
const EDITED_BOLD: &str = "server.toml was changed outside the launcher.";
const EDITED_TEXT: &str = "It is kept as it is.";
const EDITED_REPLACE: &str = "Replace it with these settings";
const EDITED_KEEP: &str = "Keep it";
const LINK_LABEL: &str = "Link for friends";
const LOG_LABEL: &str = "Last log lines";
const COPY: &str = "Copy";

fn columns(width: f32) -> (f32, f32) {
    let room = width - COL_GAP;
    let left = room * LEFT_FR / (LEFT_FR + 1.0);
    (left, room - left)
}

fn control_w(ctx: &egui::Context, f: &Field) -> f32 {
    match (&f.control, f.key) {
        (Control::Text { .. }, Key::Port) => PORT_W,
        (c, _) => controls::width(ctx, c),
    }
}

fn label_w(ctx: &egui::Context, f: &Field, width: f32) -> f32 {
    (width - control_w(ctx, f) - FIELD_GAP).max(0.0)
}

fn field_h(ctx: &egui::Context, f: &Field, width: f32) -> f32 {
    let label = css::line_height(ctx, &f.label, &LABEL);
    let sub = match f.sub.is_empty() {
        true => 0.0,
        false => SUB_TOP + css::paragraph_height(ctx, &f.sub, &SUB, label_w(ctx, f, width), None),
    };
    FIELD_H.max(1.0 + (label + sub).max(controls::height(ctx, &f.control)))
}

fn problems_h(ctx: &egui::Context, problems: &[String], width: f32) -> f32 {
    problems.iter().map(|p| DISCLOSE_TOP + css::paragraph_height(ctx, p, &P, width, None)).sum()
}

fn edited_notice() -> Notice<'static> {
    Notice { bold: EDITED_BOLD, text: EDITED_TEXT, link: "", warn: true }
}

fn server_h(ctx: &egui::Context, view: &View<'_>, state: &State, width: f32) -> f32 {
    let inner = width - 2.0 - 2.0 * PANEL_PAD.x;
    let mut h = 2.0 + 2.0 * PANEL_PAD.y + css::line_height(ctx, "Server", &H3) + H3_BELOW;
    h += css::paragraph_height(ctx, view.panel_text, &P, inner, None) + P_BELOW;
    if view.edited {
        h += parts::notice_h(ctx, &edited_notice(), inner) + css::line_height(ctx, EDITED_KEEP, &DISCLOSE) + P_BELOW;
    }
    h += view.fields.iter().map(|f| field_h(ctx, f, inner)).sum::<f32>();
    h += DISCLOSE_TOP + css::line_height(ctx, DISCLOSE_SHUT, &DISCLOSE);
    if state.advanced {
        h += DISCLOSE_TOP + view.advanced.iter().map(|f| field_h(ctx, f, inner)).sum::<f32>();
    }
    h + problems_h(ctx, &view.problems, inner)
}

fn log_h(rows: usize) -> f32 {
    2.0 + 2.0 * LOG_PAD.y + rows.clamp(1, LOG_LINES) as f32 * LOG.line_height()
}

fn log_shown(ctx: &egui::Context, log: &[String], inner: f32) -> Vec<String> {
    let last = &log[log.len().saturating_sub(LOG_LINES)..];
    let set = crate::ui::log_rows::rows(ctx, last.iter().map(String::as_str), inner - 2.0 - 2.0 * LOG_PAD.x, &LOG);
    let end = set.rows.len();
    let from = set.starts.iter().copied().find(|&s| end - s <= LOG_LINES).unwrap_or(end.saturating_sub(LOG_LINES));
    set.rows[from..].to_vec()
}

fn status_h(ctx: &egui::Context, s: &Status, width: f32) -> f32 {
    let inner = width - 2.0 - 2.0 * PANEL_PAD.x;
    let head = (css::line_height(ctx, "Status", &H3) + H3_BELOW).max(chip_h(ctx));
    let mut h = 2.0 + 2.0 * PANEL_PAD.y + head + css::paragraph_height(ctx, &s.text, &P, inner, None);
    h += s.notes.iter().map(|(_, n)| css::paragraph_height(ctx, n, &NOTE, inner, None)).sum::<f32>();
    h += P_BELOW + START_H;
    if !s.more.is_empty() {
        h += MORE_TOP + controls::BTN_H;
    }
    let tag = css::line_height(ctx, LINK_LABEL, &TAG);
    h += TAG_TOP + tag + ADDR_GAP + controls::BTN_H + ADDR_GAP;
    if !s.link_note.is_empty() {
        h += css::paragraph_height(ctx, &s.link_note, &SUB, inner, None) + ADDR_GAP;
    }
    h + tag + LOG_TOP + log_h(log_shown(ctx, &s.log, inner).len())
}

fn chip_h(ctx: &egui::Context) -> f32 {
    2.0 + 2.0 * CHIP_PAD.y + css::line_height(ctx, "STOPPED", &CHIP)
}

fn content_h(ctx: &egui::Context, view: &View<'_>, state: &State, width: f32) -> f32 {
    let (left, right) = columns(width);
    let cols = server_h(ctx, view, state, left).max(status_h(ctx, &view.status, right));
    parts::head_h(ctx, TITLE, view.lead, width, &[]) + cols
}

pub fn page(ui: &mut Ui, f: &Frame, view: &View<'_>, state: &mut State) -> Asked {
    let ctx = ui.ctx().clone();
    let inner = parts::inner(f);
    css::record(&ctx, css::Element::area("page", f.page()));
    css::record(&ctx, css::Element::area("inner", inner));
    let mut asked = Asked::default();
    let first = content_h(&ctx, view, state, inner.width());
    let width = scroll::content_width(inner.width(), inner.height(), first);
    let total = if width == inner.width() { first } else { content_h(&ctx, view, state, width) };
    let mut list = None;
    scroll::show(ui, "hosting", inner, total, None::<scroll::Jump>, |ui, origin| {
        let since = crate::ui::panel::widgets_so_far(ui);
        parts::head(ui, origin, width, TITLE, view.lead, &[]);
        let y = origin.y + parts::head_h(&ctx, TITLE, view.lead, width, &[]);
        let (left, right) = columns(width);
        let at = pos2(origin.x, y);
        css::record(&ctx, css::Element::area("cols", Rect::from_min_size(at, vec2(width, total - (y - origin.y)))));
        list = server(ui, at, left, view, state, &mut asked);
        status(ui, pos2(origin.x + left + COL_GAP, y), right, &view.status, &mut asked);
        crate::ui::panel::keep_focus_in_view(ui, since);
    });
    state.list_at = list;
    dropdown(ui, inner, view, state, &mut asked);
    asked
}

pub fn panel(painter: &egui::Painter, at: egui::Pos2, width: f32, h: f32) -> egui::Pos2 {
    let rect = Rect::from_min_size(at, vec2(width, h));
    css::boxed(painter, "panel", rect, Look::fill(SURFACE).border(1.0, LINE_2).radius(st::R));
    at + vec2(1.0 + PANEL_PAD.x, 1.0 + PANEL_PAD.y)
}

fn server(
    ui: &mut Ui,
    at: egui::Pos2,
    width: f32,
    view: &View<'_>,
    state: &mut State,
    asked: &mut Asked,
) -> Option<Rect> {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let top = panel(&painter, at, width, server_h(&ctx, view, state, width));
    let inner = width - 2.0 - 2.0 * PANEL_PAD.x;
    let h3 = css::text_block(&painter, "panel.h3", top, inner, "Server", &H3, FG);
    let mut y = h3.min.y + css::line_height(&ctx, "Server", &H3) + H3_BELOW;
    let block = Block { at: pos2(top.x, y), width: inner, max_lines: None };
    y = css::paragraph(&painter, "panel.p", block, view.panel_text, &P, FG_2).max.y.max(y) + P_BELOW;
    if view.edited {
        parts::notice(ui, pos2(top.x, y), inner, &edited_notice());
        y += parts::notice_h(&ctx, &edited_notice(), inner);
        let line = css::line_height(&ctx, EDITED_KEEP, &DISCLOSE);
        let w = css::width(&ctx, EDITED_REPLACE, &DISCLOSE);
        if parts::link_at(
            ui,
            "edited.replace",
            Rect::from_min_size(pos2(top.x, y), vec2(w, line)),
            EDITED_REPLACE,
            &DISCLOSE,
        ) {
            asked.edited = Some(true);
        }
        let x = top.x + w + LOG_TAB_GAP;
        let keep_w = css::width(&ctx, EDITED_KEEP, &DISCLOSE);
        if parts::link_at(
            ui,
            "edited.keep",
            Rect::from_min_size(pos2(x, y), vec2(keep_w, line)),
            EDITED_KEEP,
            &DISCLOSE,
        ) {
            asked.edited = Some(false);
        }
        y += line + P_BELOW;
    }
    let mut open = None;
    for f in &view.fields {
        y += field(ui, pos2(top.x, y), inner, f, state, asked, &mut open);
    }
    y += DISCLOSE_TOP;
    let words = if state.advanced { DISCLOSE_OPEN } else { DISCLOSE_SHUT };
    let line = css::line_height(&ctx, words, &DISCLOSE);
    let r = Rect::from_min_size(pos2(top.x, y), vec2(css::width(&ctx, words, &DISCLOSE), line));
    let response = ui.interact(r, Id::new("hosting disclose"), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    css::text_block(&painter, "disclose", r.min, inner, words, &DISCLOSE, if response.hovered() { FG } else { FG_2 });
    if response.clicked() {
        state.advanced = !state.advanced;
        state.list = None;
    }
    y += line;
    if state.advanced {
        y += DISCLOSE_TOP;
        for f in &view.advanced {
            y += field(ui, pos2(top.x, y), inner, f, state, asked, &mut open);
        }
    }
    for p in &view.problems {
        y += DISCLOSE_TOP;
        y = css::paragraph(
            &painter,
            "problem",
            Block { at: pos2(top.x, y), width: inner, max_lines: None },
            p,
            &P,
            GOLD,
        )
        .max
        .y;
    }
    open
}

fn field(
    ui: &mut Ui,
    at: egui::Pos2,
    width: f32,
    f: &Field,
    state: &mut State,
    asked: &mut Asked,
    open: &mut Option<Rect>,
) -> f32 {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let h = field_h(&ctx, f, width);
    let rect = Rect::from_min_size(at, vec2(width, h));
    painter.hline(rect.x_range(), at.y + 0.5, egui::Stroke::new(1.0, LINE));
    css::record(&ctx, css::Element::area("field", rect).with_look(&Look::default().border(1.0, LINE)));
    let body = Rect::from_min_max(pos2(rect.min.x, rect.min.y + 1.0), rect.max);
    let label_line = css::line_height(&ctx, &f.label, &LABEL);
    let label_w = label_w(&ctx, f, width);
    let sub_h = match f.sub.is_empty() {
        true => 0.0,
        false => SUB_TOP + css::paragraph_height(&ctx, &f.sub, &SUB, label_w, None),
    };
    let label_top = body.center().y - (label_line + sub_h) / 2.0;
    let colour = if f.enabled { FG } else { FG_3 };
    let block_w = match f.sub.is_empty() {
        true => css::width(&ctx, &f.label, &LABEL),
        false => css::width(&ctx, &f.label, &LABEL).max(css::width(&ctx, &f.sub, &SUB)),
    }
    .min(label_w);
    let label_at = pos2(body.min.x, label_top);
    css::draw_text(&painter, label_at, &f.label, &LABEL, colour);
    let block_rect = Rect::from_min_size(label_at, vec2(block_w, label_line + sub_h));
    css::record(&ctx, css::Element::text("field.l", block_rect, &f.label, &LABEL, colour));
    if !f.sub.is_empty() {
        let sub_at = pos2(body.min.x, label_top + label_line + SUB_TOP);
        let sub_colour = if f.warn { GOLD } else { FG_3 };
        css::draw_lines(&painter, sub_at, &css::lines(&ctx, &f.sub, &SUB, label_w), &SUB, sub_colour);
        let sub_rect = Rect::from_min_size(sub_at, vec2(block_w, sub_h - SUB_TOP));
        css::record(&ctx, css::Element::text("field.l.div", sub_rect, &f.sub, &SUB, sub_colour));
    }
    let w = control_w(&ctx, f);
    let ch = controls::height(&ctx, &f.control);
    let c = Rect::from_min_size(pos2(body.max.x - w, body.center().y - ch / 2.0), vec2(w, ch));
    let id = field_id(f.key);
    let drawn = ui.add_enabled_ui(f.enabled, |ui| controls::draw(ui, id, c, &f.control)).inner;
    if matches!(f.control, Control::Select { .. }) && state.list.is_some_and(|(k, _)| k == f.key) {
        *open = Some(c);
    }
    if drawn.list && f.enabled {
        state.list = match state.list {
            Some((k, _)) if k == f.key => None,
            _ => Some((f.key, true)),
        };
        if state.list.is_some() {
            *open = Some(c);
        }
    }
    if let Some(input) = drawn.input.filter(|_| f.enabled) {
        asked.input = Some((f.key, input));
    }
    h
}

fn status(ui: &mut Ui, at: egui::Pos2, width: f32, s: &Status, asked: &mut Asked) {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let top = panel(&painter, at, width, status_h(&ctx, s, width));
    let inner = width - 2.0 - 2.0 * PANEL_PAD.x;
    let h3_h = css::line_height(&ctx, "Status", &H3);
    let head = (h3_h + H3_BELOW).max(chip_h(&ctx));
    css::record(&ctx, css::Element::area("panel.head", Rect::from_min_size(top, vec2(inner, head))));
    css::text(&painter, "panel.h3", pos2(top.x, top.y + (head - h3_h - H3_BELOW).max(0.0) / 2.0), "Status", &H3, FG);
    chip(&painter, pos2(top.x + inner, top.y + (head - chip_h(&ctx)) / 2.0), s.chip);
    let mut y = top.y + head;
    let block = |y: f32| Block { at: pos2(top.x, y), width: inner, max_lines: None };
    y = css::paragraph(&painter, "panel.p", block(y), &s.text, &P, FG_2).max.y;
    for (ok, note) in &s.notes {
        y = css::paragraph(&painter, "panel.note", block(y), note, &NOTE, if *ok { FG_2 } else { GOLD }).max.y;
    }
    y += P_BELOW;
    let start = Rect::from_min_size(pos2(top.x, y), vec2(inner, START_H));
    asked.primary = controls::button(ui, Id::new("hosting primary"), start, &s.primary);
    y += START_H;
    if !s.more.is_empty() {
        y += MORE_TOP;
        let mut x = top.x;
        for (i, b) in s.more.iter().enumerate() {
            let w = parts::button_w(&ctx, &b.label);
            if controls::button(
                ui,
                Id::new(("hosting more", i)),
                Rect::from_min_size(pos2(x, y), vec2(w, controls::BTN_H)),
                b,
            ) {
                asked.more = Some(i);
            }
            x += w + ADDR_INNER_GAP;
        }
        y += controls::BTN_H;
    }
    y += TAG_TOP;
    let tag = css::line_height(&ctx, LINK_LABEL, &TAG);
    css::text_block(&painter, "label", pos2(top.x, y), inner, LINK_LABEL, &TAG, FG_3);
    y += tag + ADDR_GAP;
    css::record(&ctx, css::Element::area("addr", Rect::from_min_size(pos2(top.x, y), vec2(inner, controls::BTN_H))));
    let copy_w = parts::button_w(&ctx, COPY);
    let field = Rect::from_min_size(pos2(top.x, y), vec2(inner - copy_w - ADDR_INNER_GAP, INPUT_H));
    let look = Look::fill(BG_2).border(1.0, LINE_2).radius(st::R_SM);
    css::fill_box(&painter, field, look);
    let mono = Type::mono(400, 13.0);
    let line = css::line_height(&ctx, &s.link, &mono);
    let text_at = pos2(field.min.x + 1.0 + INPUT_PAD, field.center().y - line / 2.0);
    css::draw_ellipsed(&painter, text_at, field.width() - 2.0 - 2.0 * INPUT_PAD, &s.link, &mono, FG);
    css::record(&ctx, css::Element::text("addr.input", field, &s.link, &mono, FG).with_look(&look));
    let copy = Rect::from_min_size(pos2(field.max.x + ADDR_INNER_GAP, y), vec2(copy_w, controls::BTN_H));
    asked.copy = controls::button(ui, Id::new("hosting copy"), copy, &Button::new(COPY).enabled(!s.link.is_empty()));
    y += controls::BTN_H + ADDR_GAP;
    if !s.link_note.is_empty() {
        y = css::paragraph(&painter, "addr.note", block(y), &s.link_note, &SUB, FG_3).max.y + ADDR_GAP;
    }
    css::text_block(&painter, "label", pos2(top.x, y), inner, LOG_LABEL, &TAG, FG_3);
    let mut x = top.x + inner;
    for (i, name) in s.log_tabs.iter().enumerate().rev() {
        let w = css::width(&ctx, name, &TAG);
        x -= w;
        let r = Rect::from_min_size(pos2(x, y), vec2(w, tag));
        let response = ui.interact(r, Id::new(("hosting log", i)), egui::Sense::click());
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        let colour = if i == s.log_on {
            FG
        } else if response.hovered() {
            FG_2
        } else {
            FG_3
        };
        css::text(&painter, if i == s.log_on { "log.tab.on" } else { "log.tab" }, r.min, name, &TAG, colour);
        if response.clicked() && i != s.log_on {
            asked.log_tab = Some(i);
        }
        x -= LOG_TAB_GAP;
    }
    y += tag + LOG_TOP;
    let shown = log_shown(&ctx, &s.log, inner);
    let log = Rect::from_min_size(pos2(top.x, y), vec2(inner, log_h(shown.len())));
    let look = Look::fill(BG_2).border(1.0, LINE).radius(st::R_SM);
    css::boxed(&painter, "log", log, look);
    let mut line_y = log.min.y + 1.0 + LOG_PAD.y;
    let empty = ["No output yet.".to_owned()];
    for text in if shown.is_empty() { &empty[..] } else { &shown[..] } {
        let rect = css::draw_text(&painter, pos2(log.min.x + 1.0 + LOG_PAD.x, line_y), text, &LOG, FG_3);
        css::record(&ctx, css::Element::text("log.line", rect, text, &LOG, FG_3));
        line_y += LOG.line_height();
    }
}

fn chip(painter: &egui::Painter, right_top: egui::Pos2, (word, dot): (&str, Color32)) {
    let ctx = painter.ctx();
    let w = 2.0 + 2.0 * CHIP_PAD.x + DOT + DOT_GAP + css::width(ctx, word, &CHIP);
    let rect = Rect::from_min_size(pos2(right_top.x - w, right_top.y), vec2(w, chip_h(ctx)));
    let look = Look::fill(Color32::TRANSPARENT).border(1.0, LINE_2).radius(rect.height() / 2.0);
    css::boxed(painter, "chip", rect, look);
    let d = Rect::from_min_size(pos2(rect.min.x + 1.0 + CHIP_PAD.x, rect.center().y - DOT / 2.0), vec2(DOT, DOT));
    painter.circle_filled(d.center(), DOT / 2.0, dot);
    css::record(ctx, css::Element::area("chip.dot", d).with_look(&Look::fill(dot).radius(DOT / 2.0)));
    let line = css::line_height(ctx, word, &CHIP);
    css::text(painter, "chip.word", pos2(d.max.x + DOT_GAP, rect.center().y - line / 2.0), word, &CHIP, FG_2);
}

// PORT(choice): a Server field's dropdown list in the style of the approved mockup's popovers (styles.css `.pop`,
// `.opt`), as the Settings page's: 6 under the box and as wide, the value now ticked, at most 400 high and scrolling,
// above the box when it does not fit under it, the keys in it from its opening; the mockup draws only the closed box.
// The console had no launcher.
const LIST_GAP: f32 = 6.0;
const LIST_MAX_H: f32 = 400.0;

fn field_id(key: Key) -> Id {
    Id::new(("hosting field", key))
}

fn dropdown(ui: &mut Ui, bounds: Rect, view: &View<'_>, state: &mut State, asked: &mut Asked) {
    use super::shell::{self, Anchor, Fit, Opt};
    let Some((key, opened)) = state.list else { return };
    let field = view.fields.iter().chain(&view.advanced).find(|f| f.key == key && f.enabled);
    let (Some(Field { control: Control::Select { options, on, .. }, .. }), Some(at)) = (field, state.list_at) else {
        state.list = None;
        return;
    };
    let opts: Vec<Opt> = options.iter().enumerate().map(|(i, o)| Opt::new(o.clone()).ticked(*on == Some(i))).collect();
    let width = at.width();
    let below = bounds.max.y - at.max.y - LIST_GAP;
    let above = at.min.y - bounds.min.y - LIST_GAP;
    let natural = shell::popover_height(ui.ctx(), width, &opts);
    let (anchor, room) = match natural <= below || below >= above {
        true => (Anchor::TopLeft(pos2(at.min.x, at.max.y + LIST_GAP)), below),
        false => (Anchor::BottomLeft(pos2(at.min.x, at.min.y - LIST_GAP)), above),
    };
    let fit = Fit::list(anchor, width, LIST_MAX_H.min(room), opened, *on);
    let (chosen, closed) = shell::popover_in(ui, "hosting list", fit, &opts, at);
    state.list = Some((key, false));
    if let Some(i) = chosen {
        asked.input = Some((key, Input::Pick(i)));
    }
    if chosen.is_some() || closed {
        state.list = None;
    }
    if chosen.is_some() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        ui.memory_mut(|m| m.request_focus(field_id(key)));
    }
}

pub fn fit(ctx: &egui::Context, text: &str, ty: &Type, width: f32) -> String {
    if css::width(ctx, text, ty) <= width {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut n = chars.len();
    while n > 0 {
        n -= 1;
        let cut: String = chars[..n].iter().collect::<String>().trim_end().to_owned() + "\u{2026}";
        if css::width(ctx, &cut, ty) <= width {
            return cut;
        }
    }
    "\u{2026}".to_owned()
}

pub fn select_room(ctx: &egui::Context, f: &Frame, label: &str, sub: &str, shown: &str) -> f32 {
    let (left, _) = columns(parts::inner(f).width() - scroll::BAR);
    let room = left - 2.0 - 2.0 * PANEL_PAD.x - FIELD_GAP;
    let word = |text: &str, ty: &Type| text.split_whitespace().map(|w| css::width(ctx, w, ty)).fold(0.0, f32::max);
    let label_part =
        (css::width(ctx, label, &LABEL).max(css::width(ctx, sub, &SUB)), word(label, &LABEL).max(word(sub, &SUB)));
    let select = Control::Select { shown: shown.to_owned(), options: Vec::new(), on: None };
    let select_part = (controls::width(ctx, &select), controls::SELECT_MIN_W);
    controls::select_text_room(flex_shrink(room, label_part, select_part).1)
}

fn flex_shrink(room: f32, a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    let (total, over) = (a.0 + b.0, a.0 + b.0 - room);
    if over <= 0.0 || total <= 0.0 {
        return (a.0, b.0);
    }
    let (wa, wb) = (a.0 - over * a.0 / total, b.0 - over * b.0 / total);
    match (wa < a.1, wb < b.1) {
        (true, _) => (a.1, (room - a.1).max(b.1)),
        (false, true) => ((room - b.1).max(a.1), b.1),
        (false, false) => (wa, wb),
    }
}

pub const DOT_STOPPED: Color32 = FG_3;
pub const DOT_BUSY: Color32 = GOLD;
pub const DOT_RUNNING: Color32 = CYAN;

#[cfg(test)]
mod tests {
    use eframe::egui::Key as EKey;

    use super::{Asked, Field, Key, State, Status, View, field_id, flex_shrink, page};
    use crate::ui::frame::Frame;
    use crate::ui::nav::Dir;
    use crate::ui::settings::table::{Button, Control, Input};
    use crate::ui::shell::opt_id;
    use crate::ui::test_pass::{self as pass, SCREEN};

    fn view() -> View<'static> {
        let select = |shown: &str, options: &[&str]| Control::Select {
            shown: shown.to_owned(),
            options: options.iter().map(|o| (*o).to_owned()).collect(),
            on: Some(0),
        };
        let fields = vec![
            Field::new(Key::Drop, "Drop", "Where the event starts", select("Alps", &["Alps", "Rockies", "Andes"])),
            Field::new(Key::Mode, "Mode", "How it is played", select("Race", &["Race", "Trick"])),
        ];
        let status = Status {
            chip: ("STOPPED", crate::ui::style::FG_3),
            text: "Not running.".to_owned(),
            notes: Vec::new(),
            primary: Button::new("Start server"),
            more: Vec::new(),
            link: String::new(),
            link_note: String::new(),
            log_tabs: ["Server", "Preparation", "Check"],
            log_on: 0,
            log: Vec::new(),
        };
        View {
            lead: "Lead",
            edited: false,
            panel_text: "Text",
            fields,
            advanced: Vec::new(),
            problems: Vec::new(),
            status,
        }
    }

    fn frame(ctx: &eframe::egui::Context, state: &mut State, events: Vec<eframe::egui::Event>) -> Option<(Key, Input)> {
        let view = view();
        let asked: Vec<Asked> = pass::frame(ctx, events, |ui| page(ui, &Frame::new(SCREEN, 1.0, false), &view, state));
        asked.into_iter().find_map(|a| a.input)
    }

    #[test]
    fn hostings_dropdowns_take_a_pick_through_the_pointer_and_the_keys() {
        for key in [Key::Drop, Key::Mode] {
            let ctx = pass::ctx();
            let mut state = State::default();
            frame(&ctx, &mut state, Vec::new());
            let at = pass::rect(&ctx, field_id(key)).expect("the box").center();
            frame(&ctx, &mut state, pass::press(at));
            frame(&ctx, &mut state, pass::release(at));
            assert_eq!(state.list.map(|(k, _)| k), Some(key), "{key:?}: the click left the list shut");
            let option = pass::rect(&ctx, opt_id("hosting list", 1)).expect("the option").center();
            frame(&ctx, &mut state, pass::point(option));
            frame(&ctx, &mut state, pass::press(option));
            assert_eq!(frame(&ctx, &mut state, pass::release(option)), Some((key, Input::Pick(1))), "{key:?}");
            assert_eq!(state.list, None, "{key:?}");
            ctx.memory_mut(|m| m.request_focus(field_id(key)));
            frame(&ctx, &mut state, Vec::new());
            frame(&ctx, &mut state, pass::key(EKey::Enter));
            assert_eq!(pass::focused(&ctx), Some(opt_id("hosting list", 0)), "{key:?}: the keys are not in the list");
            frame(&ctx, &mut state, Vec::new());
            pass::arrow(&ctx, Dir::Down);
            assert_eq!(frame(&ctx, &mut state, pass::key(EKey::Enter)), Some((key, Input::Pick(1))), "{key:?}");
            frame(&ctx, &mut state, Vec::new());
            assert_eq!(pass::focused(&ctx), Some(field_id(key)), "{key:?}: the keys did not go back to the box");
        }
    }

    #[test]
    fn hostings_log_wraps_in_its_box() {
        let ctx = pass::ctx();
        let log: Vec<String> = pass::long_log().lines().map(str::to_owned).collect();
        let mut view = view();
        view.status.log = log.clone();
        let mut state = State::default();
        crate::ui::css::start_dump(&ctx);
        for _ in 0..2 {
            crate::ui::css::begin_frame(&ctx);
            pass::frame(&ctx, Vec::new(), |ui| page(ui, &Frame::new(SCREEN, 1.0, false), &view, &mut state));
        }
        let dumped = crate::ui::css::dumped(&ctx, eframe::egui::Pos2::ZERO);
        let rect =
            |e: &crate::ui::css::Element| eframe::egui::Rect::from_min_size((e.x, e.y).into(), (e.w, e.h).into());
        let boxed = dumped.iter().find(|e| e.path == "log").map(rect).expect("the log's box");
        let rows: Vec<_> = dumped.iter().filter(|e| e.path == "log.line").collect();
        assert!(rows.len() > 5 && rows.len() <= super::LOG_LINES, "{} rows", rows.len());
        for row in &rows {
            let r = rect(row);
            let inside = boxed.shrink2(eframe::egui::vec2(1.0 + super::LOG_PAD.x, 1.0)).expand(0.5);
            assert!(inside.contains_rect(r), "a row passes the box ({r:?} in {boxed:?}): {:?}", row.text);
        }
        let unspaced = |t: &str| t.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        let drawn: String = rows.iter().map(|e| unspaced(e.text.as_deref().unwrap_or(""))).collect();
        let whole = (1..=log.len()).any(|k| unspaced(&log[log.len() - k..].join("")) == drawn);
        assert!(whole, "the rows are not the log's last lines: {drawn}");
        assert!(drawn.ends_with("nothingmorecame"), "the log's last words are not shown: {drawn}");
    }

    #[test]
    fn a_notes_long_word_breaks_inside_the_panel() {
        let ctx = pass::ctx();
        let note = "eb55ab5c244df658a20b8a5324392e9595a3513d344f46947ac8764c60a68c12.zst could not be downloaded; \
                    127.0.0.1: HTTP 404";
        let mut view = view();
        view.status.notes = vec![(true, note.to_owned())];
        let mut state = State::default();
        crate::ui::css::start_dump(&ctx);
        let mut painted = Vec::new();
        for _ in 0..2 {
            crate::ui::css::begin_frame(&ctx);
            painted = pass::texts(&ctx, Vec::new(), |ui| {
                page(ui, &Frame::new(SCREEN, 1.0, false), &view, &mut state);
            });
        }
        let dumped = crate::ui::css::dumped(&ctx, eframe::egui::Pos2::ZERO);
        let boxed = dumped.iter().find(|e| e.path == "panel.note").expect("the note");
        let rows: Vec<_> =
            painted.iter().filter(|p| !p.text.trim().is_empty() && note.contains(p.text.trim())).collect();
        assert!(rows.len() >= 2, "{rows:?}");
        for row in rows {
            let (left, right) = (row.rect.left(), row.rect.right());
            assert!(
                left >= boxed.x - 0.5 && right <= boxed.x + boxed.w + 0.5,
                "{:?} passes {}..{}",
                row,
                boxed.x,
                boxed.x + boxed.w
            );
        }
    }

    #[test]
    fn a_row_with_room_keeps_both_widths() {
        assert_eq!(flex_shrink(500.0, (114.4, 37.0), (220.0, 220.0)), (114.4, 220.0));
    }

    #[test]
    fn too_little_room_takes_in_proportion_to_the_widths() {
        let (a, b) = flex_shrink(400.0, (125.0, 10.0), (375.0, 10.0));
        assert!((a - 100.0).abs() < 1e-3 && (b - 300.0).abs() < 1e-3, "{a} {b}");
    }

    #[test]
    fn a_part_held_at_its_least_width_leaves_the_rest_to_the_other() {
        assert_eq!(flex_shrink(300.0, (100.0, 30.0), (300.0, 250.0)), (50.0, 250.0));
        assert_eq!(flex_shrink(200.0, (100.0, 30.0), (400.0, 220.0)), (30.0, 220.0));
    }
}
