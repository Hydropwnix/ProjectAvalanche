use eframe::egui::{self, Color32, CursorIcon, Id, Rect, Sense, Ui, pos2, vec2};

use super::table::{Button, Control, Input, Slide};
use crate::ui::css::{self, Look, Type};
use crate::ui::style::{
    self as st, BG, BG_2, CYAN, CYAN_INK, FG, FG_2, FG_3, FG_STRONG, LINE, LINE_2, SURFACE, SURFACE_2,
};
use crate::ui::vector::{self, Icon};

// PORT(choice): the controls of the approved mockup, styles.css: `.switch` 40 × 22 r 11, --surface-3 with a 1 px
// --line-2 border (on: --cyan both), its knob 16 px 2 px inside the border, --fg-2 (on: --cyan-ink, 18 px to the
// right), both changing over --t with --ease; `.seg` spans 34 high with 12 px padding, 13 px --fg-2 (picked:
// --fg-strong); `.select` 36 high, at least 220 wide, padding 0 12, 12 between its text (13 px) and the 7 px chevron
// (1.5 px --fg-2); `.slider` a 180 × 4 bar r 2 (--surface-3, filled --cyan), its knob 14 px --fg-strong ringed 3 px
// with --bg, 12 before the value (mono 13 --fg-2); `.stepper` 36 high on --bg-2, its − and + 36 wide (16 px --fg-2,
// --surface-2 and --fg under the pointer), its field 56 wide between 1 px --line borders; `.input` 36 high, at least
// 220 wide, padding 0 12, on --bg-2, 13 px; `.btn` 40 high, padding 0 16, r 6, --surface with a --line-2 border, 500
// 14 px, --surface-2 under the pointer, pressed scale .97 over --t; `.toolbar` 8 between buttons; `.orig` mono 500 10
// with .08em spacing, --fg-3, a --line-2 border r 4, padding 2 5, 10 before the control. The console had no launcher.
pub const SWITCH: egui::Vec2 = vec2(40.0, 22.0);
const KNOB: f32 = 16.0;
const KNOB_AT: f32 = 1.0 + 2.0;
const KNOB_TRAVEL: f32 = 18.0;
const SEG_H: f32 = 36.0;
const SEG_PAD: f32 = 12.0;
const SELECT_H: f32 = 36.0;
pub const SELECT_MIN_W: f32 = 220.0;
const SELECT_PAD: f32 = 12.0;
const SELECT_GAP: f32 = 12.0;
const CHEVRON: f32 = 7.0;
const BAR_W: f32 = 180.0;
const BAR_H: f32 = 4.0;
const SLIDER_GAP: f32 = 12.0;
const SLIDER_KNOB: f32 = 14.0;
const KNOB_RING: f32 = 3.0;
const STEP_W: f32 = 36.0;
const FIELD_W: f32 = 56.0;
// PORT(choice): 8 characters in a stepper's field (its ranges reach 4 digits; a longer paste is cut, then refused by
// the row). The console had no launcher.
const STEPPER_CHARS: usize = 8;
const INPUT_H: f32 = 36.0;
const INPUT_MIN_W: f32 = 220.0;
const INPUT_PAD: f32 = 12.0;
pub const BTN_H: f32 = 40.0;
const BTN_PAD: f32 = 16.0;
const TOOLBAR_GAP: f32 = 8.0;
const ORIG_PAD: egui::Vec2 = vec2(5.0, 2.0);
pub const ORIG_GAP: f32 = 10.0;
const ORIG_R: f32 = 4.0;
pub const TEXT: Type = Type::sans(400, 13.0);
pub const MONO: Type = Type::mono(400, 13.0);
const BTN_TEXT: Type = Type::sans(500, 14.0);
const STEP_TEXT: Type = Type::sans(400, 16.0);
const ORIG_TEXT: Type = Type::mono(500, 10.0).spacing(0.8);
const ORIGINAL: &str = "ORIGINAL";

pub fn orig_size(ctx: &egui::Context) -> egui::Vec2 {
    let text = css::width(ctx, ORIGINAL, &ORIG_TEXT);
    vec2(text + 2.0 * (ORIG_PAD.x + 1.0), css::line_height(ctx, ORIGINAL, &ORIG_TEXT) + 2.0 * (ORIG_PAD.y + 1.0))
}

pub fn orig(painter: &egui::Painter, rect: Rect) {
    let look = Look::fill(Color32::TRANSPARENT).border(1.0, LINE_2).radius(ORIG_R);
    css::fill_box(painter, rect, look);
    let at = rect.min + ORIG_PAD + vec2(1.0, 1.0);
    css::draw_text(painter, at, ORIGINAL, &ORIG_TEXT, FG_3);
    let e = css::Element::text("orig", rect, ORIGINAL, &ORIG_TEXT, FG_3).with_look(&look);
    css::record(painter.ctx(), e);
}

fn seg_widths(ctx: &egui::Context, options: &[(String, bool)]) -> Vec<f32> {
    let w = |(i, (o, _)): (usize, &(String, bool))| css::width(ctx, o, &TEXT) + 2.0 * SEG_PAD + f32::from(i > 0);
    options.iter().enumerate().map(w).collect()
}

fn btn_width(ctx: &egui::Context, b: &Button) -> f32 {
    css::width(ctx, &b.label, &BTN_TEXT) + 2.0 * (BTN_PAD + 1.0)
}

pub fn width(ctx: &egui::Context, c: &Control) -> f32 {
    match c {
        Control::None => 0.0,
        Control::Switch(_) => SWITCH.x,
        Control::Segments { options, .. } => 2.0 + seg_widths(ctx, options).iter().sum::<f32>(),
        Control::Select { shown, .. } => {
            let inner = css::width(ctx, shown, &TEXT) + SELECT_GAP + CHEVRON;
            (inner + 2.0 * (SELECT_PAD + 1.0)).max(SELECT_MIN_W)
        }
        Control::Slider { shown, .. } => BAR_W + SLIDER_GAP + css::width(ctx, shown, &MONO),
        Control::Stepper { .. } => 2.0 + 2.0 * STEP_W + FIELD_W,
        Control::Mono(text) => css::width(ctx, text, &MONO),
        Control::Buttons(buttons) => {
            let gaps = TOOLBAR_GAP * buttons.len().saturating_sub(1) as f32;
            buttons.iter().map(|b| btn_width(ctx, b)).sum::<f32>() + gaps
        }
        Control::Text { .. } => INPUT_MIN_W,
    }
}

pub fn select_text_room(box_w: f32) -> f32 {
    box_w - 2.0 * (SELECT_PAD + 1.0) - SELECT_GAP - CHEVRON
}

pub fn height(ctx: &egui::Context, c: &Control) -> f32 {
    match c {
        Control::None => 0.0,
        Control::Switch(_) => SWITCH.y,
        Control::Segments { .. } => SEG_H,
        Control::Select { .. } => SELECT_H,
        Control::Slider { shown, .. } => css::line_height(ctx, shown, &MONO),
        Control::Stepper { .. } => SEG_H,
        Control::Mono(text) => css::line_height(ctx, text, &MONO),
        Control::Buttons(_) => BTN_H,
        Control::Text { .. } => INPUT_H,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    pub input: Option<Input>,
    pub list: bool,
}

impl Drawn {
    fn input(input: Option<Input>) -> Self {
        Self { input, list: false }
    }
}

fn target(ui: &mut Ui, id: Id, rect: Rect) -> egui::Response {
    ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand)
}

pub fn draw(ui: &mut Ui, id: Id, rect: Rect, c: &Control) -> Drawn {
    let painter = ui.painter().clone();
    let ctx = ui.ctx().clone();
    match c {
        Control::None => Drawn::default(),
        Control::Switch(on) => {
            let response = target(ui, id, rect);
            crate::ui::nav::radius(&ctx, id, 11.0);
            let t = st::transition(&ctx, id.with("on"), *on);
            let h = st::transition(&ctx, id.with("hover"), lit(&response));
            let cyan = st::mix(CYAN, st::CYAN_HOVER, h);
            let off_line = st::mix(LINE_2, st::OFF_HOVER_LINE, h);
            let look = Look::fill(st::mix(st::SURFACE_3, cyan, t)).border(1.0, st::mix(off_line, cyan, t)).radius(11.0);
            css::fill_box(&painter, rect, look);
            let knob = Rect::from_min_size(rect.min + vec2(KNOB_AT + KNOB_TRAVEL * t, KNOB_AT), vec2(KNOB, KNOB));
            let knob = css::snapped(&ctx, knob);
            painter.circle_filled(knob.center(), KNOB / 2.0, st::mix(FG_2, CYAN_INK, t));
            let end =
                if *on { Look::fill(CYAN).border(1.0, CYAN) } else { Look::fill(st::SURFACE_3).border(1.0, LINE_2) };
            let name = if *on { "switch.on" } else { "switch" };
            css::record(&ctx, css::Element::area(name, rect).with_look(&end.radius(11.0)));
            Drawn::input(response.clicked().then_some(Input::Switch(!on)))
        }
        Control::Segments { options, on } => segments(ui, id, rect, options, *on),
        Control::Select { shown, .. } => {
            let response = target(ui, id, rect);
            let h = st::transition(&ctx, id.with("hover"), lit(&response));
            let look = Look::fill(SURFACE).border(1.0, LINE_2).radius(st::R_SM);
            let shown_look = Look::fill(st::mix(SURFACE, SURFACE_2, h))
                .border(1.0, st::mix(LINE_2, st::HOVER_LINE, h))
                .radius(st::R_SM);
            css::fill_box(&painter, rect, shown_look);
            let line = css::line_height(&ctx, shown, &TEXT);
            let at = pos2(rect.min.x + 1.0 + SELECT_PAD, rect.center().y - line / 2.0);
            css::draw_text(&painter, at, shown, &TEXT, FG);
            let chevron = pos2(rect.max.x - 1.0 - SELECT_PAD - CHEVRON, rect.center().y - CHEVRON / 2.0);
            let picture = Rect::from_min_size(
                chevron - vec2(vector::CHEVRON_AT, vector::CHEVRON_AT),
                vec2(vector::CHEVRON_BOX, vector::CHEVRON_BOX),
            );
            vector::draw(&painter, Icon::Chevron, picture, FG_2);
            css::record(&ctx, css::Element::text("select", rect, shown, &TEXT, FG).with_look(&look));
            Drawn { input: None, list: response.clicked() }
        }
        Control::Slider { fraction, shown } => slider(ui, id, rect, *fraction, shown),
        Control::Stepper { value, min, max } => stepper(ui, id, rect, *value, (*min, *max)),
        Control::Mono(text) => {
            css::draw_text(&painter, rect.min, text, &MONO, FG_2);
            css::record(&ctx, css::Element::text("mono", rect, text, &MONO, FG_2));
            Drawn::default()
        }
        Control::Buttons(buttons) => {
            let mut x = rect.min.x;
            let mut input = None;
            for (i, b) in buttons.iter().enumerate() {
                let w = btn_width(&ctx, b);
                let r = Rect::from_min_size(pos2(x, rect.min.y), vec2(w, BTN_H));
                if button(ui, id.with(i), r, b) {
                    input = Some(Input::Press(i));
                }
                x += w + TOOLBAR_GAP;
            }
            Drawn::input(input)
        }
        Control::Text { text, hint, max, mono, password } => {
            let ty = if *mono { MONO } else { TEXT };
            let look = Look::fill(BG_2).border(1.0, LINE_2).radius(st::R_SM);
            css::fill_box(&painter, rect, look);
            css::record(&ctx, css::Element::text("input", rect, text, &ty, FG).with_look(&look));
            let inner = Rect::from_min_max(
                pos2(rect.min.x + 1.0 + INPUT_PAD, rect.min.y),
                pos2(rect.max.x - 1.0 - INPUT_PAD, rect.max.y),
            );
            let mut typed = text.clone();
            let hint = Some((hint.as_str(), FG_3));
            let line = Field { ty, color: FG, hint, centred: false, max: *max, password: *password };
            let out = field(ui, id, inner, &mut typed, &line);
            Drawn::input(match () {
                _ if out.submitted => Some(Input::Submit),
                _ if out.cancelled => Some(Input::Cancel),
                _ if typed != *text => Some(Input::Text(typed)),
                _ => None,
            })
        }
    }
}

fn segments(ui: &mut Ui, id: Id, rect: Rect, options: &[(String, bool)], on: Option<usize>) -> Drawn {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let widths = seg_widths(&ctx, options);
    let mut spans = Vec::with_capacity(widths.len());
    let mut x = rect.min.x + 1.0;
    for w in &widths {
        spans.push((x, x + w));
        x += w;
    }
    vector::segments(&painter, rect, &spans, on);
    let look = Look::fill(SURFACE).border(1.0, LINE_2).radius(st::R_SM);
    css::record(&ctx, css::Element::area("seg", rect).with_look(&look));
    let mut input = None;
    let last = options.len().saturating_sub(1);
    for (i, ((text, choosable), (x0, x1))) in options.iter().zip(&spans).enumerate() {
        let span = Rect::from_min_max(pos2(*x0, rect.min.y + 1.0), pos2(*x1, rect.max.y - 1.0));
        let picked = on == Some(i);
        let lit_now = *choosable && !picked && ui.ctx().read_response(id.with(i)).is_some_and(|r| lit(&r));
        let h = st::transition(&ctx, id.with(i).with("hover"), lit_now);
        if h > 0.0 {
            let r = (st::R_SM - 1.0) as u8;
            let corners = egui::CornerRadius {
                nw: if i == 0 { r } else { 0 },
                sw: if i == 0 { r } else { 0 },
                ne: if i == last { r } else { 0 },
                se: if i == last { r } else { 0 },
            };
            painter.rect_filled(css::snapped(&ctx, span), corners, st::mix(SURFACE, SURFACE_2, h));
        }
        let colour = if picked { FG_STRONG } else { st::mix(FG_2, FG, h) };
        let line = css::line_height(&ctx, text, &TEXT);
        let at = pos2(x0 + f32::from(i > 0) + SEG_PAD, span.center().y - line / 2.0);
        css::draw_text(&painter, at, text, &TEXT, colour);
        let e = css::Element::text(if picked { "seg.span.on" } else { "seg.span" }, span, text, &TEXT, colour);
        css::record(&ctx, if picked { e.with_look(&Look::fill(st::CYAN_SOFT)) } else { e });
        // PORT(choice): every choosable part takes the keys, the chosen one too, as the approved mockup's `.seg` parts
        // are all pointer targets: Up / Down reach the row through whichever part lines up, Left / Right walk the parts,
        // and Enter or a click on the chosen part changes nothing. Before (round launcher2) the chosen part took no
        // focus, and Up / Down passed a row whose other parts lay outside the beam (Settings, Gameplay: Button icons at
        // PlayStation 3, 891..972 across, from Open menus' Last picked, 982..1076, went on to Camera order). The
        // console had no launcher.
        if *choosable {
            crate::ui::nav::radius(&ctx, id.with(i), 0.0);
            crate::ui::nav::row(&ctx, id.with(i), rect);
            if target(ui, id.with(i), span).clicked() && !picked {
                input = Some(Input::Pick(i));
            }
        } else {
            ui.interact(span, id.with(i), Sense::hover());
        }
    }
    Drawn::input(input)
}

fn slider(ui: &mut Ui, id: Id, rect: Rect, fraction: f32, shown: &str) -> Drawn {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let bar = Rect::from_min_size(pos2(rect.min.x, rect.center().y - BAR_H / 2.0), vec2(BAR_W, BAR_H));
    let fill_w = (fraction.clamp(0.0, 1.0) * BAR_W * 100.0).round() / 100.0;
    let fill = Rect::from_min_size(bar.min, vec2(fill_w, BAR_H));
    let knob = css::snapped(&ctx, Rect::from_min_size(pos2(fill.max.x - 7.0, bar.min.y - 5.0), vec2(14.0, 14.0)));
    let hit = Rect::from_min_max(pos2(bar.min.x - 7.0, knob.min.y), pos2(bar.max.x + 7.0, knob.max.y));
    let response = ui.interact(hit, id, Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
    let h = st::transition(&ctx, id.with("hover"), lit(&response) || response.dragged());
    let bar_look = Look::fill(st::SURFACE_3).radius(BAR_H / 2.0);
    css::fill_box(&painter, bar, bar_look);
    let fill_look = Look::fill(CYAN).radius(BAR_H / 2.0);
    if fill_w > 0.0 {
        css::fill_box(&painter, fill, Look { fill: st::mix(CYAN, st::CYAN_HOVER, h), ..fill_look });
    }
    painter.circle_filled(knob.center(), SLIDER_KNOB / 2.0 + KNOB_RING, BG);
    if h > 0.0 {
        let ring = st::CARD_HOVER_LINE.gamma_multiply(h);
        painter.circle_filled(knob.center(), SLIDER_KNOB / 2.0 + KNOB_RING, ring);
    }
    painter.circle_filled(knob.center(), SLIDER_KNOB / 2.0, FG_STRONG);
    css::draw_text(&painter, pos2(bar.max.x + SLIDER_GAP, rect.min.y), shown, &MONO, FG_2);
    css::record(&ctx, css::Element::text("slider", rect, shown, &MONO, FG_2));
    css::record(&ctx, css::Element::area("slider.bar", bar).with_look(&bar_look));
    css::record(&ctx, css::Element::area("slider.fill", fill).with_look(&fill_look));
    let input = if response.clicked() || response.dragged() {
        response.interact_pointer_pos().map(|p| Input::Slide(Slide::To(((p.x - bar.min.x) / BAR_W).clamp(0.0, 1.0))))
    } else if response.has_focus() {
        let (left, right) = ui.input(|i| (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight)));
        match (left, right) {
            (true, false) => Some(Input::Slide(Slide::Step(-1))),
            (false, true) => Some(Input::Slide(Slide::Step(1))),
            _ => None,
        }
    } else {
        None
    };
    Drawn::input(input)
}

pub fn button(ui: &mut Ui, id: Id, rect: Rect, b: &Button) -> bool {
    let response = if b.enabled { target(ui, id, rect) } else { ui.interact(rect, id, Sense::hover()) };
    paint_button(ui, &response, rect, b);
    b.enabled && response.clicked()
}

// PORT(choice): the approved mockup shows no button that cannot act; such a button keeps its box and shows its label
// in --fg-3 (the mockup's dimmest text) without the hover. The keyboard's focus on a button looks like the pointer on
// it, and the keys and a pad show the focus ring around it besides (`nav::ring`). `.btn.primary`: --cyan with a --cyan
// border and --cyan-ink text, #7bdcf5 under the pointer (styles.css); a `.btn` --surface-2 under the pointer with the
// border --fg-3 (`st::HOVER_LINE`). The console had no launcher.

pub fn lit(response: &egui::Response) -> bool {
    response.hovered() || response.has_focus()
}

pub fn paint_button(ui: &Ui, response: &egui::Response, rect: Rect, b: &Button) {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let id = response.id;
    let t = st::transition(&ctx, id.with("hover"), b.enabled && lit(response));
    let (fill, border, text) = match b.primary {
        true => (st::mix(CYAN, st::CYAN_HOVER, t), CYAN, CYAN_INK),
        false => (st::mix(SURFACE, SURFACE_2, t), st::mix(LINE_2, st::HOVER_LINE, t), FG),
    };
    let rest = if b.primary { CYAN } else { SURFACE };
    let rest_border = if b.primary { CYAN } else { LINE_2 };
    let down = b.enabled && response.is_pointer_button_down_on();
    let s = st::glide(&ctx, id.with("press"), if down { 0.97 } else { 1.0 }, st::TRANSITION_S);
    let shown = Rect::from_center_size(rect.center(), rect.size() * s);
    let look = Look::fill(fill).border(1.0, border).radius(st::R_SM * s);
    css::fill_box(&painter, shown, look);
    let colour = if b.enabled { text } else { FG_3 };
    let (w, line) = (css::width(&ctx, &b.label, &BTN_TEXT), css::line_height(&ctx, &b.label, &BTN_TEXT));
    let at = pos2(rect.center().x - w / 2.0, rect.center().y - line / 2.0);
    let ty = Type { size: BTN_TEXT.size * s, ..BTN_TEXT };
    css::draw_text(&painter, rect.center() + (at - rect.center()) * s, &b.label, &ty, colour);
    let recorded = Look::fill(rest).border(1.0, rest_border).radius(st::R_SM);
    let path = if b.primary { "btn.primary" } else { "btn" };
    css::record(&ctx, css::Element::text(path, rect, &b.label, &BTN_TEXT, colour).with_look(&recorded));
}

fn stepper(ui: &mut Ui, id: Id, rect: Rect, value: i64, (min, max): (i64, i64)) -> Drawn {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let look = Look::fill(BG_2).border(1.0, LINE_2).radius(st::R_SM);
    css::fill_box(&painter, rect, look);
    css::record(&ctx, css::Element::area("stepper", rect).with_look(&look));
    let inner_h = rect.height() - 2.0;
    let minus = Rect::from_min_size(pos2(rect.min.x + 1.0, rect.min.y + 1.0), vec2(STEP_W, inner_h));
    let middle = Rect::from_min_size(pos2(minus.max.x, minus.min.y), vec2(FIELD_W, inner_h));
    let plus = Rect::from_min_size(pos2(middle.max.x, minus.min.y), vec2(STEP_W, inner_h));
    let mut input = None;
    let inner_r = (st::R_SM - 1.0) as u8;
    for (r, glyph, delta, corners) in [
        (minus, "\u{2212}", -1, egui::CornerRadius { nw: inner_r, sw: inner_r, ..Default::default() }),
        (plus, "+", 1, egui::CornerRadius { ne: inner_r, se: inner_r, ..Default::default() }),
    ] {
        let can = if delta < 0 { value > min } else { value < max };
        let response = if can { target(ui, id.with(glyph), r) } else { ui.interact(r, id.with(glyph), Sense::hover()) };
        let hovered = can && response.hovered();
        if hovered {
            painter.rect_filled(css::snapped(&ctx, r), corners, SURFACE_2);
        }
        let colour = if hovered { FG } else { FG_2 };
        let (w, line) = (css::width(&ctx, glyph, &STEP_TEXT), css::line_height(&ctx, glyph, &STEP_TEXT));
        css::draw_text(&painter, pos2(r.center().x - w / 2.0, r.center().y - line / 2.0), glyph, &STEP_TEXT, colour);
        css::record(&ctx, css::Element::text("stepper.btn", r, glyph, &STEP_TEXT, FG_2));
        if can && response.clicked() {
            input = Some(Input::Step((value + delta).clamp(min, max)));
        }
    }
    for x in [middle.min.x, middle.max.x - 1.0] {
        let edge = Rect::from_min_size(pos2(x, middle.min.y), vec2(1.0, inner_h));
        painter.rect_filled(css::snapped(&ctx, edge), 0.0, LINE);
    }
    css::record(&ctx, css::Element::area("stepper.input", middle));
    let typed_id = id.with("typed");
    let mut typed = ui.data(|d| d.get_temp::<String>(typed_id)).unwrap_or_else(|| value.to_string());
    let content = middle.shrink2(vec2(1.0 + 2.0, 0.0));
    let line = Field { ty: TEXT, color: FG, hint: None, centred: true, max: STEPPER_CHARS, password: false };
    let out = field(ui, id.with("field"), content, &mut typed, &line);
    if out.response.has_focus() {
        ui.data_mut(|d| d.insert_temp(typed_id, typed));
    } else if out.response.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(typed_id));
        if typed != value.to_string() {
            input = Some(Input::Text(typed));
        }
    }
    Drawn::input(input)
}

pub struct Field<'a> {
    pub ty: Type,
    pub color: Color32,
    pub hint: Option<(&'a str, Color32)>,
    pub centred: bool,
    pub max: usize,
    pub password: bool,
}

pub struct FieldOut {
    pub response: egui::Response,
    pub submitted: bool,
    pub cancelled: bool,
}

pub fn field(ui: &mut Ui, id: Id, rect: Rect, text: &mut String, f: &Field<'_>) -> FieldOut {
    let ctx = ui.ctx().clone();
    let font = egui::FontId::new(f.ty.px(), st::input_family(f.ty.family));
    let probe = ctx.fonts_mut(|fonts| fonts.layout_no_wrap("Hg".to_owned(), font.clone(), Color32::WHITE));
    let egui_base = probe.rows.first().map_or(0.0, |r| r.pos.y + r.row.glyphs.first().map_or(0.0, |g| g.pos.y));
    let (ascent, descent) = st::Face::chain(f.ty.family, f.ty.weight, false)[0].metrics(f.ty.size);
    let ppp = ctx.pixels_per_point();
    let line_top = rect.center().y - (ascent + descent) / 2.0;
    let baseline = ((line_top + ascent) * ppp).round() / ppp;
    let edit_rect = Rect::from_min_size(pos2(rect.min.x, baseline - egui_base), vec2(rect.width(), probe.size().y));
    if text.is_empty()
        && let Some((hint, colour)) = f.hint
    {
        let w = css::width(&ctx, hint, &f.ty);
        let x = if f.centred { rect.center().x - w / 2.0 } else { rect.min.x };
        css::draw_text(&ui.painter().with_clip_rect(rect), pos2(x, line_top), hint, &f.ty, colour);
    }
    let align = if f.centred { egui::Align::Center } else { egui::Align::Min };
    let edit = egui::TextEdit::singleline(text)
        .id(id)
        .font(font)
        .text_color(f.color)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .desired_width(rect.width())
        .char_limit(f.max)
        .password(f.password)
        .horizontal_align(align)
        .clip_text(true);
    let response = ui.put(edit_rect, edit);
    let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
    FieldOut { submitted: response.lost_focus() && enter, cancelled: response.lost_focus() && esc, response }
}
