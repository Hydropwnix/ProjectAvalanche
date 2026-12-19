use eframe::egui::{self, Color32, CursorIcon, Id, Order, Rect, Sense, Ui, pos2, vec2};

use super::controls::{self, Field};
use super::layout::{self, Part};
use super::scroll::{self, Jump};
use super::search::{self, Hit};
use super::table::{Control, Input, Key, Table, Tables};
use crate::ui::SettingsTab;
use crate::ui::css::{self, Look, Type};
use crate::ui::frame::{FOOTER_H, Frame, MARGIN_L, MARGIN_R, PAGE_TOP};
use crate::ui::style::{self as st, BG, BG_2, CYAN, FG, FG_2, FG_3, FG_STRONG, LINE, LINE_2, SURFACE, SURFACE_2};
use crate::ui::vector::{self, Icon};

// PORT(choice): the Settings page of the approved mockup, styles.css: `.side` 56 from the left, 24 under the page's top,
// 16 over its bottom, 208 wide, scrolling; its `.search` 36 high on --bg-2 with a 1 px --line-2 border (cyan with the
// cursor in it), r 6, padding 0 10, gap 8, 14 below, pinned with an 8 px --bg ring around it; the magnifier 15 px
// --fg-3; the field Geist 14 (Chrome's own padding 1 2), its placeholder --fg-3; `kbd` mono 10 --fg-3 with a --line-2
// border r 4, padding 1 5 (1 3 here, see `KBD_PAD`); a group's `.label` 14 above, 4 below, 10 in; `.nav` 34 high, padding 0 10, r 6, 14 px
// --fg-2 (under the pointer --fg on --surface; open --fg-strong on --surface-2 with a 2 px cyan bar 8 from its top and
// bottom, r 1), its count mono 11 cyan 10 from its right; `.sbody` 296 from the left, 40 from the right, the same top and
// bottom, padding-right 16; `.col` at most 780 wide. The console had no launcher.
const SIDE_X: f32 = MARGIN_L;
const TOP: f32 = 24.0;
const BOTTOM: f32 = 16.0;
pub const SIDE_W: f32 = 208.0;
pub const SEARCH_H: f32 = 36.0;
const SEARCH_PAD: f32 = 10.0;
const SEARCH_GAP: f32 = 8.0;
pub const SEARCH_BELOW: f32 = 14.0;
const SEARCH_RING: f32 = 8.0;
const GLASS: f32 = 15.0;
const INPUT_PAD: egui::Vec2 = vec2(2.0, 1.0);
const INPUT: Type = Type::sans(400, 14.0);
const KBD: Type = Type::mono(400, 10.0);
// PORT(choice): the mockup's field is too narrow for its own placeholder: Chrome clips "Search settings" (99.6 wide in
// Geist 14) to "Search setting" in the 93 the field has (198 - 2 border - 2 x 10 padding - 15 magnifier - 2 x 8 gaps -
// the 48 tag - 2 x 2 field padding). The 7 it lacks are taken from the tag's sides (padding 5 -> 3) and the gap before
// the tag (8 -> 5), so the whole word shows at both window sizes (the sidebar is 208 wide in both). The console had no
// launcher.
const KBD_PAD: egui::Vec2 = vec2(3.0, 1.0);
const KBD_GAP: f32 = 5.0;
const KBD_R: f32 = 4.0;
const LABEL: Type = Type::mono(500, 11.0).spacing(0.99).upper();
pub const LABEL_TOP: f32 = 14.0;
pub const LABEL_BELOW: f32 = 4.0;
const LABEL_IN: f32 = 10.0;
pub const NAV_H: f32 = 34.0;
pub const NAV_PAD: f32 = 10.0;
const NAV: Type = Type::sans(400, 14.0).line(NAV_H);
const NAV_BAR: (f32, f32) = (2.0, 8.0);
const COUNT: Type = Type::mono(400, 11.0).line(NAV_H);
const BODY_X: f32 = 296.0;
pub const BODY_FROM_SIDE: f32 = BODY_X - SIDE_X;
const BODY_PAD_R: f32 = 16.0;
const COL_MAX: f32 = 780.0;
// PORT(choice): the search field's words, index.html `#q` ("Search settings", its `kbd` "Ctrl F"). The console had no
// launcher.
const PLACEHOLDER: &str = "Search settings";
const SHORTCUT: &str = "Ctrl F";
// PORT(choice): at most 100 characters in the search field (the longest row name is under 40). The console had no
// launcher.
pub const QUERY_MAX: usize = 100;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub query: String,
    pub results: bool,
    pub sel: usize,
    pub focus: bool,
    pub list: Option<(Key, bool)>,
    pub flash: Option<(SettingsTab, Key, f64)>,
    pub jump: Option<Key>,
    pub keys: Keys,
    pub list_at: Option<Rect>,
    pub refused: Option<(Key, String)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Keys {
    pub down: bool,
    pub up: bool,
    pub enter: bool,
}

pub struct View<'a> {
    pub tables: &'a Tables,
    pub tab: SettingsTab,
    pub reduce_motion: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asked {
    pub tab: Option<SettingsTab>,
    pub input: Option<(Key, Input)>,
    pub reset: bool,
}

fn side_rect(f: &Frame) -> Rect {
    f.rect(SIDE_X, PAGE_TOP + TOP, SIDE_W, f.h() - FOOTER_H - BOTTOM - PAGE_TOP - TOP)
}

fn body_rect(f: &Frame) -> Rect {
    f.rect(BODY_X, PAGE_TOP + TOP, f.w() - MARGIN_R - BODY_X, f.h() - FOOTER_H - BOTTOM - PAGE_TOP - TOP)
}

fn side_height(ctx: &egui::Context) -> f32 {
    let label = css::line_height(ctx, "GAME", &LABEL);
    SEARCH_H
        + SettingsTab::GROUPS
            .iter()
            .map(|(_, tabs)| SEARCH_BELOW.max(LABEL_TOP) + label + LABEL_BELOW + NAV_H * tabs.len() as f32)
            .sum::<f32>()
}

pub fn page(ui: &mut Ui, f: &Frame, view: &View<'_>, state: &mut State) -> Asked {
    let ctx = ui.ctx().clone();
    let mut asked = Asked::default();
    let hits = search::find(view.tables, &state.query);
    let words = search::words(&state.query);
    let shortcut = shortcut(ui);
    if shortcut {
        state.focus = true;
    }
    body(ui, f, view, state, &mut asked);
    side(ui, f, view, state, &hits, &mut asked);
    if state.results && !words.is_empty() {
        results(ui, f, state, &hits, &words, &mut asked);
    }
    if let Some((key, opened)) = state.list {
        list(ui, f, view, state, key, opened, &mut asked);
    }
    css::record(&ctx, css::Element::area("side", side_rect(f)));
    css::record(&ctx, css::Element::area("sbody", body_rect(f)));
    asked
}

fn shortcut(ui: &mut Ui) -> bool {
    let typing = ui.ctx().memory(|m| m.focused().is_some());
    ui.input_mut(|i| {
        let ctrl_f = i.consume_key(egui::Modifiers::COMMAND, egui::Key::F);
        let slash = !typing && i.events.iter().any(|e| matches!(e, egui::Event::Text(t) if t == "/"));
        if slash {
            i.events.retain(|e| !matches!(e, egui::Event::Text(t) if t == "/"));
        }
        ctrl_f || slash
    })
}

fn side(ui: &mut Ui, f: &Frame, view: &View<'_>, state: &mut State, hits: &[Hit], asked: &mut Asked) {
    let ctx = ui.ctx().clone();
    let rect = side_rect(f);
    let content_h = side_height(&ctx);
    let width = scroll::content_width(rect.width(), rect.height(), content_h);
    let counting = !search::words(&state.query).is_empty();
    let shown = scroll::show(ui, "settings side", rect, content_h, None, |ui, origin| {
        let since = crate::ui::panel::widgets_so_far(ui);
        let painter = ui.painter().clone();
        let mut y = origin.y + SEARCH_H;
        for (group, tabs) in SettingsTab::GROUPS {
            y += SEARCH_BELOW.max(LABEL_TOP);
            let h = css::line_height(&ctx, group, &LABEL);
            let label = Rect::from_min_size(pos2(origin.x + LABEL_IN, y), vec2(width - LABEL_IN, h));
            css::text_block(&painter, "side.label", label.min, label.width(), group, &LABEL, FG_3);
            y += h + LABEL_BELOW;
            for tab in tabs.iter().copied() {
                let r = Rect::from_min_size(pos2(origin.x, y), vec2(width, NAV_H));
                let count = if counting { search::counts(hits, tab) } else { 0 };
                if nav(ui, r, tab, tab == view.tab, count) {
                    asked.tab = Some(tab);
                }
                y += NAV_H;
            }
        }
        crate::ui::panel::keep_focus_in_view(ui, since);
    });
    search_box(ui, Rect::from_min_size(shown.inner.min, vec2(width, SEARCH_H)), rect, state);
}

fn nav(ui: &mut Ui, r: Rect, tab: SettingsTab, on: bool, count: usize) -> bool {
    let count = (count > 0).then(|| (count.to_string(), CYAN));
    nav_item(ui, Id::new(("settings nav", tab)), r, tab.name(), on, count).clicked()
}

pub fn side_label(painter: &egui::Painter, at: egui::Pos2, width: f32, text: &str) -> f32 {
    let h = css::line_height(painter.ctx(), text, &LABEL);
    css::text_block(painter, "side.label", pos2(at.x + LABEL_IN, at.y), width - LABEL_IN, text, &LABEL, FG_3);
    h
}

pub fn nav_item(
    ui: &mut Ui,
    id: Id,
    r: Rect,
    label: &str,
    on: bool,
    count: Option<(String, Color32)>,
) -> egui::Response {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let response = ui.interact(r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let hovered = response.hovered() || response.has_focus();
    let (fill, colour) = match (on, hovered) {
        (true, _) => (SURFACE_2, FG_STRONG),
        (false, true) => (SURFACE, FG),
        (false, false) => (Color32::TRANSPARENT, FG_2),
    };
    let look = Look::fill(fill).radius(st::R_SM);
    if fill.a() > 0 {
        css::fill_box(&painter, r, look);
    }
    if on {
        let bar =
            Rect::from_min_max(pos2(r.min.x, r.min.y + NAV_BAR.1), pos2(r.min.x + NAV_BAR.0, r.max.y - NAV_BAR.1));
        painter.rect_filled(css::snapped(&ctx, bar), 1.0, CYAN);
    }
    let count_w = count.as_ref().map_or(0.0, |(text, _)| css::width(&ctx, text, &COUNT) + NAV_PAD);
    let room = r.width() - 2.0 * NAV_PAD - count_w;
    css::draw_ellipsed(&painter, pos2(r.min.x + NAV_PAD, r.min.y), room, label, &NAV, colour);
    let path = if on { "nav.on" } else { "nav" };
    let e = css::Element::text(path, r, label, &NAV, colour);
    css::record(&ctx, if on { e.with_look(&look) } else { e });
    if let Some((text, colour)) = count {
        let w = css::width(&ctx, &text, &COUNT);
        let at = pos2(r.max.x - NAV_PAD - w, r.min.y);
        css::text(&painter, "nav.count", at, &text, &COUNT, colour);
    }
    response
}

fn search_box(ui: &mut Ui, r: Rect, side: Rect, state: &mut State) {
    let ctx = ui.ctx().clone();
    let id = Id::new("settings search field");
    let focused = ctx.memory(|m| m.has_focus(id));
    let input = search_frame(ui, r, side, focused, Some(SHORTCUT));
    if focused {
        let (down, up, enter, esc) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
            )
        });
        state.keys = Keys { down, up, enter };
        if esc {
            state.query.clear();
            state.results = false;
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
    } else {
        state.keys = Keys::default();
    }
    let rest = ui.interact(r, id.with("box"), Sense::click()).on_hover_cursor(CursorIcon::Text);
    if rest.clicked() {
        ctx.memory_mut(|m| m.request_focus(id));
    }
    if state.focus {
        state.focus = false;
        ctx.memory_mut(|m| m.request_focus(id));
        select_all(&ctx, id, &state.query);
        state.results = true;
    }
    let mut text = state.query.clone();
    crate::ui::nav::through(&ctx, id);
    let out = search_input(ui, id, input, &mut text, PLACEHOLDER);
    if out.response.gained_focus() {
        state.results = true;
    }
    if text != state.query {
        state.query = text;
        state.results = true;
        state.sel = 0;
    }
}

pub fn search_frame(ui: &Ui, r: Rect, side: Rect, focused: bool, kbd: Option<&str>) -> Rect {
    let ctx = ui.ctx().clone();
    let clip = Rect::from_min_max(side.min, pos2(r.max.x, side.max.y));
    let painter = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
    painter.rect_filled(r.expand(SEARCH_RING), st::R_SM + SEARCH_RING, BG);
    let look = Look::fill(BG_2).border(1.0, if focused { CYAN } else { LINE_2 }).radius(st::R_SM);
    css::fill_box(&painter, r, look);
    css::record(
        &ctx,
        css::Element::area("search", r).with_look(&Look::fill(BG_2).border(1.0, LINE_2).radius(st::R_SM)),
    );
    let glass = Rect::from_min_size(pos2(r.min.x + 1.0 + SEARCH_PAD, r.center().y - GLASS / 2.0), vec2(GLASS, GLASS));
    vector::draw(&painter, Icon::Search, glass, FG_3);
    css::record(&ctx, css::Element::area("search.icon", glass));
    let mut end = r.max.x - 1.0 - SEARCH_PAD;
    if let Some(kbd_label) = kbd {
        let kbd_text = css::width(&ctx, kbd_label, &KBD);
        let kbd_h = css::line_height(&ctx, kbd_label, &KBD) + 2.0 * (KBD_PAD.y + 1.0);
        let kbd_w = kbd_text + 2.0 * (KBD_PAD.x + 1.0);
        let kbd = Rect::from_min_size(pos2(end - kbd_w, r.center().y - kbd_h / 2.0), vec2(kbd_w, kbd_h));
        let kbd_look = Look::fill(Color32::TRANSPARENT).border(1.0, LINE_2).radius(KBD_R);
        css::fill_box(&painter, kbd, kbd_look);
        css::draw_text(&painter, kbd.min + KBD_PAD + vec2(1.0, 1.0), kbd_label, &KBD, FG_3);
        css::record(&ctx, css::Element::text("search.kbd", kbd, kbd_label, &KBD, FG_3).with_look(&kbd_look));
        end = kbd.min.x - KBD_GAP;
    }
    let input_h = css::line_height(&ctx, PLACEHOLDER, &INPUT) + 2.0 * INPUT_PAD.y;
    let input = Rect::from_min_max(
        pos2(glass.max.x + SEARCH_GAP, r.center().y - input_h / 2.0),
        pos2(end, r.center().y + input_h / 2.0),
    );
    css::record(&ctx, css::Element::area("search.input", input));
    input
}

pub fn search_input(ui: &mut Ui, id: Id, input: Rect, text: &mut String, placeholder: &str) -> controls::FieldOut {
    let ctx = ui.ctx().clone();
    let content = input.shrink2(INPUT_PAD);
    let line = Field {
        ty: INPUT,
        color: FG,
        hint: Some((placeholder, FG_3)),
        centred: false,
        max: QUERY_MAX,
        password: false,
    };
    let empty = text.is_empty();
    let mut clipped = ui.new_child(egui::UiBuilder::new().max_rect(content));
    clipped.set_clip_rect(content.intersect(ui.clip_rect()));
    let out = controls::field(&mut clipped, id, content, text, &line);
    if empty {
        let w = css::width(&ctx, placeholder, &INPUT);
        let h = css::line_height(&ctx, placeholder, &INPUT);
        let at = Rect::from_min_size(pos2(content.min.x, content.center().y - h / 2.0), vec2(w, h));
        css::record(&ctx, css::Element::text("search.placeholder", at, placeholder, &INPUT, FG_3));
    }
    out
}

fn select_all(ctx: &egui::Context, id: Id, text: &str) {
    use egui::text::{CCursor, CCursorRange};
    let mut s = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    let end = CCursor::new(text.chars().count());
    s.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), end)));
    s.store(ctx, id);
}

// PORT(choice): a row that cannot be used with the values above it (a lighting without a track, a drop without a
// track's list) drawn at half opacity and taking no input; the approved mockup shows no such row. Each section keeps
// its own scroll place while another is open (the mockup has one box for all sections). The console had no launcher.
const DIM: f32 = 0.5;
// PORT(choice): a row found by the search marked for 1.8 s, the first 45 % at full strength, then fading with --ease
// (styles.css `@keyframes flash`: --cyan-soft at .10 and a 2 px cyan edge inside its left side); with Reduce motion it
// stays marked until another section opens (`.reduce .set.flash`). The console had no launcher.
const FLASH_S: f64 = 1.8;
const FLASH_HOLD: f32 = 0.45;

fn flash_strength(ctx: &egui::Context, since: f64, reduce: bool) -> f32 {
    if reduce {
        return 1.0;
    }
    let t = ((ctx.input(|i| i.time) - since) / FLASH_S) as f32;
    if t < 1.0 {
        ctx.request_repaint();
    }
    match t {
        t if t <= FLASH_HOLD => 1.0,
        t if t >= 1.0 => 0.0,
        t => 1.0 - st::ease((t - FLASH_HOLD) / (1.0 - FLASH_HOLD)),
    }
}

fn body(ui: &mut Ui, f: &Frame, view: &View<'_>, state: &mut State, asked: &mut Asked) {
    let ctx = ui.ctx().clone();
    let rect = body_rect(f);
    let Some(table) = view.tables.iter().find(|(t, _)| *t == view.tab).map(|(_, t)| t) else { return };
    let title = view.tab.name();
    let col = |content_w: f32| (content_w - BODY_PAD_R).min(COL_MAX);
    let first = layout::place(&ctx, title, table, view.tab.resets(), col(rect.width()));
    let width = col(scroll::content_width(rect.width(), rect.height(), first.height));
    let placed =
        if width == col(rect.width()) { first } else { layout::place(&ctx, title, table, view.tab.resets(), width) };
    let jump = state.jump.take().and_then(|key| {
        placed.parts.iter().find_map(|p| match p {
            Part::Row(g, i, b) if table.groups[*g].rows[*i].key == key => {
                Some(Jump { top: b.set.min.y, bottom: b.set.max.y, center: true, smooth: !view.reduce_motion })
            }
            _ => None,
        })
    });
    let salt = format!("settings body {}", view.tab.name());
    let jumping = jump.is_some();
    scroll::show(ui, &salt, rect, placed.height, jump, |ui, origin| {
        let since = crate::ui::panel::widgets_so_far(ui);
        css::record(&ctx, css::Element::area("col", Rect::from_min_size(origin, vec2(width, placed.height))));
        for part in &placed.parts {
            column_part(ui, origin, view, table, part, state, asked);
        }
        if !jumping {
            crate::ui::panel::keep_focus_in_view(ui, since);
        }
    });
}

fn column_part(
    ui: &mut Ui,
    origin: egui::Pos2,
    view: &View<'_>,
    table: &Table,
    part: &Part,
    state: &mut State,
    asked: &mut Asked,
) {
    let painter = ui.painter().clone();
    let at = |r: &Rect| r.translate(origin.to_vec2());
    match part {
        Part::H2(r) => {
            css::text_block(&painter, "h2", at(r).min, r.width(), view.tab.name(), &layout::H2, FG);
        }
        Part::Lead(r) => {
            let block = css::Block { at: at(r).min, width: r.width(), max_lines: None };
            css::paragraph(&painter, "lead", block, &table.lead, &layout::LEAD, FG_2);
        }
        Part::Notice(r) => {
            let r = at(r);
            crate::ui::play_page::notice(&painter, r, "notice");
            let [top, right, _, left] = layout::NOTICE_PAD;
            let inner = r.width() - left - right - 1.0 - layout::NOTICE_LEFT;
            let block = css::Block {
                at: pos2(r.min.x + layout::NOTICE_LEFT + left, r.min.y + 1.0 + top),
                width: inner,
                max_lines: None,
            };
            css::paragraph(&painter, "notice.text", block, table.notice.as_deref().unwrap_or(""), &layout::NOTICE, FG);
        }
        Part::Group(r, g) => {
            css::text_block(&painter, "group", at(r).min, r.width(), &table.groups[*g].label, &layout::GROUP, FG_3);
        }
        Part::Row(g, i, b) => row(ui, origin, view, &table.groups[*g].rows[*i], b, state, asked),
        Part::Reset(r) => {
            let r = at(r);
            let id = Id::new(("settings reset", view.tab));
            let response = ui.interact(r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            css::text(&painter, "reset", r.min, layout::RESET_TEXT, &layout::RESET, CYAN);
            if response.hovered() {
                css::underline(&painter, r, &layout::RESET, r.height(), CYAN);
            }
            asked.reset |= response.clicked();
        }
    }
}

fn row(
    ui: &mut Ui,
    origin: egui::Pos2,
    view: &View<'_>,
    r: &super::table::Row,
    b: &layout::RowBox,
    state: &mut State,
    asked: &mut Asked,
) {
    let ctx = ui.ctx().clone();
    let at = |x: &Rect| x.translate(origin.to_vec2());
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect()));
    if !r.enabled {
        ui.disable();
        ui.multiply_opacity(DIM);
    }
    let painter = ui.painter().clone();
    let set = at(&b.set);
    if let Some((tab, key, since)) = state.flash
        && tab == view.tab
        && key == r.key
    {
        let s = flash_strength(&ctx, since, view.reduce_motion);
        if s > 0.0 {
            painter.rect_filled(css::snapped(&ctx, set), 0.0, st::FLASH.gamma_multiply(s));
            let edge = Rect::from_min_max(pos2(set.min.x, set.min.y + 1.0), pos2(set.min.x + 2.0, set.max.y));
            painter.rect_filled(css::snapped(&ctx, edge), 0.0, CYAN.gamma_multiply(s));
        }
    }
    let line = Rect::from_min_size(set.min, vec2(set.width(), 1.0));
    painter.rect_filled(css::snapped(&ctx, line), 0.0, LINE);
    let border = Look::fill(Color32::TRANSPARENT).border(1.0, LINE);
    css::record(&ctx, css::Element::area("set", set).with_look(&border));
    css::record(&ctx, css::Element::area("set.l", at(&b.l)));
    if let Some(n) = &b.name {
        css::text_block(&painter, "set.b", at(n).min, n.width(), &r.name, &layout::NAME, FG);
    }
    if let (Some(p), Some(text)) = (&b.path, &r.path) {
        let p = at(p);
        css::draw_ellipsed(&painter, p.min, p.width(), text, &layout::PATH, FG);
        css::record(&ctx, css::Element::text("set.path", p, text, &layout::PATH, FG));
    }
    if let Some((d, lines)) = &b.desc {
        let d = at(d);
        let top = b.path.as_ref().map_or(d.min.y, |p| at(p).max.y + 3.0);
        css::draw_lines(&painter, pos2(d.min.x, top), lines, &layout::DESC, FG_2);
        css::record(&ctx, css::Element::text("set.span", d, &r.desc, &layout::DESC, FG_2));
    }
    css::record(&ctx, css::Element::area("set.c", at(&b.c)));
    if let Some(o) = &b.orig {
        controls::orig(&painter, at(o));
    }
    let id = control_id(view.tab, r.key);
    let drawn = controls::draw(&mut ui, id, at(&b.control), &r.control);
    if r.enabled {
        if let Some(input) = drawn.input {
            asked.input = Some((r.key, input));
        }
        if drawn.list {
            state.list = match state.list {
                Some((key, _)) if key == r.key => None,
                _ => Some((r.key, true)),
            };
        }
    }
    if matches!(r.control, Control::Select { .. }) && state.list.is_some_and(|(k, _)| k == r.key) {
        state.list_at = Some(at(&b.control));
    }
    if let (Some(l), Some(text)) = (&b.log, &r.log) {
        log(&mut ui, id.with("log"), at(l), text);
    }
}

fn log(ui: &mut Ui, id: Id, r: Rect, text: &str) {
    let ctx = ui.ctx().clone();
    let look = Look::fill(BG_2).border(1.0, LINE).radius(st::R_SM);
    css::fill_box(ui.painter(), r, look);
    css::record(&ctx, css::Element::area("log", r).with_look(&look));
    let [py, px] = layout::LOG_PAD;
    let inner = r.shrink(1.0);
    let (set, _) = layout::log_rows(&ctx, text, r.width());
    let lines = &set.rows;
    let content_h = lines.len() as f32 * layout::LOG.line_height() + 2.0 * py;
    let salt = format!("{id:?}");
    let follow = scroll::Follow { jump: None, stick: true, instant: false };
    let lh = layout::LOG.line_height();
    scroll::show(ui, &salt, inner, content_h, follow, |ui, origin| {
        let clip = ui.clip_rect();
        let first = (((clip.min.y - origin.y - py) / lh).floor().max(0.0) as usize).min(lines.len());
        let last = (((clip.max.y - origin.y - py) / lh).ceil().max(0.0) as usize).clamp(first, lines.len());
        let top = origin + vec2(px, py + first as f32 * lh);
        css::draw_lines(ui.painter(), top, &lines[first..last], &layout::LOG, FG_3);
    });
}

// PORT(choice): the search's results of the approved mockup, styles.css `.results` (56 from the left and 66 under the
// page's top, 480 wide, at most 400 high and scrolling, padding 6, --surface, a 1 px --line-2 border, r 10, the shadow
// 0 24 60 rgba(0,0,0,.55)); `.hit` (padding 9 12, r 6, 16 between its text and its place; chosen or under the pointer
// --surface-2), its `b` 500 14 px with the typed words cyan (`mark`), its `span` 12 px --fg-2 2 below on one line cut
// with "…", its `em` mono 11 px with .06em spacing, upper case, --fg-3 (cyan when chosen); `.none` padding 12, 13 px
// --fg-2; the words, app.js `search()`: "N more. Type more of the name, or pick a section on the left (the numbers).",
// "No setting matches “…”.". The console had no launcher.
const RESULTS_X: f32 = MARGIN_L;
const RESULTS_TOP: f32 = 66.0;
const RESULTS_W: f32 = 480.0;
const RESULTS_MAX_H: f32 = 400.0;
const RESULTS_PAD: f32 = 6.0;
const HIT_PAD: egui::Vec2 = vec2(12.0, 9.0);
const HIT_GAP: f32 = 16.0;
const HIT_NAME: Type = Type::sans(500, 14.0);
const HIT_DESC: Type = Type::sans(400, 12.0);
const HIT_DESC_TOP: f32 = 2.0;
const HIT_PLACE: Type = Type::mono(400, 11.0).spacing(0.66).upper();
const NONE_PAD: f32 = 12.0;
const NONE: Type = Type::sans(400, 13.0);

fn more_text(more: usize) -> String {
    format!("{more} more. Type more of the name, or pick a section on the left (the numbers).")
}

fn none_text(query: &str) -> String {
    format!("No setting matches \u{201c}{}\u{201d}.", query.trim())
}

fn hit_h(ctx: &egui::Context, hit: &Hit) -> f32 {
    let desc = if hit.desc.is_empty() { "\u{a0}" } else { hit.desc.as_str() };
    HIT_PAD.y * 2.0
        + css::line_height(ctx, &hit.name, &HIT_NAME)
        + HIT_DESC_TOP
        + css::line_height(ctx, desc, &HIT_DESC)
}

fn results(ui: &mut Ui, f: &Frame, state: &mut State, hits: &[Hit], words: &[String], asked: &mut Asked) {
    let ctx = ui.ctx().clone();
    let shown = &hits[..hits.len().min(search::SHOWN)];
    let inner_w = RESULTS_W - 2.0 - 2.0 * RESULTS_PAD;
    let note = match (hits.len(), hits.len() > search::SHOWN) {
        (0, _) => Some(none_text(&state.query)),
        (_, true) => Some(more_text(hits.len() - search::SHOWN)),
        _ => None,
    };
    let note_h = note
        .as_ref()
        .map_or(0.0, |t| 2.0 * NONE_PAD + css::paragraph_height(&ctx, t, &NONE, inner_w - 2.0 * NONE_PAD, None));
    let content_h = shown.iter().map(|h| hit_h(&ctx, h)).sum::<f32>() + note_h;
    let box_h = (content_h + 2.0 + 2.0 * RESULTS_PAD).min(RESULTS_MAX_H);
    let rect = f.rect(RESULTS_X, PAGE_TOP + RESULTS_TOP, RESULTS_W, box_h);
    let n = shown.len();
    if n > 0 {
        if state.keys.down {
            state.sel = (state.sel + 1) % n;
        }
        if state.keys.up {
            state.sel = (state.sel + n - 1) % n;
        }
    }
    state.sel = state.sel.min(n.saturating_sub(1));
    let mut chosen = (state.keys.enter && n > 0).then_some(state.sel);
    let moved = state.keys.down || state.keys.up;
    let inner = rect.shrink(1.0 + RESULTS_PAD);
    let sel_top = shown.iter().take(state.sel).map(|h| hit_h(&ctx, h)).sum::<f32>();
    let jump = (moved && n > 0).then(|| Jump {
        top: sel_top,
        bottom: sel_top + hit_h(&ctx, &shown[state.sel]),
        center: false,
        smooth: false,
    });
    egui::Area::new(Id::new("settings results area")).order(Order::Foreground).fixed_pos(rect.min).show(&ctx, |ui| {
        ui.set_min_size(rect.size());
        let painter = ui.painter();
        let shadow =
            egui::epaint::Shadow { offset: [0, 24], blur: 120, spread: 0, color: Color32::from_black_alpha(140) };
        painter.add(shadow.as_shape(rect, st::R));
        css::boxed(painter, "results", rect, Look::fill(SURFACE).border(1.0, LINE_2).radius(st::R));
        scroll::show(ui, "settings results scroll", inner, content_h, jump, |ui, origin| {
            let painter = ui.painter().clone();
            let mut y = origin.y;
            for (i, hit) in shown.iter().enumerate() {
                let h = hit_h(&ctx, hit);
                let r = Rect::from_min_size(pos2(origin.x, y), vec2(inner_w, h));
                let response = ui
                    .interact(r, Id::new(("settings hit", i)), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                let on = i == state.sel;
                let look = Look::fill(SURFACE_2).radius(st::R_SM);
                let lit = on || response.hovered();
                if lit {
                    css::fill_box(&painter, r, look);
                }
                let element = css::Element::area(if on { "hit.sel" } else { "hit" }, r);
                css::record(&ctx, if lit { element.with_look(&look) } else { element });
                hit_body(&painter, r, hit, words, on);
                if response.clicked() {
                    chosen = Some(i);
                }
                y += h;
            }
            if let Some(text) = &note {
                let block = css::Block {
                    at: pos2(origin.x + NONE_PAD, y + NONE_PAD),
                    width: inner_w - 2.0 * NONE_PAD,
                    max_lines: None,
                };
                css::paragraph(&painter, "results.none", block, text, &NONE, FG_2);
            }
        });
    });
    if let Some(hit) = chosen.and_then(|i| shown.get(i)) {
        go_to(&ctx, state, asked, hit);
    }
}

fn hit_body(painter: &egui::Painter, r: Rect, hit: &Hit, words: &[String], on: bool) {
    let ctx = painter.ctx().clone();
    let place = format!("{} \u{203a} {}", hit.section.group(), hit.section.name());
    let place_w = css::width(&ctx, &place, &HIT_PLACE);
    let content = r.shrink2(HIT_PAD);
    let desc = if hit.desc.is_empty() { "\u{a0}" } else { hit.desc.as_str() };
    let max_w = content.width() - HIT_GAP - place_w;
    let text_w = css::width(&ctx, &hit.name, &HIT_NAME).max(css::width(&ctx, desc, &HIT_DESC)).min(max_w);
    let name_h = css::line_height(&ctx, &hit.name, &HIT_NAME);
    let desc_h = css::line_height(&ctx, desc, &HIT_DESC);
    let top = content.min.y;
    let mut x = content.min.x;
    let mut last = 0;
    let marks = search::marks(&hit.name, words);
    for m in marks.iter().cloned().chain(std::iter::once(hit.name.len()..hit.name.len())) {
        for (piece, colour) in [(&hit.name[last..m.start], FG), (&hit.name[m.clone()], CYAN)] {
            if !piece.is_empty() {
                x = css::draw_text(painter, pos2(x, top), piece, &HIT_NAME, colour).max.x;
            }
        }
        last = m.end;
    }
    let name = Rect::from_min_size(content.min, vec2(text_w, name_h));
    css::record(&ctx, css::Element::text("hit.b", name, &hit.name, &HIT_NAME, FG));
    let d = Rect::from_min_size(pos2(content.min.x, name.max.y + HIT_DESC_TOP), vec2(text_w, desc_h));
    css::draw_ellipsed(painter, d.min, text_w, desc, &HIT_DESC, FG_2);
    css::record(&ctx, css::Element::text("hit.span", d, desc, &HIT_DESC, FG_2));
    let colour = if on { CYAN } else { FG_3 };
    let place_h = css::line_height(&ctx, &place, &HIT_PLACE);
    let p = Rect::from_min_size(pos2(content.max.x - place_w, r.center().y - place_h / 2.0), vec2(place_w, place_h));
    css::text(painter, "hit.em", p.min, &place, &HIT_PLACE, colour);
}

fn go_to(ctx: &egui::Context, state: &mut State, asked: &mut Asked, hit: &Hit) {
    state.results = false;
    asked.tab = Some(hit.section);
    state.jump = Some(hit.key);
    state.flash = Some((hit.section, hit.key, ctx.input(|i| i.time)));
}

// PORT(choice): a dropdown's list in the style of the approved mockup's popovers (styles.css `.pop`, `.opt`: the
// shell's), 6 under the box and at least as wide, the value now ticked, at most 400 high (the search results' limit)
// and scrolling, above the box when it does not fit under it, the keys in it from its opening (the arrows move through
// it, Enter picks, Esc closes, as Chrome's `<select>`); the mockup draws only the closed box. The console had no
// launcher.
const LIST_GAP: f32 = 6.0;
const LIST_MAX_H: f32 = 400.0;

pub(super) fn control_id(tab: SettingsTab, key: Key) -> Id {
    Id::new(("settings control", tab, key))
}

fn list(ui: &mut Ui, f: &Frame, view: &View<'_>, state: &mut State, key: Key, opened: bool, asked: &mut Asked) {
    let table = view.tables.iter().find(|(t, _)| *t == view.tab).map(|(_, t)| t);
    let control = table.and_then(|t| t.rows().find(|r| r.key == key && r.enabled)).map(|r| &r.control);
    let (Some(Control::Select { options, on, .. }), Some(at)) = (control, state.list_at.take()) else {
        state.list = None;
        return;
    };
    let opts: Vec<crate::ui::shell::Opt> =
        options.iter().enumerate().map(|(i, o)| crate::ui::shell::Opt::new(o.clone()).ticked(*on == Some(i))).collect();
    let width = at.width();
    let below = f.h() - FOOTER_H - (at.max.y - f.inner.min.y) - LIST_GAP;
    let above = at.min.y - f.inner.min.y - PAGE_TOP - LIST_GAP;
    let natural = crate::ui::shell::popover_height(ui.ctx(), width, &opts);
    let (anchor, room) = if natural <= below || below >= above {
        (crate::ui::shell::Anchor::TopLeft(pos2(at.min.x, at.max.y + LIST_GAP)), below)
    } else {
        (crate::ui::shell::Anchor::BottomLeft(pos2(at.min.x, at.min.y - LIST_GAP)), above)
    };
    let fit = crate::ui::shell::Fit::list(anchor, width, LIST_MAX_H.min(room), opened, *on);
    let (chosen, closed) = crate::ui::shell::popover_in(ui, "settings list", fit, &opts, at);
    state.list = Some((key, false));
    if let Some(i) = chosen {
        asked.input = Some((key, Input::Pick(i)));
    }
    if chosen.is_some() || closed {
        state.list = None;
    }
    if chosen.is_some() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        ui.memory_mut(|m| m.request_focus(control_id(view.tab, key)));
    }
}
