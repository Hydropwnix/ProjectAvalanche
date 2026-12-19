use eframe::egui::{self, Rect, Ui, pos2, vec2};

use super::css::{self, Block, Look, Type};
use super::frame::Frame;
use super::parts::{self, Notice, RowText};
use super::settings::scroll;
use super::settings::table::Button;
use super::style::{self as st, CYAN, FG_2, FG_3, GOLD, LINE_2, SURFACE, SURFACE_3};
use super::{ContentTab, Section as _};

// PORT(choice): the lines the Content page adds above and under its list (an install's outcome, the progress of one, a
// list that does not read) in the mockup's paragraph style, styles.css `.panel > p` (13 px / 1.5 --fg-2), 14 apart as
// the notice is from the list; a progress bar 4 high r 2 on --surface-3 filled --cyan (the settings slider's bar); a
// warning is a `.notice`. The console had no launcher.
const LINE_TEXT: Type = Type::sans(400, 13.0).line(19.5);
const LINE_BELOW: f32 = 14.0;
const BAR_H: f32 = 4.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Text(String),
    Warn(String, String),
    Progress(f32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: String,
    pub tile: String,
    pub picture: Option<parts::Picture>,
    pub title: String,
    pub by: String,
    pub version: String,
    pub ty: String,
    pub rest: String,
    pub warn: String,
    pub switch: Option<bool>,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Empty {
    pub text: String,
    pub buttons: Vec<Button>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub label: String,
    pub lines: Vec<(String, bool)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub warn: bool,
    pub bold: String,
    pub text: String,
    pub link: String,
}

impl Summary {
    fn notice(&self) -> Notice<'_> {
        Notice { bold: &self.bold, text: &self.text, link: &self.link, warn: self.warn }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Rows { notice: Option<Summary>, lines: Vec<Line>, rows: Vec<Row>, empty: Option<Empty>, after: Vec<Line> },
    Report { back: String, summary: Line, sections: Vec<Section> },
    Browse,
}

pub struct View<'a> {
    pub tab: ContentTab,
    pub lead: &'a str,
    pub counts: [Option<usize>; 3],
    pub toolbar: Vec<Button>,
    pub body: Body,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asked {
    pub tab: Option<ContentTab>,
    pub toolbar: Option<(usize, Rect)>,
    pub notice_link: bool,
    pub empty: Option<(usize, Rect)>,
    pub switched: Option<(String, bool)>,
    pub more: Option<(String, Rect)>,
    pub back: bool,
    pub browse: Option<Rect>,
    pub first_more: Option<(String, Rect)>,
    pub install_at: Option<Rect>,
}

const TITLE: &str = "Content";

pub fn page(ui: &mut Ui, f: &Frame, view: &View<'_>) -> Asked {
    let ctx = ui.ctx().clone();
    let inner = parts::inner(f);
    css::record(&ctx, css::Element::area("page", f.page()));
    css::record(&ctx, css::Element::area("inner", inner));
    let mut asked = Asked::default();
    let tabs: Vec<(&str, Option<usize>)> =
        ContentTab::ALL.iter().zip(view.counts).map(|((_, label), count)| (*label, count)).collect();
    let on = ContentTab::ALL.iter().position(|(t, _)| *t == view.tab).unwrap_or(0);
    let top = |ui: &mut Ui, at: egui::Pos2, width: f32, asked: &mut Asked| {
        let head = parts::head(ui, at, width, TITLE, view.lead, &view.toolbar);
        (asked.toolbar, asked.install_at) = (head.clicked, head.buttons.first().copied());
        let y = at.y + parts::head_h(&ctx, TITLE, view.lead, width, &view.toolbar);
        asked.tab = parts::subtabs(ui, pos2(at.x, y), width, &tabs, on).map(|i| ContentTab::ALL[i].0);
        y + parts::subtabs_h(&ctx)
    };
    // PORT(choice): the mod browser keeps its own scrolling (its list, its project pages, its pictures) below the page
    // head and the sub-tabs, which stay in place; the mockup has no Browse page, and the other sub-tabs scroll with
    // their head as `.inner` does. The console had no launcher.
    if view.body == Body::Browse {
        let y = top(ui, inner.min, inner.width(), &mut asked);
        asked.browse = Some(Rect::from_min_max(pos2(inner.min.x, y), inner.max));
        return asked;
    }
    let first = content_h(&ctx, view, inner.width());
    let width = scroll::content_width(inner.width(), inner.height(), first);
    let total = if width == inner.width() { first } else { content_h(&ctx, view, width) };
    let salt = format!("content {:?}", view.tab);
    scroll::show(ui, &salt, inner, total, None::<scroll::Jump>, |ui, origin| {
        let since = crate::ui::panel::widgets_so_far(ui);
        let y = top(ui, origin, width, &mut asked);
        body(ui, pos2(origin.x, y), width, &view.body, &mut asked);
        crate::ui::panel::keep_focus_in_view(ui, since);
    });
    asked
}

fn content_h(ctx: &egui::Context, view: &View<'_>, width: f32) -> f32 {
    parts::head_h(ctx, TITLE, view.lead, width, &view.toolbar) + parts::subtabs_h(ctx) + body_h(ctx, &view.body, width)
}

pub fn line_h(ctx: &egui::Context, line: &Line, width: f32) -> f32 {
    match line {
        Line::Text(t) => css::paragraph_height(ctx, t, &LINE_TEXT, width, None) + LINE_BELOW,
        Line::Warn(b, t) => parts::notice_h(ctx, &Notice { bold: b, text: t, link: "", warn: true }, width),
        Line::Progress(_) => BAR_H + LINE_BELOW,
    }
}

pub fn line(ui: &mut Ui, at: egui::Pos2, width: f32, l: &Line) -> f32 {
    let painter = ui.painter().clone();
    match l {
        Line::Text(t) => {
            css::paragraph(&painter, "line", Block { at, width, max_lines: None }, t, &LINE_TEXT, FG_2);
        }
        Line::Warn(b, t) => {
            parts::notice(ui, at, width, &Notice { bold: b, text: t, link: "", warn: true });
        }
        Line::Progress(p) => {
            let bar = Rect::from_min_size(at, vec2(width, BAR_H));
            css::fill_box(&painter, bar, Look::fill(SURFACE_3).radius(2.0));
            let fill = Rect::from_min_size(at, vec2(width * p.clamp(0.0, 1.0), BAR_H));
            css::fill_box(&painter, fill, Look::fill(CYAN).radius(2.0));
            css::record(painter.ctx(), css::Element::area("progress", bar));
        }
    }
    line_h(ui.ctx(), l, width)
}

// PORT(choice): the empty list and the report of what the game will load in the mockup's list box, styles.css `.rows`
// (--surface, a 1 px --line-2 border, r 10) with a `.panel`'s padding 20 24: the empty list's sentence 14 px / 1.5
// --fg-2 and its buttons 16 below; the report's sections each under a `.label` (500 11 px Geist Mono, .09em, upper
// case, --fg-3) 4 above its box, 18 between them, a line 13 px / 1.5 (--fg-2, a warning --gold); its way back a `.link`
// 13 px, 14 above the summary. The console had no launcher.
const BOX_PAD: egui::Vec2 = vec2(24.0, 20.0);
const EMPTY_TEXT: Type = Type::sans(400, 14.0).line(21.0);
const EMPTY_GAP: f32 = 16.0;
const LABEL: Type = Type::mono(500, 11.0).spacing(0.99).upper();
const LABEL_BELOW: f32 = 4.0;
const SECTION_GAP: f32 = 18.0;
const REPORT_PAD: egui::Vec2 = vec2(16.0, 10.0);
const BACK: Type = Type::sans(400, 13.0);
const TOOLBAR_GAP: f32 = 8.0;

pub fn rows_h(ctx: &egui::Context, width: f32, rows: &[RowText<'_>]) -> f32 {
    rows.iter().enumerate().map(|(i, r)| parts::row_h(ctx, i == 0, width - 2.0, r)).sum::<f32>() + 2.0
}

fn text_of(r: &Row) -> RowText<'_> {
    RowText {
        tile: &r.tile,
        picture: r.picture,
        title: &r.title,
        by: &r.by,
        version: &r.version,
        ty: &r.ty,
        rest: &r.rest,
        warn: &r.warn,
        switch: r.switch,
        enabled: r.enabled,
        action: None,
        more: true,
        open: false,
    }
}

pub fn empty_h(ctx: &egui::Context, e: &Empty, width: f32) -> f32 {
    let text = css::paragraph_height(ctx, &e.text, &EMPTY_TEXT, width - 2.0 - 2.0 * BOX_PAD.x, None);
    2.0 + 2.0 * BOX_PAD.y + text + if e.buttons.is_empty() { 0.0 } else { EMPTY_GAP + super::settings::controls::BTN_H }
}

fn section_h(ctx: &egui::Context, s: &Section, width: f32) -> f32 {
    let inner = width - 2.0 - 2.0 * REPORT_PAD.x;
    let lines: f32 = s.lines.iter().map(|(t, _)| css::paragraph_height(ctx, t, &LINE_TEXT, inner, None)).sum();
    css::line_height(ctx, &s.label, &LABEL) + LABEL_BELOW + 2.0 + 2.0 * REPORT_PAD.y + lines
}

fn body_h(ctx: &egui::Context, body: &Body, width: f32) -> f32 {
    match body {
        Body::Rows { notice, lines, rows, empty, after } => {
            let notice = notice.as_ref().map_or(0.0, |n| parts::notice_h(ctx, &n.notice(), width));
            let lines: f32 = lines.iter().map(|l| line_h(ctx, l, width)).sum();
            let list = match (rows.is_empty(), empty) {
                (false, _) => rows_h(ctx, width, &rows.iter().map(text_of).collect::<Vec<_>>()),
                (true, Some(e)) => empty_h(ctx, e, width),
                (true, None) => 0.0,
            };
            let after_h: f32 = after.iter().map(|l| line_h(ctx, l, width)).sum();
            notice + lines + list + if after.is_empty() { 0.0 } else { LINE_BELOW + after_h }
        }
        Body::Report { back, summary, sections } => {
            let sections: f32 = sections.iter().map(|s| section_h(ctx, s, width) + SECTION_GAP).sum();
            css::line_height(ctx, back, &BACK) + LINE_BELOW + line_h(ctx, summary, width) + sections
        }
        Body::Browse => 0.0,
    }
}

fn body(ui: &mut Ui, at: egui::Pos2, width: f32, body: &Body, asked: &mut Asked) {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let mut y = at.y;
    match body {
        Body::Rows { notice, lines, rows, empty, after } => {
            if let Some(n) = notice {
                let n = n.notice();
                asked.notice_link |= parts::notice(ui, pos2(at.x, y), width, &n);
                y += parts::notice_h(&ctx, &n, width);
            }
            for l in lines {
                y += line(ui, pos2(at.x, y), width, l);
            }
            if !rows.is_empty() {
                let texts: Vec<RowText<'_>> = rows.iter().map(text_of).collect();
                let list_h = rows_h(&ctx, width, &texts);
                parts::rows_box(&painter, pos2(at.x, y), width, list_h - 2.0);
                let mut ry = y + 1.0;
                for (i, (r, text)) in rows.iter().zip(&texts).enumerate() {
                    let h = parts::row_h(&ctx, i == 0, width - 2.0, text);
                    let rect = Rect::from_min_size(pos2(at.x + 1.0, ry), vec2(width - 2.0, h));
                    let out = parts::row(ui, egui::Id::new(("content row", &r.id)), rect, i == 0, text);
                    if let Some(on) = out.switched {
                        asked.switched = Some((r.id.clone(), on));
                    }
                    if let Some(more) = out.more {
                        asked.more = Some((r.id.clone(), more));
                    }
                    if i == 0 {
                        asked.first_more = Some((r.id.clone(), out.more_at));
                    }
                    ry += h;
                }
                y += list_h;
            } else if let Some(e) = empty {
                y += empty_box(ui, pos2(at.x, y), width, e, asked);
            }
            if !after.is_empty() {
                y += LINE_BELOW;
                for l in after {
                    y += line(ui, pos2(at.x, y), width, l);
                }
            }
        }
        Body::Report { back, summary, sections } => {
            let w = css::width(&ctx, back, &BACK);
            let link = Rect::from_min_size(pos2(at.x, y), vec2(w, css::line_height(&ctx, back, &BACK)));
            asked.back |= parts::link_at(ui, "back", link, back, &BACK);
            y += link.height() + LINE_BELOW;
            y += line(ui, pos2(at.x, y), width, summary);
            for s in sections {
                y += section(&painter, pos2(at.x, y), width, s) + SECTION_GAP;
            }
        }
        Body::Browse => {}
    }
}

fn empty_box(ui: &mut Ui, at: egui::Pos2, width: f32, e: &Empty, asked: &mut Asked) -> f32 {
    let (h, clicked) = empty_list(ui, "content empty", at, width, e);
    if clicked.is_some() {
        asked.empty = clicked;
    }
    h
}

pub fn empty_list(ui: &mut Ui, salt: &str, at: egui::Pos2, width: f32, e: &Empty) -> (f32, Option<(usize, Rect)>) {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let h = empty_h(&ctx, e, width);
    css::boxed(
        &painter,
        "empty",
        Rect::from_min_size(at, vec2(width, h)),
        Look::fill(SURFACE).border(1.0, LINE_2).radius(st::R),
    );
    let text_at = pos2(at.x + 1.0 + BOX_PAD.x, at.y + 1.0 + BOX_PAD.y);
    let block = Block { at: text_at, width: width - 2.0 - 2.0 * BOX_PAD.x, max_lines: None };
    let text = css::paragraph(&painter, "empty.p", block, &e.text, &EMPTY_TEXT, FG_2);
    let mut x = text_at.x;
    let mut clicked = None;
    for (i, b) in e.buttons.iter().enumerate() {
        let w = parts::button_w(&ctx, &b.label);
        let r = Rect::from_min_size(pos2(x, text.max.y + EMPTY_GAP), vec2(w, super::settings::controls::BTN_H));
        if super::settings::controls::button(ui, egui::Id::new((salt, i)), r, b) {
            clicked = Some((i, r));
        }
        x += w + TOOLBAR_GAP;
    }
    (h, clicked)
}

fn section(painter: &egui::Painter, at: egui::Pos2, width: f32, s: &Section) -> f32 {
    let ctx = painter.ctx().clone();
    let label = css::text_block(painter, "label", at, width, &s.label, &LABEL, FG_3);
    let h = section_h(&ctx, s, width);
    let top = label.max.y + LABEL_BELOW;
    let r = Rect::from_min_max(pos2(at.x, top), pos2(at.x + width, at.y + h));
    css::boxed(painter, "report", r, Look::fill(SURFACE).border(1.0, LINE_2).radius(st::R));
    let mut y = top + 1.0 + REPORT_PAD.y;
    for (text, warn) in &s.lines {
        let block = Block {
            at: pos2(r.min.x + 1.0 + REPORT_PAD.x, y),
            width: width - 2.0 - 2.0 * REPORT_PAD.x,
            max_lines: None,
        };
        y = css::paragraph(painter, "report.line", block, text, &LINE_TEXT, if *warn { GOLD } else { FG_2 }).max.y;
    }
    h
}

#[cfg(test)]
mod tests {
    use eframe::egui::{TextureId, vec2};

    use super::*;
    use crate::ui::frame::Frame;
    use crate::ui::test_pass::{self as pass, SCREEN};

    fn row(id: &str, tile: &str, picture: Option<parts::Picture>) -> Row {
        Row {
            id: id.into(),
            tile: tile.into(),
            picture,
            title: format!("{tile} pack"),
            by: String::new(),
            version: "1.0.0".into(),
            ty: "Mod".into(),
            rest: String::new(),
            warn: String::new(),
            switch: Some(true),
            enabled: true,
        }
    }

    #[test]
    fn an_installed_mods_icon_fills_its_tile() {
        let ctx = pass::ctx();
        let icon = parts::Picture { texture: TextureId::User(77), size: vec2(64.0, 64.0) };
        let view = View {
            tab: ContentTab::Installed,
            lead: "",
            counts: [Some(2), None, None],
            toolbar: Vec::new(),
            body: Body::Rows {
                notice: None,
                lines: Vec::new(),
                rows: vec![row("mod:a", "IC", Some(icon)), row("mod:b", "NO", None)],
                empty: None,
                after: Vec::new(),
            },
        };
        let draw = |ui: &mut Ui| {
            page(ui, &Frame::new(SCREEN, 1.0, false), &view);
        };
        let shapes = pass::painted(&ctx, Vec::new(), draw);
        assert!(shapes.contains("User(77)"), "the icon is painted in its tile");
        let tiles: Vec<String> = pass::texts(&ctx, Vec::new(), draw).into_iter().map(|t| t.text).collect();
        assert!(tiles.iter().any(|t| t == "NO"), "a mod without an icon shows its initials: {tiles:?}");
        assert!(!tiles.iter().any(|t| t == "IC"), "a mod with an icon shows no initials: {tiles:?}");
    }
}
