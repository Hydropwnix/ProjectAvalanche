use eframe::egui::{Context, Rect, pos2, vec2};

use super::controls;
use super::table::{Row, Table};
use crate::ui::css::{self, Type};

// PORT(choice): the Settings column of the approved mockup, styles.css: `h2` 28 px 400 (its line 36), `.lead` 14 px
// with line height 1.5, 6 above and 18 below; `.group` labels (mono 500 11 px, .09em, upper case) 22 above and 8 below;
// `.set` a wrapping flex row with gaps 10 and 24, at least 60 high with 10 above and below and a 1 px --line top
// border; its `.l` growing from 260 px, `b` 500 14 px, `span` 13 px with line height 1.4 3 below it, `code.path` mono
// 12 px at most 440 wide 2 above and 3 below; `.c` at the right, centred; `.reset` 18 below, 13 px, on a line of the
// page's 16 px type (Geist's ascent 16 and descent 5: 36 with the margin); `.notice` 13 px with line height 1.45,
// padding 10 14 inside its 1 px border and 3 px gold left one (the mockup's Settings has no notice: one under the lead
// is the launcher's own, for the settings file's notes and a failed save, 18 above the rows). The console had no
// launcher.
pub const H2: Type = Type::sans(400, 28.0);
const H2_H: f32 = 36.0;
pub const LEAD: Type = Type::sans(400, 14.0).line(21.0);
const LEAD_TOP: f32 = 6.0;
const LEAD_BOTTOM: f32 = 18.0;
pub const GROUP: Type = Type::mono(500, 11.0).spacing(0.99).upper();
const GROUP_TOP: f32 = 22.0;
const GROUP_BOTTOM: f32 = 8.0;
const ROW_GAP: f32 = 10.0;
const COL_GAP: f32 = 24.0;
const ROW_MIN_H: f32 = 60.0;
const ROW_PAD: f32 = 10.0;
const ROW_BORDER: f32 = 1.0;
const L_BASIS: f32 = 260.0;
pub const NAME: Type = Type::sans(500, 14.0);
pub const DESC: Type = Type::sans(400, 13.0).line(18.2);
const DESC_TOP: f32 = 3.0;
pub const PATH: Type = Type::mono(400, 12.0);
pub const PATH_MAX_W: f32 = 440.0;
const PATH_TOP: f32 = 2.0;
const PATH_BOTTOM: f32 = 3.0;
pub const RESET: Type = Type::sans(400, 13.0);
const RESET_TOP: f32 = 18.0;
const PAGE_TYPE: f32 = 16.0;
pub const NOTICE: Type = Type::sans(400, 13.0).line(18.85);
pub const NOTICE_PAD: [f32; 4] = [10.0, 14.0, 10.0, 14.0];
pub const NOTICE_LEFT: f32 = 3.0;
const NOTICE_BOTTOM: f32 = 18.0;
// PORT(choice): a row's log (the output of a tool's start, a benchmark's report) as the mockup's `.log`, styles.css
// (mono 12 px with line height 1.6, --fg-3 on --bg-2, a 1 px --line border r 6, padding 10 12, 12 below the row's
// line), at most 240 high (it scrolls; the mockup's Hosting log has no height: the launcher's choice). The console had
// no launcher.
pub const LOG: Type = Type::mono(400, 12.0).line(19.2);
pub const LOG_PAD: [f32; 2] = [10.0, 12.0];
const LOG_TOP: f32 = 12.0;
pub const LOG_MAX_H: f32 = 240.0;

pub fn log_rows(ctx: &Context, text: &str, width: f32) -> (std::sync::Arc<crate::ui::log_rows::Rows>, f32) {
    let inner = width - 2.0 - 2.0 * LOG_PAD[1];
    let rows = crate::ui::log_rows::rows(ctx, text.lines(), inner, &LOG);
    let h = rows.rows.len().max(1) as f32 * LOG.line_height() + 2.0 * LOG_PAD[0] + 2.0;
    if h <= LOG_MAX_H {
        return (rows, h);
    }
    (crate::ui::log_rows::rows(ctx, text.lines(), inner - super::scroll::BAR, &LOG), LOG_MAX_H)
}

#[derive(Clone, Debug, PartialEq)]
pub struct RowBox {
    pub set: Rect,
    pub l: Rect,
    pub name: Option<Rect>,
    pub path: Option<Rect>,
    pub desc: Option<(Rect, Vec<String>)>,
    pub c: Rect,
    pub orig: Option<Rect>,
    pub control: Rect,
    pub log: Option<Rect>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    H2(Rect),
    Lead(Rect),
    Notice(Rect),
    Group(Rect, usize),
    Row(usize, usize, RowBox),
    Reset(Rect),
}

pub struct Placed {
    pub parts: Vec<Part>,
    pub height: f32,
}

struct LBlock {
    height: f32,
    name: Option<Rect>,
    path: Option<Rect>,
    desc: Option<(Rect, Vec<String>)>,
}

fn l_block(ctx: &Context, row: &Row, width: f32) -> LBlock {
    let mut y = 0.0;
    let name = (!row.name.is_empty()).then(|| {
        let h = css::line_height(ctx, &row.name, &NAME);
        let r = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, h));
        y = h;
        r
    });
    let has_desc = row.path.is_some() || !row.desc.is_empty();
    if !has_desc {
        return LBlock { height: y, name, path: None, desc: None };
    }
    let top = y + DESC_TOP.max(if row.path.is_some() { PATH_TOP } else { 0.0 });
    let mut inner = top;
    let path = row.path.as_ref().map(|p| {
        let h = css::line_height(ctx, p, &PATH);
        let r = Rect::from_min_size(pos2(0.0, inner), vec2(width.min(PATH_MAX_W), h));
        inner += h + PATH_BOTTOM;
        r
    });
    let lines = if row.desc.is_empty() { Vec::new() } else { css::lines(ctx, &row.desc, &DESC, width) };
    let text_h = lines.len() as f32 * DESC.line_height();
    let bottom = if lines.is_empty() && path.is_some() { inner } else { inner + text_h };
    let desc_top = y + DESC_TOP;
    let desc = Rect::from_min_max(pos2(0.0, desc_top), pos2(width, bottom));
    LBlock { height: bottom, name, path, desc: Some((desc, lines)) }
}

fn c_size(ctx: &Context, row: &Row) -> (f32, f32) {
    let (cw, ch) = (controls::width(ctx, &row.control), controls::height(ctx, &row.control));
    match row.original {
        true => {
            let o = controls::orig_size(ctx);
            (o.x + controls::ORIG_GAP + cw, o.y.max(ch))
        }
        false => (cw, ch),
    }
}

pub fn row_box(ctx: &Context, row: &Row, top: f32, width: f32) -> RowBox {
    let (cw, ch) = c_size(ctx, row);
    let content_top = top + ROW_BORDER + ROW_PAD;
    let one_line = L_BASIS + COL_GAP + cw <= width;
    let l_w = if one_line { width - COL_GAP - cw } else { width };
    let LBlock { height: l_h, name, path, desc } = l_block(ctx, row, l_w);
    let min_inner = ROW_MIN_H - 2.0 * ROW_PAD - ROW_BORDER;
    let (l_y, c_x, c_y, lines_h) = if one_line {
        let line = l_h.max(ch).max(min_inner);
        (content_top + (line - l_h) / 2.0, width - cw, content_top + (line - ch) / 2.0, line)
    } else {
        let used = l_h + ROW_GAP + ch;
        let extra = (min_inner - used).max(0.0) / 2.0;
        let l_line = l_h + extra;
        (
            content_top + (l_line - l_h) / 2.0,
            width - cw,
            content_top + l_line + ROW_GAP + extra / 2.0,
            used.max(min_inner),
        )
    };
    let mut bottom = content_top + lines_h;
    let log = row.log.as_ref().map(|text| {
        let h = log_rows(ctx, text, width).1;
        let r = Rect::from_min_size(pos2(0.0, bottom + ROW_GAP + LOG_TOP), vec2(width, h));
        bottom = r.max.y;
        r
    });
    let at = |r: Rect| r.translate(vec2(0.0, l_y));
    let c = Rect::from_min_size(pos2(c_x, c_y), vec2(cw, ch));
    let (orig, control) = match row.original {
        true => {
            let o = controls::orig_size(ctx);
            let orig = Rect::from_min_size(pos2(c.min.x, c.center().y - o.y / 2.0), o);
            let cw_only = controls::width(ctx, &row.control);
            let chh = controls::height(ctx, &row.control);
            (Some(orig), Rect::from_min_size(pos2(c.max.x - cw_only, c.center().y - chh / 2.0), vec2(cw_only, chh)))
        }
        false => (None, c),
    };
    RowBox {
        set: Rect::from_min_max(pos2(0.0, top), pos2(width, bottom + ROW_PAD)),
        l: Rect::from_min_size(pos2(0.0, l_y), vec2(l_w, l_h)),
        name: name.map(at),
        path: path.map(at),
        desc: desc.map(|(r, lines)| (at(r), lines)),
        c,
        orig,
        control,
        log,
    }
}

fn notice_h(ctx: &Context, text: &str, width: f32) -> f32 {
    let inner = width - NOTICE_PAD[1] - NOTICE_PAD[3] - 1.0 - NOTICE_LEFT;
    css::paragraph_height(ctx, text, &NOTICE, inner, None) + NOTICE_PAD[0] + NOTICE_PAD[2] + 2.0
}

pub fn place(ctx: &Context, title: &str, table: &Table, resets: bool, width: f32) -> Placed {
    let mut parts = Vec::new();
    let h2 = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, H2_H.max(css::line_height(ctx, title, &H2))));
    parts.push(Part::H2(h2));
    let lead_h = css::paragraph_height(ctx, &table.lead, &LEAD, width, None);
    let lead = Rect::from_min_size(pos2(0.0, h2.max.y + LEAD_TOP), vec2(width, lead_h));
    parts.push(Part::Lead(lead));
    let mut y = lead.max.y;
    let mut margin = LEAD_BOTTOM;
    if let Some(text) = &table.notice {
        let r = Rect::from_min_size(pos2(0.0, y + margin), vec2(width, notice_h(ctx, text, width)));
        parts.push(Part::Notice(r));
        y = r.max.y;
        margin = NOTICE_BOTTOM;
    }
    for (g, group) in table.groups.iter().enumerate() {
        if !group.label.is_empty() {
            let h = css::line_height(ctx, &group.label, &GROUP);
            let r = Rect::from_min_size(pos2(0.0, y + margin.max(GROUP_TOP)), vec2(width, h));
            parts.push(Part::Group(r, g));
            y = r.max.y;
            margin = GROUP_BOTTOM;
        }
        for (i, row) in group.rows.iter().enumerate() {
            let b = row_box(ctx, row, y + margin, width);
            y = b.set.max.y;
            margin = 0.0;
            parts.push(Part::Row(g, i, b));
        }
    }
    let mut height = y;
    if resets {
        let w = css::width(ctx, RESET_TEXT, &RESET);
        let h = css::line_height(ctx, RESET_TEXT, &RESET);
        let r = Rect::from_min_size(pos2(0.0, y + margin + RESET_TOP), vec2(w, h));
        parts.push(Part::Reset(r));
        let (_, d) = crate::ui::style::Face::Geist(400).metrics(PAGE_TYPE);
        let (ra, _) = crate::ui::style::Face::Geist(400).metrics(RESET.size);
        height = r.min.y + ra + d.max(h - ra);
    }
    Placed { parts, height }
}

// PORT(choice): the reset link's words, the approved mockup's app.js `openSection` ("Reset this section to the
// original"), under Display, Graphics, Audio and Gameplay. The console had no launcher.
pub const RESET_TEXT: &str = "Reset this section to the original";
