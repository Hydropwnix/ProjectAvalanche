use eframe::egui::{self, Color32, CursorIcon, Id, Painter, Rect, Sense, Ui, pos2, vec2};

use super::css::{self, Block, Look, Piece, Type};
use super::frame::{FOOTER_H, Frame, MARGIN_L, PAGE_TOP};
use super::settings::controls;
use super::settings::table::Button;
use super::style::{self as st, CYAN, FG, FG_2, FG_3, FG_STRONG, GOLD, LINE, LINE_2, SURFACE, SURFACE_2, SURFACE_3};

// PORT(choice): the approved mockup's page frame, styles.css `.inner` (24 below the top bar, 56 from both sides, 16 above
// the footer, scrolling as a whole) and `.pagehead` (the title 28 px Geist 400, its line 14 px --fg-2 6 below it, the
// toolbar's 40-high buttons 8 apart at the bottom right, 18 to what follows). The console had no launcher.
const INNER_TOP: f32 = 24.0;
const INNER_BOTTOM: f32 = 16.0;
const INNER_X: f32 = MARGIN_L;
pub const H2: Type = Type::sans(400, 28.0);
pub const LEAD: Type = Type::sans(400, 14.0);
const LEAD_TOP: f32 = 6.0;
const HEAD_BELOW: f32 = 18.0;
const TOOLBAR_GAP: f32 = 8.0;
const BTN_PAD: f32 = 16.0;
const BTN_TEXT: Type = Type::sans(500, 14.0);

pub fn inner(f: &Frame) -> Rect {
    let h = f.h() - FOOTER_H - INNER_BOTTOM - PAGE_TOP - INNER_TOP;
    f.rect(INNER_X, PAGE_TOP + INNER_TOP, f.w() - 2.0 * INNER_X, h)
}

pub fn button_w(ctx: &egui::Context, label: &str) -> f32 {
    css::width(ctx, label, &BTN_TEXT) + 2.0 * BTN_PAD + 2.0
}

pub fn toolbar_w(ctx: &egui::Context, buttons: &[Button]) -> f32 {
    let gaps = TOOLBAR_GAP * buttons.len().saturating_sub(1) as f32;
    buttons.iter().map(|b| button_w(ctx, &b.label)).sum::<f32>() + gaps
}

fn head_text_w(ctx: &egui::Context, title: &str, lead: &str, width: f32, toolbar: f32) -> f32 {
    let natural = css::width(ctx, lead, &LEAD).max(css::width(ctx, title, &H2));
    natural.min(width - toolbar)
}

pub fn head_h(ctx: &egui::Context, title: &str, lead: &str, width: f32, buttons: &[Button]) -> f32 {
    let text_w = head_text_w(ctx, title, lead, width, toolbar_w(ctx, buttons));
    let text = css::line_height(ctx, title, &H2) + LEAD_TOP + css::paragraph_height(ctx, lead, &LEAD, text_w, None);
    let tools = if buttons.is_empty() { 0.0 } else { controls::BTN_H };
    text.max(tools) + HEAD_BELOW
}

// PORT(choice): the mockup's toolbar buttons wrap their labels at the small window ("Install from file…" in two lines
// that overflow the 40-high button, reference content-small.png); here a button keeps its label on one line
// (`white-space: nowrap`) and the head's text column gives the room. The console had no launcher.
#[derive(Default)]
pub struct HeadOut {
    pub clicked: Option<(usize, Rect)>,
    pub buttons: Vec<Rect>,
}

pub fn head(ui: &mut Ui, at: egui::Pos2, width: f32, title: &str, lead: &str, buttons: &[Button]) -> HeadOut {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let tools_w = toolbar_w(&ctx, buttons);
    let text_w = head_text_w(&ctx, title, lead, width, tools_w);
    let h2_h = css::line_height(&ctx, title, &H2);
    let lead_h = css::paragraph_height(&ctx, lead, &LEAD, text_w, None);
    let text_h = h2_h + LEAD_TOP + lead_h;
    let head_h = text_h.max(if buttons.is_empty() { 0.0 } else { controls::BTN_H });
    css::record(&ctx, css::Element::area("pagehead", Rect::from_min_size(at, vec2(width, head_h))));
    let text_top = at.y + head_h - text_h;
    css::record(
        &ctx,
        css::Element::area("pagehead.div", Rect::from_min_size(pos2(at.x, text_top), vec2(text_w, text_h))),
    );
    css::text_block(&painter, "pagehead.h2", pos2(at.x, text_top), text_w, title, &H2, FG);
    let block = Block { at: pos2(at.x, text_top + h2_h + LEAD_TOP), width: text_w, max_lines: None };
    css::paragraph(&painter, "pagehead.p", block, lead, &LEAD, FG_2);
    let mut out = HeadOut::default();
    let mut x = at.x + width - tools_w;
    let y = at.y + head_h - controls::BTN_H;
    if !buttons.is_empty() {
        css::record(
            &ctx,
            css::Element::area("toolbar", Rect::from_min_size(pos2(x, y), vec2(tools_w, controls::BTN_H))),
        );
    }
    for (i, b) in buttons.iter().enumerate() {
        let w = button_w(&ctx, &b.label);
        let r = Rect::from_min_size(pos2(x, y), vec2(w, controls::BTN_H));
        if controls::button(ui, Id::new(("pagehead btn", title, i)), r, b) {
            out.clicked = Some((i, r));
        }
        out.buttons.push(r);
        x += w + TOOLBAR_GAP;
    }
    out
}

// PORT(choice): the approved mockup's sub-tabs, styles.css `.subtabs` (24 apart, each 10 above and below its 14 px
// --fg-2 label, the open one --fg-strong over a 2 px --cyan bar on the 1 px --line under them all, a count in 12 px
// Geist Mono --fg-3 6 after the label, 16 to what follows). The console had no launcher.
const TAB_GAP: f32 = 24.0;
const TAB_PAD: f32 = 10.0;
const TAB: Type = Type::sans(400, 14.0);
const TAB_COUNT: Type = Type::mono(400, 12.0);
const TAB_COUNT_GAP: f32 = 6.0;
const TABS_BELOW: f32 = 16.0;

pub fn subtabs_h(ctx: &egui::Context) -> f32 {
    TAB_PAD * 2.0 + css::line_height(ctx, "Installed", &TAB) + 1.0 + TABS_BELOW
}

fn on_baseline(top: f32, base: &Type, ty: &Type) -> f32 {
    let (a, _) = st::Face::chain(base.family, base.weight, false)[0].metrics(base.size);
    let (b, _) = st::Face::chain(ty.family, ty.weight, false)[0].metrics(ty.size);
    top + a - b
}

pub fn subtabs(ui: &mut Ui, at: egui::Pos2, width: f32, tabs: &[(&str, Option<usize>)], on: usize) -> Option<usize> {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let line = css::line_height(&ctx, "Installed", &TAB);
    let h = TAB_PAD * 2.0 + line;
    let bar = Rect::from_min_size(pos2(at.x, at.y + h), vec2(width, 1.0));
    painter.rect_filled(css::snapped(&ctx, bar), 0.0, LINE);
    css::record(&ctx, css::Element::area("subtabs", Rect::from_min_size(at, vec2(width, h + 1.0))));
    let mut x = at.x;
    let mut clicked = None;
    for (i, (label, count)) in tabs.iter().enumerate() {
        let count = count.map(|n| n.to_string());
        let label_w = css::width(&ctx, label, &TAB);
        let count_w = count.as_ref().map_or(0.0, |c| TAB_COUNT_GAP + css::width(&ctx, c, &TAB_COUNT));
        let span = Rect::from_min_size(pos2(x, at.y), vec2(label_w + count_w, h));
        let response =
            ui.interact(span, Id::new(("subtab", i, *label)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let colour = if i == on { FG_STRONG } else { FG_2 };
        let path = if i == on { "subtabs.span.on" } else { "subtabs.span" };
        css::draw_text(&painter, pos2(x, at.y + TAB_PAD), label, &TAB, colour);
        css::record(&ctx, css::Element::text(path, span, label, &TAB, colour));
        if let Some(c) = &count {
            let top = on_baseline(at.y + TAB_PAD, &TAB, &TAB_COUNT);
            css::text(&painter, "subtabs.em", pos2(x + label_w + TAB_COUNT_GAP, top), c, &TAB_COUNT, FG_3);
        }
        if i == on {
            let under = Rect::from_min_size(pos2(span.min.x, span.max.y - 1.0), vec2(span.width(), 2.0));
            painter.rect_filled(css::snapped(&ctx, under), 0.0, CYAN);
        }
        if response.clicked() {
            clicked = Some(i);
        }
        x = span.max.x + TAB_GAP;
    }
    clicked
}

// PORT(choice): the approved mockup's notice, styles.css `.notice` (padding 10 14 inside a 1 px gold border, 3 px on the
// left, 13 px / 1.45 --fg on --gold-soft, its bold lead 600 --gold, 10 between its parts, the link at its right end)
// with 14 below it (index.html's inline margin). The console had no launcher.
const NOTICE: Type = Type::sans(400, 13.0).line(18.85);
const NOTICE_PAD: egui::Vec2 = vec2(14.0, 10.0);
const NOTICE_GAP: f32 = 10.0;
const NOTICE_BELOW: f32 = 14.0;

pub struct Notice<'a> {
    pub bold: &'a str,
    pub text: &'a str,
    pub link: &'a str,
    pub warn: bool,
}

// PORT(choice): Content's summary of what the game will load when nothing warns (the approved design's "a one-line
// summary that opens the detail"): the notice's box and type with the mockup's calm colours, --surface inside a 1 px --line-2
// border, 3 px --line-2 on the left, the bold lead --fg-strong; the mockup draws only the gold notice. The console had
// no launcher.
fn calm(painter: &egui::Painter, rect: Rect, path: &str) {
    let line = (1.0, st::LINE_2);
    let look =
        super::vector::Bordered { fill: st::SURFACE, sides: [line, line, line, (3.0, st::LINE_2)], radius: st::R_SM };
    super::vector::bordered(painter, rect, look);
    let recorded = css::Look::fill(st::SURFACE).border(1.0, st::LINE_2).radius(st::R_SM);
    css::record(painter.ctx(), css::Element::area(path, rect).with_look(&recorded));
}

fn notice_widths(ctx: &egui::Context, n: &Notice<'_>, width: f32) -> (f32, f32, f32) {
    let inner = width - 1.0 - 3.0 - 2.0 * NOTICE_PAD.x;
    let b = if n.bold.is_empty() { 0.0 } else { css::width(ctx, n.bold, &NOTICE.weight(600)) };
    let l = if n.link.is_empty() { 0.0 } else { css::width(ctx, n.link, &NOTICE) };
    let gaps = NOTICE_GAP * ([b, l].iter().filter(|w| **w > 0.0).count() as f32);
    (b, (inner - b - l - gaps).max(0.0), l)
}

pub fn notice_h(ctx: &egui::Context, n: &Notice<'_>, width: f32) -> f32 {
    let (_, text_w, _) = notice_widths(ctx, n, width);
    let lines = css::lines(ctx, n.text, &NOTICE, text_w).len().max(1) as f32;
    2.0 + 2.0 * NOTICE_PAD.y + lines * NOTICE.line_height() + NOTICE_BELOW
}

pub fn notice(ui: &mut Ui, at: egui::Pos2, width: f32, n: &Notice<'_>) -> bool {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let (b_w, text_w, l_w) = notice_widths(&ctx, n, width);
    let h = notice_h(&ctx, n, width) - NOTICE_BELOW;
    let rect = Rect::from_min_size(at, vec2(width, h));
    match n.warn {
        true => super::play_page::notice(&painter, rect, "notice"),
        false => calm(&painter, rect, "notice.calm"),
    }
    let top = at.y + 1.0 + NOTICE_PAD.y;
    let mut x = at.x + 3.0 + NOTICE_PAD.x;
    if b_w > 0.0 {
        let colour = if n.warn { GOLD } else { st::FG_STRONG };
        css::text(&painter, "notice.b", pos2(x, top), n.bold, &NOTICE.weight(600), colour);
        x += b_w + NOTICE_GAP;
    }
    if !n.text.is_empty() {
        css::paragraph(
            &painter,
            "notice.text",
            Block { at: pos2(x, top), width: text_w, max_lines: None },
            n.text,
            &NOTICE,
            FG,
        );
    }
    if l_w <= 0.0 {
        return false;
    }
    let link = Rect::from_min_size(pos2(rect.max.x - 1.0 - NOTICE_PAD.x - l_w, top), vec2(l_w, NOTICE.line_height()));
    link_at(ui, "notice.link", link, n.link, &NOTICE)
}

pub fn link_at(ui: &mut Ui, path: &str, rect: Rect, text: &str, ty: &Type) -> bool {
    link_id(ui, Id::new(("link", path, text)), path, rect, text, ty)
}

pub fn link_id(ui: &mut Ui, id: Id, path: &str, rect: Rect, text: &str, ty: &Type) -> bool {
    let painter = ui.painter().clone();
    let response = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    css::text(&painter, path, rect.min, text, ty, CYAN);
    if response.hovered() || response.has_focus() {
        css::underline(&painter, rect, ty, rect.height(), CYAN);
    }
    response.clicked()
}

pub fn link_block(ui: &mut Ui, path: &str, rect: Rect, text: &str, ty: &Type) -> bool {
    let painter = ui.painter().clone();
    let response =
        ui.interact(rect, Id::new(("link", path, text)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    css::text_block(&painter, path, rect.min, rect.width(), text, ty, CYAN);
    if response.hovered() {
        let under = Rect::from_min_size(rect.min, vec2(css::width(ui.ctx(), text, ty), rect.height()));
        css::underline(&painter, under, ty, rect.height(), CYAN);
    }
    response.clicked()
}

// PORT(choice): the approved mockup's list, styles.css `.rows` (a 1 px --line-2 border, r 10, on --surface) of `.row`s
// (at least 64 high, padding 10 16, 14 between the parts, a 1 px --line above all but the first, --surface-2 under the
// pointer): the `.tile` 44 × 44 r 8 on --surface-3 with 600 14 px Geist Mono --cyan initials, the text (its title 500
// 14 px, "by …" 13 px --fg-3 6 after it, the version 12 px Geist Mono --fg-3 8 after that; the type line 3 below, 13 px
// --fg-3 with the type --fg-2), the `.switch`, the `.more` 32 × 32 r 6 with an 18 px --fg-2 "⋯" (--surface-3 under the
// pointer). The first line's box is 21 high with the title 2 below its top (Chrome's line of 14 px Geist with 12 px Geist
// Mono on it, measured in the reference: `.t` 41 high, `b` at +2, the type line at +24). A title longer than its room
// ends in "…" on its line (the mockup's titles all fit; Chrome would wrap it); it gives way to the author line and the
// version down to half the text box, past that the author line and then the version end in "…" at the box's end, so
// a long author list from a mod's manifest or the index stays in its box. The type line wraps as Chrome wraps
// `.row .t div` (the row grows, its parts centred), and a word wider than the line breaks inside it rather than
// leaving the box (a warning can carry a path or a vault error of up to 240 characters). The console had no launcher.
const ROW_MIN_H: f32 = 64.0;
const ROW_PAD: egui::Vec2 = vec2(16.0, 10.0);
const ROW_GAP: f32 = 14.0;
const TILE: f32 = 44.0;
const TILE_R: f32 = 8.0;
const TILE_TEXT: Type = Type::mono(600, 14.0);
const TITLE: Type = Type::sans(500, 14.0);
const BY: Type = Type::sans(400, 13.0);
const BY_GAP: f32 = 6.0;
const VERSION: Type = Type::mono(400, 12.0);
const VERSION_GAP: f32 = 8.0;
const LINE1_H: f32 = 21.0;
const TITLE_TOP: f32 = 2.0;
const LINE2_TOP: f32 = 3.0;
const TYPE_LINE: Type = Type::sans(400, 13.0);
const MORE: f32 = 32.0;
const MORE_TEXT: Type = Type::sans(400, 18.0);

pub struct RowText<'a> {
    pub tile: &'a str,
    pub picture: Option<Picture>,
    pub title: &'a str,
    pub by: &'a str,
    pub version: &'a str,
    pub ty: &'a str,
    pub rest: &'a str,
    pub warn: &'a str,
    pub switch: Option<bool>,
    pub enabled: bool,
    pub action: Option<&'a Button>,
    pub more: bool,
    pub open: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picture {
    pub texture: egui::TextureId,
    pub size: egui::Vec2,
}

pub fn tile(painter: &Painter, at: egui::Pos2, initials: &str, picture: Option<Picture>) -> Rect {
    let ctx = painter.ctx();
    let tile = Rect::from_min_size(at, vec2(TILE, TILE));
    let tile_look = Look::fill(SURFACE_3).radius(TILE_R);
    css::fill_box(painter, tile, tile_look);
    match picture {
        Some(p) => {
            paint_picture(painter, tile, p, TILE_R);
            css::record(ctx, css::Element::area("tile", tile).with_look(&tile_look));
        }
        None => {
            let (tw, th) = (css::width(ctx, initials, &TILE_TEXT), css::line_height(ctx, initials, &TILE_TEXT));
            let at = pos2(tile.center().x - tw / 2.0, tile.center().y - th / 2.0);
            css::draw_text(painter, at, initials, &TILE_TEXT, CYAN);
            css::record(ctx, css::Element::text("tile", tile, initials, &TILE_TEXT, CYAN).with_look(&tile_look));
        }
    }
    tile
}

pub const TILE_SIDE: f32 = TILE;

pub fn paint_picture(painter: &Painter, rect: Rect, picture: Picture, radius: f32) {
    let rect = css::snapped(painter.ctx(), rect);
    let uv = super::shapes::cover_uv(picture.size, rect.size(), vec2(0.5, 0.5));
    let shape = egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(picture.texture, uv);
    painter.add(shape);
}

pub struct RowOut {
    pub switched: Option<bool>,
    pub more: Option<Rect>,
    pub more_at: Rect,
    pub action: bool,
    pub opened: bool,
}

pub fn row_h(ctx: &egui::Context, first: bool, width: f32, r: &RowText<'_>) -> f32 {
    let t = text_h(ctx, r, text_w(ctx, width, r));
    (t + 2.0 * ROW_PAD.y).max(ROW_MIN_H) + if first { 0.0 } else { 1.0 }
}

fn text_w(ctx: &egui::Context, width: f32, r: &RowText<'_>) -> f32 {
    let mut used = 2.0 * ROW_PAD.x;
    if r.more {
        used += MORE + ROW_GAP;
    }
    if let Some(b) = r.action {
        used += button_w(ctx, &b.label) + ROW_GAP;
    }
    if r.switch.is_some() {
        used += controls::SWITCH.x + ROW_GAP;
    }
    if !r.tile.is_empty() || r.picture.is_some() {
        used += TILE + ROW_GAP;
    }
    (width - used).max(0.0)
}

fn text_h(ctx: &egui::Context, r: &RowText<'_>, width: f32) -> f32 {
    let type_h = type_line(r, |pieces, own| {
        let line = css::line_height(ctx, own, &TYPE_LINE);
        css::rich_height(ctx, pieces, width, line).max(line)
    });
    LINE1_H + LINE2_TOP + type_h
}

fn type_line<R>(r: &RowText<'_>, f: impl FnOnce(&[Piece<'_>], &str) -> R) -> R {
    let sep = if r.warn.is_empty() || r.rest.is_empty() && r.ty.is_empty() { "" } else { " \u{b7} " };
    let rest = format!("{}{sep}", r.rest);
    let words = TYPE_LINE.anywhere();
    let pieces = [
        piece(r.ty, words, FG_2, Some("t.ty")),
        piece(&rest, words, FG_3, None),
        piece(r.warn, words, GOLD, Some("t.warn")),
    ];
    let pieces: Vec<Piece<'_>> = pieces.into_iter().filter(|p| !p.text.is_empty()).collect();
    f(&pieces, &format!("{}{rest}", r.ty))
}

pub fn rows_box(painter: &Painter, at: egui::Pos2, width: f32, content_h: f32) -> Rect {
    let rect = Rect::from_min_size(at, vec2(width, content_h + 2.0));
    css::boxed(painter, "rows", rect, Look::fill(SURFACE).border(1.0, LINE_2).radius(st::R));
    rect
}

pub fn row(ui: &mut Ui, id: Id, rect: Rect, first: bool, r: &RowText<'_>) -> RowOut {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let mut out = RowOut { switched: None, more: None, more_at: Rect::NOTHING, action: false, opened: false };
    let body = if first { rect } else { Rect::from_min_max(pos2(rect.min.x, rect.min.y + 1.0), rect.max) };
    let mid = body.center().y;
    let right = body.max.x - ROW_PAD.x;
    let more = Rect::from_min_size(pos2(right - MORE, mid - MORE / 2.0), vec2(MORE, MORE));
    let mut end = if r.more { more.min.x - ROW_GAP } else { right };
    let action = r.action.map(|b| {
        let w = button_w(&ctx, &b.label);
        Rect::from_min_size(pos2(end - w, mid - controls::BTN_H / 2.0), vec2(w, controls::BTN_H))
    });
    if let Some(a) = action {
        end = a.min.x - ROW_GAP;
    }
    let switch = r
        .switch
        .map(|_| Rect::from_min_size(pos2(end - controls::SWITCH.x, mid - controls::SWITCH.y / 2.0), controls::SWITCH));
    if let Some(s) = switch {
        end = s.min.x - ROW_GAP;
    }
    let opened = r.open.then(|| {
        let hit = Rect::from_min_max(body.min, pos2(end, body.max.y));
        ui.interact(hit, id.with("open"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand)
    });
    if !first {
        painter.rect_filled(css::snapped(&ctx, Rect::from_min_size(rect.min, vec2(rect.width(), 1.0))), 0.0, LINE);
    }
    if ui.rect_contains_pointer(body) || opened.as_ref().is_some_and(|o| o.has_focus()) {
        painter.rect_filled(css::snapped(&ctx, body), 0.0, SURFACE_2);
    }
    let path = if first { "row" } else { "row.next" };
    let look = if first { Look::default() } else { Look::default().border(1.0, LINE) };
    css::record(&ctx, css::Element::area(path, rect).with_look(&look));
    let mut x = body.min.x + ROW_PAD.x;
    if !r.tile.is_empty() || r.picture.is_some() {
        let at = pos2(x, mid - TILE / 2.0);
        x = tile(&painter, at, r.tile, r.picture).max.x + ROW_GAP;
    }
    let t_w = (end - x).max(0.0);
    let t_h = text_h(&ctx, r, t_w);
    let t = Rect::from_min_size(pos2(x, mid - t_h / 2.0), vec2(t_w, t_h));
    css::record(&ctx, css::Element::area("t", t));
    row_text(&painter, t, r);
    out.opened = opened.is_some_and(|o| o.clicked());
    if let (Some(on), Some(s)) = (r.switch, switch) {
        let control = super::settings::table::Control::Switch(on);
        if r.enabled {
            out.switched = controls::draw(ui, id.with("switch"), s, &control).input.and_then(|i| match i {
                super::settings::table::Input::Switch(v) => Some(v),
                _ => None,
            });
        } else {
            ui.scope(|ui| {
                ui.disable();
                controls::draw(ui, id.with("switch"), s, &control);
            });
        }
    }
    if let (Some(b), Some(a)) = (r.action, action) {
        out.action = controls::button(ui, id.with("action"), a, b);
    }
    if r.more {
        more_button(ui, id, more, &mut out);
    }
    out
}

fn more_button(ui: &mut Ui, id: Id, more: Rect, out: &mut RowOut) {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    out.more_at = more;
    let response = ui.interact(more, id.with("more"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    if response.hovered() {
        css::fill_box(&painter, more, Look::fill(SURFACE_3).radius(st::R_SM));
    }
    let (mw, mh) = (css::width(&ctx, "\u{22ef}", &MORE_TEXT), css::line_height(&ctx, "\u{22ef}", &MORE_TEXT));
    css::draw_text(
        &painter,
        pos2(more.center().x - mw / 2.0, more.center().y - mh / 2.0),
        "\u{22ef}",
        &MORE_TEXT,
        FG_2,
    );
    css::record(
        &ctx,
        css::Element::text("more", more, "\u{22ef}", &MORE_TEXT, FG_2).with_look(&Look::default().radius(st::R_SM)),
    );
    if response.clicked() {
        out.more = Some(more);
    }
}

fn row_text(painter: &Painter, t: Rect, r: &RowText<'_>) {
    let ctx = painter.ctx().clone();
    let title_top = t.min.y + TITLE_TOP;
    let mut tail = 0.0;
    if !r.by.is_empty() {
        tail += BY_GAP + css::width(&ctx, r.by, &BY);
    }
    if !r.version.is_empty() {
        tail += VERSION_GAP + css::width(&ctx, r.version, &VERSION);
    }
    let room = (t.width() - tail).max(css::width(&ctx, r.title, &TITLE).min(t.width() / 2.0));
    let shown = css::draw_ellipsed(painter, pos2(t.min.x, title_top), room, r.title, &TITLE, FG);
    css::record(&ctx, css::Element::text("t.b", shown, r.title, &TITLE, FG));
    let mut x = shown.max.x;
    if !r.by.is_empty() {
        let top = on_baseline(title_top, &TITLE, &BY);
        let version = if r.version.is_empty() { 0.0 } else { VERSION_GAP + css::width(&ctx, r.version, &VERSION) };
        let room = t.max.x - x - BY_GAP - version;
        x = cut(painter, "t.by", pos2(x + BY_GAP, top), room, (r.by, &BY), FG_3).max.x;
    }
    if !r.version.is_empty() {
        let top = on_baseline(title_top, &TITLE, &VERSION);
        let room = t.max.x - x - VERSION_GAP;
        cut(painter, "t.v", pos2(x + VERSION_GAP, top), room, (r.version, &VERSION), FG_3);
    }
    let top = t.min.y + LINE1_H + LINE2_TOP;
    let block = Block { at: pos2(t.min.x, top), width: t.width(), max_lines: None };
    type_line(r, |pieces, own| {
        let (para, _) = css::rich(painter, block, pieces, &TYPE_LINE, css::line_height(&ctx, own, &TYPE_LINE));
        css::record(&ctx, css::Element::text("t.div", para, own.trim(), &TYPE_LINE, FG_3));
    });
}

fn cut(painter: &Painter, path: &str, at: egui::Pos2, room: f32, (text, ty): (&str, &Type), color: Color32) -> Rect {
    let ctx = painter.ctx().clone();
    if css::width(&ctx, text, ty) <= room {
        return css::text(painter, path, at, text, ty, color);
    }
    let shown = css::draw_ellipsed(painter, at, room.max(0.0), text, ty, color);
    css::record(&ctx, css::Element::text(path, shown, text, ty, color));
    shown
}

pub fn piece<'a>(text: &'a str, ty: Type, color: Color32, path: Option<&'a str>) -> Piece<'a> {
    Piece { text, ty, color, path }
}
