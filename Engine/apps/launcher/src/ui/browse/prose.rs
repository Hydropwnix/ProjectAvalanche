use eframe::egui::{self, Id, Painter, Pos2, Rect, Ui, pos2, vec2};

use crate::markdown::{Block, Item, Markdown, Run, Table};
use crate::ui::css::{self, Look, Piece, Type};
use crate::ui::settings::layout;
use crate::ui::style::{self as st, CYAN, FG, FG_2, FG_3, FG_STRONG, LINE, LINE_2};

// PORT(choice): the creators' prose in the approved mockup's text styles: a paragraph as `.pagehead p` (14 px / 1.5,
// --fg-2; bold 600 --fg, italic slanted as Chrome synthesizes Geist's, struck --fg-3 with a line through the middle of
// its text, code as `code.path` mono 12 --fg, a link `.link` --cyan underlined under the pointer or the keys), 12
// below each block as a `.panel`'s p; a heading of level 1 as the Settings `h2` (28 px / 36), 2 as a `.panel h3` (500
// 18 px), 3 and on as a `.set`'s name (500 14 px), 22 above (none at the top) and 8 below as the Settings groups; a
// code block as `.log` (mono 12 / 19.2, --fg-3 on --bg-2 in a 1 px --line border r 6, padding 10 12, a line longer
// than the box wrapped); a quote behind the calm notice's 3 px --line-2 bar, 14 in; a list's marks (•, the numbers,
// [x] / [ ]) --fg-3 in the popover ticks' column (14 wide, 10 to the text); a rule a 1 px --line; a table's head in
// `.label`s, its cells 13 px / 1.5 --fg-2 in columns of one width 16 apart, its rows under 1 px --lines with 10 above
// and below as a `.row`; a word wider than its line broken inside, as the website's `.prose` has it (`overflow-wrap:
// anywhere`): a creator's text never leaves its box. The mockup shows no prose of a mod. The console had no launcher.
const TEXT: Type = Type::sans(400, 14.0).line(21.0).anywhere();
const CODE: Type = Type::mono(400, 12.0).anywhere();
const H1: Type = Type::sans(400, 28.0).line(36.0).anywhere();
const H2: Type = Type::sans(500, 18.0).anywhere();
const H3: Type = Type::sans(500, 14.0).anywhere();
const BELOW: f32 = 12.0;
const HEAD_ABOVE: f32 = 22.0;
const HEAD_BELOW: f32 = 8.0;
const QUOTE_BAR: f32 = 3.0;
const QUOTE_IN: f32 = 14.0;
const MARK_W: f32 = 14.0;
const MARK_GAP: f32 = 10.0;
const CELL: Type = Type::sans(400, 13.0).line(19.5).anywhere();
const HEAD: Type = Type::mono(500, 11.0).spacing(0.99).upper().anywhere();
const CELL_GAP: f32 = 16.0;
const ROW_PAD: f32 = 10.0;

struct Pen<'a> {
    ui: &'a mut Ui,
    id: Id,
    clicked: Option<String>,
    count: usize,
}

pub fn draw(ui: &mut Ui, id: Id, at: Pos2, width: f32, md: &Markdown) -> (f32, Option<String>) {
    let mut pen = Pen { ui, id, clicked: None, count: 0 };
    let mut y = at.y;
    for (i, block) in md.blocks.iter().enumerate() {
        y += pen.block(pos2(at.x, y), width, block, i == 0);
    }
    if md.truncated {
        y += pen.plain(pos2(at.x, y), width, "\u{2026}", FG_3);
    }
    (y - at.y, pen.clicked)
}

fn pieces(runs: &[Run], base: Type, plain: egui::Color32) -> Vec<(Piece<'_>, Option<&str>, bool)> {
    runs.iter()
        .map(|run| {
            let f = run.format;
            let mut ty = if f.code {
                CODE
            } else if f.bold {
                base.weight(600)
            } else {
                base
            };
            if f.italic {
                ty = ty.italic();
            }
            let color = if run.link.is_some() {
                CYAN
            } else if f.strike {
                FG_3
            } else if (f.code || f.bold) && plain == FG_2 {
                FG
            } else {
                plain
            };
            (Piece { text: &run.text, ty, color, path: None }, run.link.as_deref(), f.strike)
        })
        .collect()
}

fn broken(runs: &[Run]) -> Vec<Vec<Run>> {
    let mut out = vec![Vec::new()];
    for run in runs {
        for (i, part) in run.text.split('\n').enumerate() {
            if i > 0 {
                out.push(Vec::new());
            }
            if !part.is_empty()
                && let Some(last) = out.last_mut()
            {
                last.push(Run { text: part.to_owned(), format: run.format, link: run.link.clone() });
            }
        }
    }
    out
}

fn underline(painter: &Painter, span: Rect, ty: &Type) {
    let ppp = painter.ctx().pixels_per_point();
    let top = ((span.min.y + st::ascent_px(ty.size) + ty.size * 0.1) * ppp).round() / ppp;
    let thick = (ty.size * 0.05 * ppp).round().max(1.0) / ppp;
    painter.rect_filled(Rect::from_x_y_ranges(span.x_range(), top..=top + thick), 0.0, CYAN);
}

impl Pen<'_> {
    fn paragraph(&mut self, at: Pos2, width: f32, runs: &[Run], base: Type, plain: egui::Color32) -> f32 {
        let painter = self.ui.painter().clone();
        let line = base.line_height();
        let mut y = at.y;
        for runs in broken(runs) {
            let parts = pieces(&runs, base, plain);
            let list: Vec<Piece<'_>> = parts.iter().map(|(p, _, _)| p.clone()).collect();
            let block = css::Block { at: pos2(at.x, y), width, max_lines: None };
            let (rect, spans) = css::rich_spans(&painter, block, &list, &base, line);
            for (k, (i, span)) in spans.iter().enumerate() {
                let Some((piece, link, strike)) = parts.get(*i) else { continue };
                if *strike {
                    painter.hline(span.x_range(), span.center().y, egui::Stroke::new(1.0, FG_3));
                }
                if let Some(url) = link {
                    let id = self.id.with(("link", self.count, k));
                    let response = self.ui.interact(*span, id, egui::Sense::click());
                    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if response.hovered() || response.has_focus() {
                        underline(&painter, *span, &piece.ty);
                    }
                    if response.clicked() {
                        self.clicked = Some((*url).to_owned());
                    }
                    response.on_hover_text(*url);
                }
            }
            self.count += 1;
            y = rect.max.y.max(y + line);
        }
        y - at.y
    }

    fn plain(&mut self, at: Pos2, width: f32, text: &str, color: egui::Color32) -> f32 {
        let block = css::Block { at, width, max_lines: None };
        css::paragraph(self.ui.painter(), "prose.p", block, text, &TEXT, color).height() + BELOW
    }

    fn block(&mut self, at: Pos2, width: f32, block: &Block, first: bool) -> f32 {
        match block {
            Block::Heading { level, runs } => {
                let (ty, colour) = match level {
                    1 => (H1, FG_STRONG),
                    2 => (H2, FG_STRONG),
                    _ => (H3, FG),
                };
                let above = if first { 0.0 } else { HEAD_ABOVE };
                above + self.paragraph(pos2(at.x, at.y + above), width, runs, ty, colour) + HEAD_BELOW
            }
            Block::Paragraph(runs) => self.paragraph(at, width, runs, TEXT, FG_2) + BELOW,
            Block::Code(text) => self.code(at, width, text) + BELOW,
            Block::Quote(blocks) => {
                let inset = QUOTE_BAR + QUOTE_IN;
                let h = self.blocks(pos2(at.x + inset, at.y), width - inset, blocks);
                let bar = Rect::from_min_size(at, vec2(QUOTE_BAR, (h - BELOW).max(0.0)));
                self.ui.painter().rect_filled(css::snapped(self.ui.ctx(), bar), 0.0, LINE_2);
                h
            }
            Block::List { start, items } => self.list(at, width, *start, items),
            Block::Rule => {
                let r = Rect::from_min_size(at, vec2(width, 1.0));
                self.ui.painter().rect_filled(css::snapped(self.ui.ctx(), r), 0.0, LINE);
                1.0 + BELOW
            }
            Block::Table(t) => self.table(at, width, t) + BELOW,
            Block::Footnote { label, blocks } => {
                let head = self.plain(at, width, &format!("[{label}]"), FG_3) - BELOW;
                let inset = MARK_W + MARK_GAP;
                head + self.blocks(pos2(at.x + inset, at.y + head), width - inset, blocks)
            }
            Block::Elided => self.plain(at, width, "\u{2026}", FG_3),
        }
    }

    fn blocks(&mut self, at: Pos2, width: f32, blocks: &[Block]) -> f32 {
        let mut y = at.y;
        for (i, b) in blocks.iter().enumerate() {
            y += self.block(pos2(at.x, y), width, b, i == 0);
        }
        y - at.y
    }
}

impl Pen<'_> {
    fn list(&mut self, at: Pos2, width: f32, start: Option<u64>, items: &[Item]) -> f32 {
        let ctx = self.ui.ctx().clone();
        let marks: Vec<String> = items
            .iter()
            .enumerate()
            .map(|(i, item)| match (start, item.task) {
                (_, Some(true)) => "[x]".to_owned(),
                (_, Some(false)) => "[ ]".to_owned(),
                (Some(start), None) => format!("{}.", start.saturating_add(i as u64)),
                (None, None) => "\u{2022}".to_owned(),
            })
            .collect();
        let column = marks.iter().map(|m| css::width(&ctx, m, &TEXT)).fold(MARK_W, f32::max) + MARK_GAP;
        let mut y = at.y;
        for (item, mark) in items.iter().zip(&marks) {
            let painter = self.ui.painter().clone();
            css::draw_text(&painter, pos2(at.x, y), mark, &TEXT, FG_3);
            let h = self.blocks(pos2(at.x + column, y), width - column, &item.blocks);
            y += h.max(TEXT.line_height() + BELOW);
        }
        y - at.y
    }

    fn code(&mut self, at: Pos2, width: f32, text: &str) -> f32 {
        let ctx = self.ui.ctx().clone();
        let painter = self.ui.painter().clone();
        let [pad_y, pad_x] = layout::LOG_PAD;
        let inner = (width - 2.0 - 2.0 * pad_x).max(1.0);
        let mut rows = Vec::new();
        for source in text.lines() {
            let source = source.replace('\t', "        ");
            let measure = |r: std::ops::Range<usize>| css::width(&ctx, &source[r], &layout::LOG);
            let ranges = crate::ui::line_break::fill(&source, inner, true, measure);
            if ranges.is_empty() {
                rows.push(String::new());
            }
            rows.extend(ranges.into_iter().map(|r| source[r].to_owned()));
        }
        let h = 2.0 + 2.0 * pad_y + rows.len().max(1) as f32 * layout::LOG.line_height();
        let rect = Rect::from_min_size(at, vec2(width, h));
        css::boxed(&painter, "prose.log", rect, Look::fill(st::BG_2).border(1.0, LINE).radius(st::R_SM));
        css::draw_lines(&painter, at + vec2(1.0 + pad_x, 1.0 + pad_y), &rows, &layout::LOG, FG_3);
        h
    }

    fn table(&mut self, at: Pos2, width: f32, t: &Table) -> f32 {
        let ctx = self.ui.ctx().clone();
        let columns = t.rows.iter().map(Vec::len).chain([t.head.len()]).max().unwrap_or(0);
        if columns == 0 {
            return 0.0;
        }
        let col_w = ((width - CELL_GAP * (columns as f32 - 1.0)) / columns as f32).max(1.0);
        let x = |i: usize| at.x + i as f32 * (col_w + CELL_GAP);
        let mut y = at.y;
        if !t.head.is_empty() {
            let painter = self.ui.painter().clone();
            let mut h: f32 = 0.0;
            for (i, cell) in t.head.iter().enumerate() {
                let words: String = cell.iter().map(|r| r.text.as_str()).collect();
                let block = css::Block { at: pos2(x(i), y + ROW_PAD), width: col_w, max_lines: None };
                h = h.max(css::paragraph(&painter, "prose.th", block, &words, &HEAD, FG_3).height());
            }
            y += h + 2.0 * ROW_PAD;
        }
        for row in &t.rows {
            let line = Rect::from_min_size(pos2(at.x, y), vec2(width, 1.0));
            self.ui.painter().rect_filled(css::snapped(&ctx, line), 0.0, LINE);
            let mut h: f32 = 0.0;
            for (i, cell) in row.iter().enumerate() {
                h = h.max(self.paragraph(pos2(x(i), y + 1.0 + ROW_PAD), col_w, cell, CELL, FG_2));
            }
            y += 1.0 + h + 2.0 * ROW_PAD;
        }
        y - at.y
    }
}
