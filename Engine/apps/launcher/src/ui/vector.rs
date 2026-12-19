use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{
    self, Color32, ColorImage, Context, Id, Mesh, Painter, Rect, Shape, TextureHandle, TextureOptions, pos2, vec2,
};
use vello_cpu::color::{AlphaColor, Srgb};
use vello_cpu::kurbo::{self, Affine, BezPath, Cap, Join, Shape as _};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Play,
    Download,
    Gear,
    Pause,
    Discord,
    GitHub,
    Search,
    Chevron,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Paint {
    Fill,
    Stroke(f64),
}

// PORT(choice): the marks' path data and their paint, word for word from the approved mockup's index.html and app.js
// (PLAYICON, DLICON stroke 1.8 and the pause stroke 2.2, viewBox 16 / 24; the gear's circle
// r 3.2 and path with `.gear svg` stroke 1.7; the footer's Discord and GitHub marks). The
// console had no launcher.
const PLAY: &str = "M4 2.5v11l9-5.5z";
const DOWNLOAD: &str = "M8 2v8m-3.5-3.5L8 10l3.5-3.5M2.5 11.5v2.5h11v-2.5";
const GEAR: &str = "M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z";
const PAUSE: &str = "M9 6v12M15 6v12";
// PORT(choice): the Settings search's magnifier, index.html `.search svg` (viewBox 24, two paths, stroke 2, no fill),
// and the dropdown's chevron, styles.css `.select::after` (7 × 7, `border-right` and `border-bottom` 1.5 px, `transform:
// rotate(45deg) translateY(-2px)`). The console had no launcher.
const SEARCH: [&str; 2] = ["M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14Z", "m16 16 5 5"];
pub const CHEVRON_BOX: f32 = 14.0;
pub const CHEVRON_AT: f32 = 3.5;
const DISCORD: &str = "M20.3 4.4A19.8 19.8 0 0 0 15.4 3l-.6 1.3a18.3 18.3 0 0 0-5.5 0L8.6 3a19.7 19.7 0 0 0-4.9 1.5C.5 9.1-.3 13.6.1 18.1a19.9 19.9 0 0 0 6 3l1.3-2a12.9 12.9 0 0 1-2-1l.5-.3a14.2 14.2 0 0 0 12.2 0l.5.4c-.6.4-1.3.7-2 1l1.3 2a19.8 19.8 0 0 0 6-3c.5-5.2-.8-9.7-3.4-13.7ZM8 15.4c-1.2 0-2.2-1.1-2.2-2.4S6.8 10.6 8 10.6s2.2 1.1 2.2 2.4-1 2.4-2.2 2.4Zm8 0c-1.2 0-2.2-1.1-2.2-2.4s1-2.4 2.2-2.4 2.2 1.1 2.2 2.4-1 2.4-2.2 2.4Z";
const GITHUB: &str = "M12 .3a12 12 0 0 0-3.8 23.4c.6.1.8-.3.8-.6v-2c-3.3.7-4-1.6-4-1.6-.6-1.4-1.4-1.8-1.4-1.8-1-.7.1-.7.1-.7 1.2 0 1.9 1.2 1.9 1.2 1 1.8 2.8 1.3 3.5 1 0-.8.4-1.3.7-1.6-2.7-.3-5.5-1.3-5.5-6 0-1.2.5-2.3 1.3-3.1-.2-.4-.6-1.6 0-3.2 0 0 1-.3 3.4 1.2a11.5 11.5 0 0 1 6 0C17.3 4.6 18.3 5 18.3 5c.6 1.6.2 2.8.1 3.2.8.8 1.3 1.9 1.3 3.1 0 4.7-2.8 5.7-5.5 6 .4.4.8 1 .8 2v3c0 .3.2.7.8.6A12 12 0 0 0 12 .3Z";

impl Icon {
    fn spec(self) -> ((f64, f64), Vec<(BezPath, Paint)>) {
        let path = |d: &str| BezPath::from_svg(d).unwrap_or_default();
        match self {
            Self::Play => ((16.0, 16.0), vec![(path(PLAY), Paint::Fill)]),
            Self::Download => ((16.0, 16.0), vec![(path(DOWNLOAD), Paint::Stroke(1.8))]),
            Self::Gear => {
                let circle = kurbo::Circle::new((12.0, 12.0), 3.2).to_path(0.01);
                ((24.0, 24.0), vec![(circle, Paint::Stroke(1.7)), (path(GEAR), Paint::Stroke(1.7))])
            }
            Self::Pause => ((24.0, 24.0), vec![(path(PAUSE), Paint::Stroke(2.2))]),
            Self::Discord => ((24.0, 24.0), vec![(path(DISCORD), Paint::Fill)]),
            Self::GitHub => ((24.0, 24.0), vec![(path(GITHUB), Paint::Fill)]),
            Self::Search => ((24.0, 24.0), SEARCH.iter().map(|d| (path(d), Paint::Stroke(2.0))).collect()),
            Self::Chevron => ((f64::from(CHEVRON_BOX), f64::from(CHEVRON_BOX)), vec![(chevron(), Paint::Fill)]),
        }
    }

    fn snaps(self) -> bool {
        self != Self::Chevron
    }
}

fn chevron() -> BezPath {
    let mut l = BezPath::new();
    for (i, p) in [(5.5, 0.0), (7.0, 0.0), (7.0, 7.0), (0.0, 7.0), (0.0, 5.5), (5.5, 5.5)].into_iter().enumerate() {
        if i == 0 { l.move_to(p) } else { l.line_to(p) }
    }
    l.close_path();
    let centre = kurbo::Vec2::new(3.5, 3.5);
    let at = f64::from(CHEVRON_AT);
    let turn = Affine::translate(centre + kurbo::Vec2::new(at, at))
        * Affine::rotate(std::f64::consts::FRAC_PI_4)
        * Affine::translate((0.0, -2.0))
        * Affine::translate(-centre);
    turn * l
}

type Key = (Icon, u32, u32, u8, u8);

#[derive(Clone, Default)]
struct Cache(Arc<egui::mutex::Mutex<HashMap<Key, TextureHandle>>>);

fn render(icon: Icon, w: u32, h: u32, (qx, qy): (u8, u8)) -> ColorImage {
    let ((vw, vh), paths) = icon.spec();
    let (cw, ch) = (w + 2, h + 2);
    let scale = (f64::from(w) / vw).min(f64::from(h) / vh);
    let (fx, fy) = (f64::from(qx) / 4.0, f64::from(qy) / 4.0);
    let (ox, oy) = ((f64::from(w) - vw * scale) / 2.0 + 1.0 + fx, (f64::from(h) - vh * scale) / 2.0 + 1.0 + fy);
    let (Ok(cw16), Ok(ch16)) = (u16::try_from(cw), u16::try_from(ch)) else {
        return ColorImage::filled([1, 1], Color32::TRANSPARENT);
    };
    let mut ctx = vello_cpu::RenderContext::new(cw16, ch16);
    ctx.set_transform(Affine::translate((ox, oy)) * Affine::scale(scale));
    ctx.set_paint(AlphaColor::<Srgb>::from_rgba8(255, 255, 255, 255));
    for (path, paint) in &paths {
        match paint {
            Paint::Fill => ctx.fill_path(path),
            Paint::Stroke(width) => {
                ctx.set_stroke(
                    kurbo::Stroke::new(*width).with_join(Join::Miter).with_caps(Cap::Butt).with_miter_limit(4.0),
                );
                ctx.stroke_path(path);
            }
        }
    }
    let mut pixmap = vello_cpu::Pixmap::new(cw16, ch16);
    let mut resources = vello_cpu::Resources::new();
    ctx.render(&mut pixmap, &mut resources);
    let pixels = pixmap
        .data_as_u8_slice()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| Color32::from_rgba_premultiplied(p[3], p[3], p[3], p[3]));
    ColorImage::new([cw as usize, ch as usize], pixels.collect())
}

pub fn record(ctx: &Context, icon: Icon, rect: Rect, name: &str) {
    if !super::css::dumping(ctx) {
        return;
    }
    let ((vw, vh), paths) = icon.spec();
    let (w, h) = (f64::from(rect.width()), f64::from(rect.height()));
    let scale = (w / vw).min(h / vh);
    let (ox, oy) = (f64::from(rect.min.x) + (w - vw * scale) / 2.0, f64::from(rect.min.y) + (h - vh * scale) / 2.0);
    for (i, (path, _)) in paths.iter().enumerate() {
        let b = path.bounding_box();
        let at = pos2((ox + b.x0 * scale) as f32, (oy + b.y0 * scale) as f32);
        let size = vec2((b.width() * scale) as f32, (b.height() * scale) as f32);
        let kind = if icon == Icon::Gear && i == 0 { "circle" } else { "path" };
        super::css::record(ctx, super::css::Element::area(&format!("{name}.{kind}"), Rect::from_min_size(at, size)));
    }
}

pub fn draw(painter: &Painter, icon: Icon, rect: Rect, color: Color32) {
    let ctx = painter.ctx();
    let ppp = ctx.pixels_per_point();
    let (px, py) = (rect.min.x * ppp, rect.min.y * ppp);
    let (w, h) = ((rect.width() * ppp).round().max(1.0) as u32, (rect.height() * ppp).round().max(1.0) as u32);
    let split = |v: f32| {
        let q = ((v - v.floor()) * 4.0).round();
        (v.floor() + (q / 4.0).floor(), (q as u8) % 4)
    };
    let ((bx, qx), (by, qy)) = if icon.snaps() { ((px.round(), 0), (py.round(), 0)) } else { (split(px), split(py)) };
    let texture = picture(ctx, (icon, w, h, qx, qy));
    let at = pos2((bx - 1.0) / ppp, (by - 1.0) / ppp);
    let size = vec2((w + 2) as f32, (h + 2) as f32) / ppp;
    let mut mesh = Mesh::with_texture(texture.id());
    mesh.add_rect_with_uv(Rect::from_min_size(at, size), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), color);
    painter.add(Shape::mesh(mesh));
}

fn picture(ctx: &Context, key: Key) -> TextureHandle {
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(Id::new("launcher2 vector cache")).clone());
    let mut map = cache.0.lock();
    if let Some(t) = map.get(&key) {
        return t.clone();
    }
    let (icon, w, h, qx, qy) = key;
    let image = render(icon, w, h, (qx, qy));
    let texture = ctx.load_texture(format!("icon {icon:?} {w}x{h}"), image, TextureOptions::NEAREST);
    map.insert(key, texture.clone());
    texture
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bordered {
    pub fill: Color32,
    pub sides: [(f32, Color32); 4],
    pub radius: f32,
}

fn inner_radii(radius: f64, insets: [f64; 4]) -> [(f64, f64); 4] {
    let [t, r, b, l] = insets;
    let less = |v: f64, by: f64| (v - by).max(0.0);
    [
        (less(radius, l), less(radius, t)),
        (less(radius, r), less(radius, t)),
        (less(radius, r), less(radius, b)),
        (less(radius, l), less(radius, b)),
    ]
}

fn rounded_path(x0: f64, y0: f64, x1: f64, y1: f64, radii: [(f64, f64); 4]) -> BezPath {
    const K: f64 = 0.552_284_75;
    let [(tlx, tly), (trx, try_), (brx, bry), (blx, bly)] = radii;
    let mut p = BezPath::new();
    p.move_to((x0 + tlx, y0));
    p.line_to((x1 - trx, y0));
    p.curve_to((x1 - trx + K * trx, y0), (x1, y0 + try_ - K * try_), (x1, y0 + try_));
    p.line_to((x1, y1 - bry));
    p.curve_to((x1, y1 - bry + K * bry), (x1 - brx + K * brx, y1), (x1 - brx, y1));
    p.line_to((x0 + blx, y1));
    p.curve_to((x0 + blx - K * blx, y1), (x0, y1 - bly + K * bly), (x0, y1 - bly));
    p.line_to((x0, y0 + tly));
    p.curve_to((x0, y0 + tly - K * tly), (x0 + tlx - K * tlx, y0), (x0 + tlx, y0));
    p.close_path();
    p
}

fn paint(c: Color32) -> AlphaColor<Srgb> {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    AlphaColor::<Srgb>::from_rgba8(r, g, b, a)
}

fn render_bordered(look: Bordered, w: u16, h: u16, ppp: f64) -> ColorImage {
    let mut ctx = vello_cpu::RenderContext::new(w, h);
    let (x1, y1) = (f64::from(w), f64::from(h));
    let insets = look.sides.map(|(width, _)| f64::from(width) * ppp);
    let radius = f64::from(look.radius) * ppp;
    let outer = rounded_path(0.0, 0.0, x1, y1, [(radius, radius); 4]);
    let [t, r, b, l] = insets;
    let radii_in = inner_radii(radius, insets);
    let inner = rounded_path(l, t, x1 - r, y1 - b, radii_in);
    ctx.set_paint(paint(look.fill));
    ctx.fill_path(&outer);
    let mut ring = outer.clone();
    ring.extend(inner.elements().iter().copied());
    let o = [(0.0, 0.0), (x1, 0.0), (x1, y1), (0.0, y1)];
    let i = [(l, t), (x1 - r, t), (x1 - r, y1 - b), (l, y1 - b)];
    let inward = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)];
    let moved: [(f64, f64); 4] = std::array::from_fn(|k| {
        let ((rx, ry), (sx, sy)) = (radii_in[k], inward[k]);
        if rx == 0.0 && ry == 0.0 {
            return i[k];
        }
        intersection(o[k], i[k], (i[k].0 + sx * rx, i[k].1), (i[k].0, i[k].1 + sy * ry)).unwrap_or(i[k])
    });
    let mut done = [false; 4];
    for side in 0..4 {
        if done[side] {
            continue;
        }
        let colour = look.sides[side].1;
        let mut region = BezPath::new();
        for (other, (_, c)) in look.sides.iter().enumerate().skip(side) {
            if *c != colour {
                continue;
            }
            done[other] = true;
            let (a, c) = (other, (other + 1) % 4);
            region.move_to(o[a]);
            region.line_to(o[c]);
            region.line_to(moved[c]);
            region.line_to(moved[a]);
            region.close_path();
        }
        ctx.set_fill_rule(vello_cpu::peniko::Fill::NonZero);
        ctx.push_clip_layer(&region);
        ctx.set_fill_rule(vello_cpu::peniko::Fill::EvenOdd);
        ctx.set_paint(paint(colour));
        ctx.fill_path(&ring);
        ctx.pop_layer();
    }
    let mut pixmap = vello_cpu::Pixmap::new(w, h);
    let mut resources = vello_cpu::Resources::new();
    ctx.render(&mut pixmap, &mut resources);
    let pixels = pixmap
        .data_as_u8_slice()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3]));
    ColorImage::new([usize::from(w), usize::from(h)], pixels.collect())
}

fn intersection(p1: (f64, f64), p2: (f64, f64), d1: (f64, f64), d2: (f64, f64)) -> Option<(f64, f64)> {
    let (px, py, dx, dy) = (p2.0 - p1.0, p2.1 - p1.1, d2.0 - d1.0, d2.1 - d1.1);
    let denom = px * dy - py * dx;
    if denom == 0.0 {
        return None;
    }
    let param = ((d1.0 - p1.0) * dy - (d1.1 - p1.1) * dx) / denom;
    Some((p1.0 + param * px, p1.1 + param * py))
}

type BoxKey = (String, u16, u16, u32);

#[derive(Clone, Default)]
struct BoxCache(Arc<egui::mutex::Mutex<HashMap<BoxKey, TextureHandle>>>);

pub fn bordered(painter: &Painter, rect: Rect, look: Bordered) {
    cached(painter, rect, format!("{look:?}"), |w, h, ppp| render_bordered(look, w, h, ppp));
}

fn cached(painter: &Painter, rect: Rect, key: String, make: impl FnOnce(u16, u16, f64) -> ColorImage) {
    let ctx = painter.ctx();
    let ppp = ctx.pixels_per_point();
    let (x0, y0) = ((rect.min.x * ppp).round(), (rect.min.y * ppp).round());
    let (x1, y1) = ((rect.max.x * ppp).round(), (rect.max.y * ppp).round());
    let (Ok(w), Ok(h)) = (u16::try_from((x1 - x0) as i64), u16::try_from((y1 - y0) as i64)) else {
        return;
    };
    if w == 0 || h == 0 {
        return;
    }
    let key = (key, w, h, ppp.to_bits());
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<BoxCache>(Id::new("launcher2 bordered cache")).clone());
    let texture = {
        let mut map = cache.0.lock();
        match map.get(&key) {
            Some(t) => t.clone(),
            None => {
                let texture = ctx.load_texture("box", make(w, h, f64::from(ppp)), TextureOptions::NEAREST);
                map.insert(key, texture.clone());
                texture
            }
        }
    };
    let at = pos2(x0 / ppp, y0 / ppp);
    let mut mesh = Mesh::with_texture(texture.id());
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    mesh.add_rect_with_uv(Rect::from_min_size(at, vec2(f32::from(w), f32::from(h)) / ppp), uv, Color32::WHITE);
    painter.add(Shape::mesh(mesh));
}

pub fn segments(painter: &Painter, rect: Rect, spans: &[(f32, f32)], on: Option<usize>) {
    use super::style::{CYAN, CYAN_SOFT, LINE, LINE_2, R_SM, SURFACE};
    let ppp = painter.ctx().pixels_per_point();
    let x0 = (rect.min.x * ppp).round();
    let edges: Vec<(f64, f64)> =
        spans.iter().map(|(a, b)| (f64::from((a * ppp).round() - x0), f64::from((b * ppp).round() - x0))).collect();
    let key = format!("seg {edges:?} {on:?}");
    cached(painter, rect, key, |w, h, ppp| {
        let mut ctx = vello_cpu::RenderContext::new(w, h);
        let (x1, y1) = (f64::from(w), f64::from(h));
        let (one, radius) = (ppp, f64::from(R_SM) * ppp);
        let outer = rounded_path(0.0, 0.0, x1, y1, [(radius, radius); 4]);
        let inner = rounded_path(one, one, x1 - one, y1 - one, [(radius - one, radius - one); 4]);
        ctx.set_paint(paint(SURFACE));
        ctx.fill_path(&outer);
        ctx.push_clip_layer(&inner);
        let rect = |a: f64, b: f64, top: f64, bottom: f64| kurbo::Rect::new(a, top, b, bottom).to_path(0.01);
        if let Some(&(a, b)) = on.and_then(|i| edges.get(i)) {
            ctx.set_paint(paint(CYAN_SOFT));
            ctx.fill_path(&rect(a, b, one, y1 - one));
            let left = if on == Some(0) { a } else { a + one };
            ctx.set_paint(paint(CYAN));
            ctx.fill_path(&rect(left, b, y1 - one - 2.0 * ppp, y1 - one));
        }
        ctx.set_paint(paint(LINE));
        for &(a, _) in edges.iter().skip(1) {
            ctx.fill_path(&rect(a, a + one, one, y1 - one));
        }
        ctx.pop_layer();
        let mut ring = outer.clone();
        ring.extend(inner.elements().iter().copied());
        ctx.set_fill_rule(vello_cpu::peniko::Fill::EvenOdd);
        ctx.set_paint(paint(LINE_2));
        ctx.fill_path(&ring);
        let mut pixmap = vello_cpu::Pixmap::new(w, h);
        let mut resources = vello_cpu::Resources::new();
        ctx.render(&mut pixmap, &mut resources);
        let pixels = pixmap
            .data_as_u8_slice()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3]));
        ColorImage::new([usize::from(w), usize::from(h)], pixels.collect())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mockups_paths_parse_inside_their_boxes() {
        let all = [Icon::Play, Icon::Download, Icon::Gear, Icon::Pause, Icon::Discord, Icon::GitHub, Icon::Search];
        for icon in all.into_iter().chain([Icon::Chevron]) {
            let ((vw, vh), paths) = icon.spec();
            for (path, _) in paths {
                let b = path.bounding_box();
                assert!(!path.elements().is_empty(), "{icon:?}");
                assert!(b.x0 >= -0.5 && b.y0 >= -0.5 && b.x1 <= vw + 0.5 && b.y1 <= vh + 0.5, "{icon:?}: {b:?}");
            }
        }
    }

    #[test]
    fn the_play_triangle_is_covered_inside() {
        let image = render(Icon::Play, 16, 16, (0, 0));
        let at = |x: usize, y: usize| image.pixels[y * image.size[0] + x].a();
        assert_eq!(at(1 + 6, 1 + 8), 255, "inside");
        assert_eq!(at(1 + 14, 1 + 2), 0, "outside");
    }
}
