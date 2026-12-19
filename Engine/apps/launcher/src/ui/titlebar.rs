use std::sync::Arc;

use eframe::egui::mutex::Mutex;
use eframe::egui::{
    self, Color32, CursorIcon, Id, Painter, Pos2, Rect, ResizeDirection, Sense, Ui, ViewportCommand, pos2, vec2,
};

use super::css::{self, Type};
use super::frame::Frame;
use super::picture::{Cover, Mips, Pictures, Placed};
use super::style::{self, FG_2};

// PORT(choice): the title bar of the approved mockup, styles.css: 32 px high, the mark's box 18 × 14 16 from the left
// and 8 before the name (Geist 13, --fg-2), each window button 46 wide with its glyph (–, □, ✕: Geist 13 and the
// fallback face Chrome drew the mockup's □ and ✕ with). The console had no launcher.
pub const BUTTON_W: f32 = 46.0;
pub const BUTTON_H: f32 = 32.0;
pub const EDGE_PX: f32 = 6.0;
pub const CORNER_PX: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Minimize,
    Maximize,
    Close,
}

impl Button {
    const ALL: [Button; 3] = [Button::Minimize, Button::Maximize, Button::Close];

    pub fn name(self) -> &'static str {
        match self {
            Button::Minimize => "window_minimize",
            Button::Maximize => "window_maximize",
            Button::Close => "window_close",
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Button::Minimize => "\u{2013}",
            Button::Maximize => "\u{25A1}",
            Button::Close => "\u{2715}",
        }
    }
}

pub fn buttons(f: &Frame) -> [(Button, Rect); 3] {
    let right = f.inner.right();
    Button::ALL.map(|b| {
        let i = Button::ALL.iter().position(|x| *x == b).unwrap_or(0) as f32;
        (b, Rect::from_min_size(pos2(right - BUTTON_W * (3.0 - i), f.inner.top()), vec2(BUTTON_W, BUTTON_H)))
    })
}

pub fn drag_area(f: &Frame) -> Rect {
    f.titlebar()
}

pub fn zones(screen: Rect, ppp: f32) -> Vec<(ResizeDirection, u8, Rect)> {
    let (edge, corner) = (EDGE_PX / ppp, CORNER_PX / ppp);
    let (x0, x1, y0, y1) = (screen.left(), screen.right(), screen.top(), screen.bottom());
    let r = |a: Pos2, b: Pos2| Rect::from_two_pos(a, b);
    let mut out = vec![
        (ResizeDirection::North, 0, r(pos2(x0 + corner, y0), pos2(x1 - corner, y0 + edge))),
        (ResizeDirection::South, 0, r(pos2(x0 + corner, y1 - edge), pos2(x1 - corner, y1))),
        (ResizeDirection::West, 0, r(pos2(x0, y0 + corner), pos2(x0 + edge, y1 - corner))),
        (ResizeDirection::East, 0, r(pos2(x1 - edge, y0 + corner), pos2(x1, y1 - corner))),
    ];
    for (direction, at, inward) in [
        (ResizeDirection::NorthWest, screen.left_top(), vec2(1.0, 1.0)),
        (ResizeDirection::NorthEast, screen.right_top(), vec2(-1.0, 1.0)),
        (ResizeDirection::SouthWest, screen.left_bottom(), vec2(1.0, -1.0)),
        (ResizeDirection::SouthEast, screen.right_bottom(), vec2(-1.0, -1.0)),
    ] {
        out.push((direction, 0, r(at, at + vec2(corner * inward.x, edge * inward.y))));
        out.push((direction, 1, r(at, at + vec2(edge * inward.x, corner * inward.y))));
    }
    out
}

fn cursor(direction: ResizeDirection) -> CursorIcon {
    match direction {
        ResizeDirection::North => CursorIcon::ResizeNorth,
        ResizeDirection::South => CursorIcon::ResizeSouth,
        ResizeDirection::East => CursorIcon::ResizeEast,
        ResizeDirection::West => CursorIcon::ResizeWest,
        ResizeDirection::NorthEast => CursorIcon::ResizeNorthEast,
        ResizeDirection::SouthEast => CursorIcon::ResizeSouthEast,
        ResizeDirection::NorthWest => CursorIcon::ResizeNorthWest,
        ResizeDirection::SouthWest => CursorIcon::ResizeSouthWest,
    }
}

// PORT(choice): the title bar shows the launcher's icon (the window's own, `gpu::ICON`: the maintainer's art,
// `Engine/assets/branding/launcher_icon_256.png`) where the approved mockup has its cyan mark (index.html
// `svg.mark`, styles.css `.titlebar .mark` 18 × 14), by the coordinator's word of 2026-12-18 (the maintainer's icon
// rather than a mark of the redesign's own): 14 × 14, the mark's height, centred in the mark's 18 px so that the name
// stays where the mockup puts it; drawn as Chrome draws an `<img>` smaller than its file (`picture.rs`). The console had
// no launcher.
const ICON_PX: f32 = 14.0;

type IconSlot = (Option<Mips>, Pictures);

#[derive(Clone, Default)]
struct IconCache(Arc<Mutex<Option<IconSlot>>>);

fn draw_icon(painter: &Painter, rect: Rect) {
    let ctx = painter.ctx();
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<IconCache>(Id::new("launcher2 title bar icon")).clone());
    let mut slot = cache.0.lock();
    let (mips, pictures) = slot.get_or_insert_with(|| (decode_icon(), Pictures::default()));
    if let Some(mips) = mips {
        let placed = Placed { id: 0, rect, cover: Cover { x: 0.5, y: 0.5 }, radii: [0.0; 4] };
        pictures.draw(painter, mips, placed);
    }
}

fn decode_icon() -> Option<Mips> {
    let icon = eframe::icon_data::from_png_bytes(crate::gpu::ICON).ok()?;
    Some(Mips::new(icon.width, icon.height, icon.rgba))
}

// PORT(choice): while the window is not the active one the window buttons' glyphs are --fg-3, the mockup's dimmed text
// (styles.css `:root`), not its --fg-2 (the approved design: "dimmed when the window is inactive"; the mockup draws
// only the active window); the hover stays as it is. The console had no launcher.
const INACTIVE: Color32 = style::FG_3;

// PORT(choice): while the window is maximized the maximize button shows a restore glyph, two overlapping squares, as
// the systems' own title bars do (Windows' "ChromeRestore", GNOME's and KDE's restore icons); the mockup has no
// maximized window and Geist and DejaVu Sans have no such character. It fills the ink box of the □ it replaces
// (DejaVu Sans U+25A1, the face Chrome drew the mockup's □ with: the square 186…1749 across and −252…1316 up of 2048
// units, its line 114 units wide): the front square four fifths of the box at its bottom left, the back square as
// large a fifth up and to the right, drawn where the front one leaves it open. The console had no launcher.
const SQUARE_UNITS: f32 = 2048.0;
const SQUARE_X: [f32; 2] = [186.0, 1749.0];
const SQUARE_Y: [f32; 2] = [-252.0, 1316.0];
const SQUARE_LINE: f32 = 114.0;

fn restore_glyph(painter: &Painter, at: Pos2, ty: &Type, colour: Color32) {
    let ctx = painter.ctx();
    let k = ty.px() / SQUARE_UNITS;
    let baseline = css::baseline(ctx, at.y, "\u{25A1}", ty);
    let ppp = ctx.pixels_per_point();
    let px = |v: f32| (v * ppp).round() / ppp;
    let ink = Rect::from_min_max(
        pos2(px(at.x + SQUARE_X[0] * k), px(baseline - SQUARE_Y[1] * k)),
        pos2(px(at.x + SQUARE_X[1] * k), px(baseline - SQUARE_Y[0] * k)),
    );
    let line = (SQUARE_LINE * k * ppp).round().max(1.0) / ppp;
    let step = px(ink.width() / 5.0);
    let stroke = egui::Stroke::new(line, colour);
    let front = Rect::from_min_max(pos2(ink.min.x, ink.min.y + step), pos2(ink.max.x - step, ink.max.y));
    painter.rect_stroke(front, 0.0, stroke, egui::StrokeKind::Inside);
    let back =
        Rect::from_min_max(pos2(ink.min.x + step, ink.min.y), pos2(ink.max.x, ink.max.y - step)).shrink(line / 2.0);
    let points = vec![
        pos2(back.min.x, front.min.y),
        back.left_top(),
        back.right_top(),
        back.right_bottom(),
        pos2(front.max.x, back.max.y),
    ];
    painter.add(egui::Shape::line(points, stroke));
}

#[cfg(windows)]
fn system_maximize(ctx: &egui::Context, layer: egui::LayerId, rect: Rect, ppp: f32) -> (bool, bool) {
    let open = ctx.layer_id_at(rect.center()) == Some(layer);
    let px = |v: f32| (v * ppp).round() as i32;
    let place = open.then(|| [px(rect.left()), px(rect.top()), px(rect.right()), px(rect.bottom())]);
    crate::window_windows::maximize_button(place)
}

#[cfg(not(windows))]
fn system_maximize(_ctx: &egui::Context, _layer: egui::LayerId, _rect: Rect, _ppp: f32) -> (bool, bool) {
    (false, false)
}

pub fn show(ui: &mut Ui, f: &Frame, forced: Option<&str>) {
    let ctx = ui.ctx().clone();
    let (maximized, fullscreen) =
        ctx.input(|i| (i.viewport().maximized.unwrap_or(false), i.viewport().fullscreen.unwrap_or(false)));
    let drag = ui.interact(drag_area(f), ui.id().with("window drag"), Sense::CLICK | Sense::DRAG);
    if drag.double_clicked() && !fullscreen {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if drag.drag_started_by(egui::PointerButton::Primary) && !fullscreen {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    let painter = ui.painter().clone();
    let bar = f.titlebar();
    let name = Type::sans(400, 13.0);
    let line = css::line_height(&ctx, "Project Avalanche", &name);
    let mark = Rect::from_min_size(f.at(16.0, (BUTTON_H - 14.0) / 2.0), vec2(18.0, 14.0));
    let icon = Rect::from_center_size(mark.center(), vec2(ICON_PX, ICON_PX));
    draw_icon(&painter, icon);
    css::record(&ctx, css::Element::area("titlebar.mark", icon));
    let text_at = pos2(mark.max.x + 8.0, bar.min.y + (BUTTON_H - line) / 2.0);
    css::text(&painter, "titlebar.name", text_at, "Project Avalanche", &name, FG_2);
    css::record(&ctx, css::Element::area("titlebar", bar));
    let inactive = ctx.input(|i| i.viewport().focused) == Some(false);
    for (button, rect) in buttons(f) {
        let response = ui.interact(rect, ui.id().with(button.name()), Sense::CLICK);
        let (system_hover, system_click) = match button {
            Button::Maximize => system_maximize(&ctx, ui.layer_id(), rect, f.ppp),
            _ => (false, false),
        };
        let hovered = response.hovered() || system_hover || forced == Some(button.name());
        let rest = if inactive { INACTIVE } else { FG_2 };
        let (fill, colour) = match (hovered, button) {
            (true, Button::Close) => (style::CLOSE_HOVER, Color32::WHITE),
            (true, _) => (style::CAP_HOVER, FG_2),
            (false, _) => (Color32::TRANSPARENT, rest),
        };
        painter.rect_filled(rect, 0.0, fill);
        let glyph = button.glyph();
        let w = css::width(&ctx, glyph, &name);
        let h = css::line_height(&ctx, glyph, &name);
        let at = pos2(rect.center().x - w / 2.0, rect.center().y - h / 2.0);
        if button == Button::Maximize && maximized {
            restore_glyph(&painter, at, &name, colour);
        } else {
            css::draw_text(&painter, at, glyph, &name, colour);
        }
        css::record(&ctx, css::Element::text(&format!("caps.{}", button.name()), rect, glyph, &name, colour));
        if button == Button::Minimize {
            css::record(
                &ctx,
                css::Element::area("caps", Rect::from_min_size(rect.min, vec2(BUTTON_W * 3.0, BUTTON_H))),
            );
        }
        if response.clicked() || system_click {
            ctx.send_viewport_cmd(match button {
                Button::Minimize => ViewportCommand::Minimized(true),
                Button::Maximize => ViewportCommand::Maximized(!maximized),
                Button::Close => ViewportCommand::Close,
            });
        }
    }
    if !maximized && !fullscreen {
        edges(ui, f.window, f.ppp);
    }
}

fn edges(ui: &mut Ui, window: Rect, ppp: f32) {
    for (direction, arm, rect) in zones(window, ppp) {
        let id = ui.id().with(("window resize", direction as u8, arm));
        let response = ui.interact(rect, id, Sense::DRAG).on_hover_cursor(cursor(direction));
        if response.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(direction));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    Minimize,
    Maximize,
    Close,
    Move,
    Resize,
    At(Pos2),
    Hover(Pos2),
}

const POINT_MAX: f32 = 16384.0;

fn point(text: &str) -> Option<Pos2> {
    let (x, y) = text.split_once(':')?;
    let v = |t: &str| t.parse::<f32>().ok().filter(|v| v.is_finite() && (0.0..=POINT_MAX).contains(v));
    Some(pos2(v(x)?, v(y)?))
}

impl Click {
    pub const NAMES: [(&'static str, Click); 5] = [
        ("minimize", Click::Minimize),
        ("maximize", Click::Maximize),
        ("close", Click::Close),
        ("move", Click::Move),
        ("resize", Click::Resize),
    ];

    pub fn parse(name: &str) -> Option<Click> {
        if let Some(found) = Self::NAMES.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
            return Some(found.1);
        }
        match name.strip_prefix("hover:") {
            Some(at) => point(at).map(Click::Hover),
            None => point(name).map(Click::At),
        }
    }

    pub fn frames(self, f: &Frame) -> Vec<Vec<egui::Event>> {
        let all = buttons(f);
        let press = |p: Pos2, pressed: bool| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let click = |p: Pos2| vec![vec![egui::Event::PointerMoved(p), press(p, true)], vec![press(p, false)]];
        let drag = |p: Pos2, by: egui::Vec2| {
            let to = p + by;
            vec![
                vec![egui::Event::PointerMoved(p), press(p, true)],
                vec![egui::Event::PointerMoved(to)],
                vec![press(to, false)],
            ]
        };
        let edge = EDGE_PX / f.ppp / 2.0;
        match self {
            Click::Minimize => click(all[0].1.center()),
            Click::Maximize => click(all[1].1.center()),
            Click::Close => click(all[2].1.center()),
            Click::Move => drag(pos2(f.window.center().x, f.inner.top() + BUTTON_H / 2.0), vec2(40.0, 30.0)),
            Click::Resize => drag(f.window.right_bottom() - vec2(edge, edge), vec2(-40.0, -30.0)),
            Click::At(at) => click(f.inner.min + at.to_vec2()),
            Click::Hover(at) => vec![vec![egui::Event::PointerMoved(f.inner.min + at.to_vec2())]],
        }
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Rect, ResizeDirection, pos2, vec2};

    use super::*;

    #[test]
    fn the_title_bar_icon_decodes() {
        let mips = decode_icon().expect("the built-in icon decodes");
        assert_eq!(mips.size(), (256, 256));
        assert_eq!(mips.sample(0, 0.5, 0.5), [0.0; 4]);
    }

    #[test]
    fn the_edges_and_corners_resize_and_the_inside_does_not() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
        let at_ppp = |ppp: f32, x: f32, y: f32| {
            zones(screen, ppp).into_iter().find(|(_, _, r)| r.contains(pos2(x, y))).map(|(d, _, _)| d)
        };
        let at = |x: f32, y: f32| at_ppp(1.0, x, y);
        assert_eq!(at(640.0, 360.0), None);
        assert_eq!(at(640.0, 2.0), Some(ResizeDirection::North));
        assert_eq!(at(640.0, 718.0), Some(ResizeDirection::South));
        assert_eq!(at(1.0, 360.0), Some(ResizeDirection::West));
        assert_eq!(at(1279.0, 360.0), Some(ResizeDirection::East));
        assert_eq!(at(2.0, 2.0), Some(ResizeDirection::NorthWest));
        assert_eq!(at(12.0, 2.0), Some(ResizeDirection::NorthWest));
        assert_eq!(at(1279.0, 12.0), Some(ResizeDirection::NorthEast));
        assert_eq!(at(2.0, 712.0), Some(ResizeDirection::SouthWest));
        assert_eq!(at(1272.0, 719.0), Some(ResizeDirection::SouthEast));
        assert_eq!(at(640.0, 8.0), None, "past the band");
        assert_eq!(at_ppp(2.0, 640.0, 2.0), Some(ResizeDirection::North));
        assert_eq!(at_ppp(2.0, 640.0, 4.0), None);
    }

    #[test]
    fn the_buttons_sit_in_the_window_corner_at_every_size() {
        for (w, h, edge) in [(1280.0, 800.0, false), (960.0, 600.0, false), (1920.0, 1080.0, true)] {
            let f = Frame::new(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h)), 1.0, edge);
            let all = buttons(&f);
            assert_eq!(all[2].1.right(), f.inner.right(), "{w} x {h}");
            assert!(all[0].1.right() == all[1].1.left() && all[1].1.right() == all[2].1.left(), "{w} x {h}: shared");
            assert_eq!(all[0].1.top(), f.inner.top(), "{w} x {h}");
            if (w, h) == (1280.0, 800.0) {
                assert_eq!(f.local(all[0].1.min), pos2(1140.0, 0.0));
            }
            assert!(drag_area(&f).bottom() <= f.topbar().top(), "{w} x {h}");
        }
    }

    fn run(frames: Vec<Vec<egui::Event>>) -> Vec<Vec<ViewportCommand>> {
        let ctx = egui::Context::default();
        crate::ui::theme::install(&ctx);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
        let mut out = Vec::new();
        for (i, events) in std::iter::once(Vec::new()).chain(frames).enumerate() {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(i as f64 / 10.0),
                events,
                ..egui::RawInput::default()
            };
            let output = ctx.run_ui(input, |ui| show(ui, &Frame::new(screen, 1.0, false), None));
            let commands = output.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.commands.clone());
            output.drop_without_applying_deltas();
            out.push(commands.unwrap_or_default());
        }
        out.remove(0);
        out
    }

    fn at(x: f32, y: f32) -> egui::Event {
        egui::Event::PointerMoved(pos2(x, y))
    }

    fn button(x: f32, y: f32, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: pos2(x, y),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn click(x: f32, y: f32) -> Vec<Vec<egui::Event>> {
        vec![vec![at(x, y), button(x, y, true)], vec![button(x, y, false)]]
    }

    #[test]
    fn the_buttons_minimize_maximize_and_close() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
        let all = buttons(&Frame::new(screen, 1.0, false));
        for (button, rect, wanted) in [
            (Button::Minimize, all[0].1, ViewportCommand::Minimized(true)),
            (Button::Maximize, all[1].1, ViewportCommand::Maximized(true)),
            (Button::Close, all[2].1, ViewportCommand::Close),
        ] {
            let c = rect.center();
            let sent = run(click(c.x, c.y)).concat();
            assert_eq!(sent, [wanted], "{button:?}");
        }
    }

    #[test]
    fn the_top_band_moves_the_window_and_a_double_click_maximizes_it() {
        let sent = run(vec![vec![at(700.0, 20.0), button(700.0, 20.0, true)], vec![at(740.0, 30.0)]]).concat();
        assert_eq!(sent, [ViewportCommand::StartDrag]);
        let sent = run(vec![vec![at(60.0, 16.0), button(60.0, 16.0, true)], vec![at(100.0, 26.0)]]).concat();
        assert_eq!(sent, [ViewportCommand::StartDrag]);
        let mut twice = click(700.0, 20.0);
        twice.extend(click(700.0, 20.0));
        assert_eq!(run(twice).concat(), [ViewportCommand::Maximized(true)]);
        assert!(
            run(vec![vec![at(700.0, 300.0), button(700.0, 300.0, true)], vec![at(740.0, 330.0)]]).concat().is_empty()
        );
    }

    #[test]
    fn the_edges_and_corners_start_the_systems_resize() {
        for (x, y, direction) in [
            (640.0, 1.0, ResizeDirection::North),
            (1279.0, 400.0, ResizeDirection::East),
            (1.0, 400.0, ResizeDirection::West),
            (640.0, 719.0, ResizeDirection::South),
            (1279.0, 719.0, ResizeDirection::SouthEast),
            (1.0, 1.0, ResizeDirection::NorthWest),
        ] {
            let sent = run(vec![vec![at(x, y), button(x, y, true)], vec![at(x - 10.0, y - 10.0)]]).concat();
            assert_eq!(sent, [ViewportCommand::BeginResize(direction)], "{x}, {y}");
        }
    }

    #[test]
    fn the_click_names() {
        for (name, click) in Click::NAMES {
            assert_eq!(Click::parse(name), Some(click));
        }
        assert_eq!(Click::parse("drag"), None);
    }
}
