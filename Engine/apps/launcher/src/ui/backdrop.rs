use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui::{Color32, ColorImage, Context, Painter, Rect, TextureHandle, TextureOptions, pos2};

use super::frame::Frame;
use super::picture::Mips;
use super::style;

static ART: &[u8] = include_bytes!("../../assets/art/hero-ridgeline.webp");

fn decode() -> Result<Mips, String> {
    let image = image::load_from_memory_with_format(ART, image::ImageFormat::WebP)
        .map_err(|e| format!("the art does not decode: {e}"))?
        .to_rgba8();
    let (w, h) = image.dimensions();
    Ok(Mips::new(w, h, image.into_raw()))
}

fn art() -> Option<&'static Mips> {
    static LEVELS: OnceLock<Option<Mips>> = OnceLock::new();
    LEVELS
        .get_or_init(|| match decode() {
            Ok(l) => Some(l),
            Err(e) => {
                ssx_core::eprintln!("launcher: {e}; the Play page is drawn without it");
                None
            }
        })
        .as_ref()
}

// PORT(choice): the glows of the approved mockup, styles.css `.glow`: the haze `radial-gradient(ellipse 760px 620px at
// 100% 10%, rgba(56,170,214,.08) 0%, .07 35%, .03 58%, .008 75%, 0 85%)` over the glow `radial-gradient(ellipse 900px
// 640px at -4% 106%, rgba(56,170,214,.30) 0%, .13 34%, .04 58%, 0 78%)` (the maintainer's "a bit more subtle"). The
// console had no launcher.
const GLOW_RGB: [f32; 3] = [56.0, 170.0, 214.0];
const HAZE: [(f32, f32); 5] = [(0.0, 0.08), (0.35, 0.07), (0.58, 0.03), (0.75, 0.008), (0.85, 0.0)];
const CORNER: [(f32, f32); 4] = [(0.0, 0.30), (0.34, 0.13), (0.58, 0.04), (0.78, 0.0)];

// PORT(choice): the art band of the approved mockup, styles.css `.art` and app.js `rails()`: the picture 74 % of the
// window wide (9:16 high), its top at 19 % of the height less a fifth of its height, at the window's right edge; the
// band from the top bar's bottom (88 px) to its bottom edge; masks `linear-gradient(90deg, transparent 0, #000 36%)`
// and `linear-gradient(180deg, #000 50%, rgba(0,0,0,.42) 100%)` intersected; opacity .92; screen blend. The console
// had no launcher.
const ART_WIDTH: f32 = 0.74;
const ART_PEAK: f32 = 0.19;
const ART_OPACITY: f32 = 0.92;
const FADE_IN: f32 = 0.36;
const BASE_ALPHA: f32 = 0.42;

fn stop(t: f32, stops: &[(f32, f32)]) -> f32 {
    let Some(first) = stops.first() else { return 0.0 };
    if t <= first.0 {
        return first.1;
    }
    for w in stops.windows(2) {
        if t <= w[1].0 {
            return w[0].1 + (t - w[0].0) / (w[1].0 - w[0].0) * (w[1].1 - w[0].1);
        }
    }
    stops.last().map_or(0.0, |s| s.1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub w: u32,
    pub h: u32,
    pub ppp_milli: u32,
    pub play: bool,
}

pub fn compose(key: Key) -> ColorImage {
    let (wp, hp) = (key.w as usize, key.h as usize);
    let ppp = key.ppp_milli as f32 / 1000.0;
    let (w, h) = (key.w as f32 / ppp, key.h as f32 / ppp);
    let g = Frame::grid(w, h, key.play);
    let mut rgb = vec![[0u8; 3]; wp * hp];
    let art = if key.play { art() } else { None };
    let iw = (w * ART_WIDTH).round();
    let ih = (iw * 9.0 / 16.0).round();
    let itop = (h * ART_PEAK - ih * 0.2).round();
    let left = w - iw;
    let (sw, sh) = art.map_or((1.0, 1.0), |a| (a.size().0 as f32, a.size().1 as f32));
    let level = art.map(|a| a.level_for(iw * ppp / sw)).unwrap_or(0);
    for yp in 0..hp {
        let y = (yp as f32 + 0.5) / ppp;
        for xp in 0..wp {
            let x = (xp as f32 + 0.5) / ppp;
            let t2 = (((x + 0.04 * w) / 900.0).powi(2) + ((y - 1.06 * h) / 640.0).powi(2)).sqrt();
            let t1 = (((x - w) / 760.0).powi(2) + ((y - 0.1 * h) / 620.0).powi(2)).sqrt();
            let (a2, a1) = (stop(t2, &CORNER), stop(t1, &HAZE));
            let bg = [style::BG.r(), style::BG.g(), style::BG.b()];
            let mut c = [0.0f32; 3];
            for k in 0..3 {
                let v = f32::from(bg[k]) * (1.0 - a2) + GLOW_RGB[k] * a2;
                c[k] = (v * (1.0 - a1) + GLOW_RGB[k] * a1).round();
            }
            if let Some(a) = art
                && x >= left
                && y >= 88.0
                && y < g.base
            {
                let m1 = ((x - left) / (FADE_IN * iw)).clamp(0.0, 1.0);
                let t = (y - 88.0) / (g.base - 88.0);
                let m2 = if t <= 0.5 { 1.0 } else { 1.0 + (t - 0.5) / 0.5 * (BASE_ALPHA - 1.0) };
                let alpha = ART_OPACITY * m1 * m2;
                let s = a.sample(level, (x - left) * sw / iw, (y - itop) * sh / ih);
                for k in 0..3 {
                    let b = c[k] / 255.0;
                    c[k] = ((b + alpha * s[k] / 255.0 * (1.0 - b)) * 255.0).round();
                }
            }
            rgb[yp * wp + xp] = [c[0] as u8, c[1] as u8, c[2] as u8];
        }
    }
    rails(&mut rgb, wp, hp, ppp, &g);
    let pixels = rgb.into_iter().map(|[r, g, b]| Color32::from_rgb(r, g, b)).collect();
    ColorImage::new([wp, hp], pixels)
}

fn over(px: &mut [u8; 3], src: Color32) {
    let [r, g, b, a] = src.to_srgba_unmultiplied();
    let a = f32::from(a) / 255.0;
    for (k, s) in [r, g, b].into_iter().enumerate() {
        px[k] = (f32::from(s) * a + f32::from(px[k]) * (1.0 - a)).round() as u8;
    }
}

// PORT(choice): the rails of the approved mockup, styles.css `.rails` and app.js `rails()`: 1 px dashed lines (8 px
// dash, 6 px gap, from the window's top or left edge) at 16 and 40 px from each side and under the top bar (88) and
// above the footer (28 from the bottom) in `--rail`; the Play page's grid lines in `--grid`; a 13 px `+` at every
// crossing of the rails (`rgba(176,190,202,.62)`) and of the grid (`.40`), painted in the mockup's order (rails, rules,
// grid lines, the frame's crossings, the grid's). The console had no launcher.
fn rails(rgb: &mut [[u8; 3]], wp: usize, hp: usize, ppp: f32, g: &super::frame::Grid) {
    let px = |v: f32| (v * ppp).round() as i64;
    let one = ppp.round().max(1.0) as i64;
    let (dash, period) = (8.0 * ppp, 14.0 * ppp);
    let on = |d: i64| (d as f32 + 0.5).rem_euclid(period) < dash;
    let mut put = |x: i64, y: i64, c: Color32| {
        if x >= 0 && y >= 0 && (x as usize) < wp && (y as usize) < hp {
            over(&mut rgb[y as usize * wp + x as usize], c);
        }
    };
    let mut lines: Vec<(bool, f32, Color32)> = Vec::new();
    lines.extend(g.xs.iter().map(|x| (true, *x, style::RAIL)));
    lines.extend(g.ys.iter().map(|y| (false, *y, style::RAIL)));
    lines.extend(g.gx.iter().map(|x| (true, *x, style::GRID)));
    lines.extend(g.gy.iter().map(|y| (false, *y, style::GRID)));
    for (is_vertical, at, c) in lines {
        let along = if is_vertical { hp } else { wp } as i64;
        for d in (0..along).filter(|d| on(*d)) {
            for t in 0..one {
                match is_vertical {
                    true => put(px(at) + t, d, c),
                    false => put(d, px(at) + t, c),
                }
            }
        }
    }
    for (x, y, c) in g.crosses() {
        for vertical in [true, false] {
            for d in -6..=6 {
                for t in 0..one {
                    for s in 0..one {
                        match vertical {
                            true => put(px(x) + t, px(y + d as f32) + s, c),
                            false => put(px(x + d as f32) + s, px(y) + t, c),
                        }
                    }
                }
            }
        }
    }
}

#[derive(Default)]
pub struct Backdrop {
    textures: Vec<(Key, TextureHandle)>,
    making: Option<(Key, Receiver<ColorImage>)>,
}

impl Backdrop {
    pub fn key(frame: &Frame, play: bool) -> Key {
        let ppp = frame.ppp;
        let w = (frame.inner.width() * ppp).round().max(1.0) as u32;
        let h = (frame.inner.height() * ppp).round().max(1.0) as u32;
        Key { w, h, ppp_milli: (ppp * 1000.0).round() as u32, play }
    }

    pub fn ready(&self, key: Key) -> bool {
        self.textures.iter().any(|(k, _)| *k == key)
    }

    pub fn poll(&mut self, ctx: &Context, key: Key) {
        if let Some((k, rx)) = &self.making {
            match rx.try_recv() {
                Ok(image) => {
                    let texture =
                        ctx.load_texture(format!("background {}x{}", k.w, k.h), image, TextureOptions::NEAREST);
                    let k = *k;
                    self.textures.retain(|(old, _)| old.w == key.w && old.h == key.h && old.ppp_milli == key.ppp_milli);
                    self.textures.push((k, texture));
                    self.making = None;
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.making = None,
            }
        }
        let other = Key { play: !key.play, ..key };
        let Some(next) = [key, other].into_iter().find(|k| !self.ready(*k)) else { return };
        let (tx, rx) = std::sync::mpsc::channel();
        let wake = ctx.clone();
        let spawned = std::thread::Builder::new().name("launcher background".into()).spawn(move || {
            let _ = tx.send(compose(next));
            wake.request_repaint();
        });
        match spawned {
            Ok(_) => self.making = Some((next, rx)),
            Err(e) => ssx_core::eprintln!("launcher: the background's thread did not start: {e}"),
        }
    }

    pub fn draw(&self, painter: &Painter, frame: &Frame, key: Key) {
        record(painter.ctx(), frame, key.play);
        let rect = frame.inner;
        let found = self
            .textures
            .iter()
            .find(|(k, _)| *k == key)
            .or_else(|| self.textures.iter().find(|(k, _)| k.play == key.play));
        match found {
            Some((_, t)) => {
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                painter.image(t.id(), rect, uv, Color32::WHITE);
            }
            None => {
                painter.rect_filled(rect, 0.0, style::BG);
            }
        }
    }
}

fn record(ctx: &Context, frame: &Frame, play: bool) {
    use super::css::{Element, record as put};
    if !super::css::dumping(ctx) {
        return;
    }
    let (w, h) = (frame.w(), frame.h());
    put(ctx, Element::area("glow", frame.rect(0.0, 0.0, w, h)));
    let g = Frame::grid(w, h, play);
    if play {
        let iw = (w * ART_WIDTH).round();
        put(ctx, Element::area("art", frame.rect(w - iw, super::frame::PAGE_TOP, iw, g.base - super::frame::PAGE_TOP)));
    }
    put(ctx, Element::area("rails", frame.rect(0.0, 0.0, w, h)));
    for x in g.xs {
        put(ctx, Element::area("rails.i", frame.rect(x, 0.0, 1.0, h)));
    }
    for y in g.ys {
        put(ctx, Element::area("rails.b", frame.rect(0.0, y, w, 1.0)));
    }
    for x in &g.gx {
        put(ctx, Element::area("rails.ig", frame.rect(*x, 0.0, 1.0, h)));
    }
    for y in &g.gy {
        put(ctx, Element::area("rails.bg", frame.rect(0.0, *y, w, 1.0)));
    }
    for (x, y, colour) in g.crosses() {
        let name = if colour == style::CROSS { "rails.u" } else { "rails.ug" };
        put(ctx, Element::area(name, frame.rect(x - 6.0, y - 6.0, 13.0, 13.0)));
    }
}

pub fn warm_up() {
    let _ = std::thread::Builder::new().name("launcher art".into()).spawn(|| {
        let _ = art();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_art_decodes_with_its_mip_levels() {
        assert_eq!(art().map(Mips::size), Some((2000, 1125)));
        assert_eq!(art().map(|a| a.level_for(946.0 / 2000.0)), Some(1));
    }

    #[test]
    fn stops_interpolate_and_hold_their_ends() {
        assert_eq!(stop(0.0, &CORNER), 0.30);
        assert!((stop(0.17, &CORNER) - 0.215).abs() < 1e-6);
        assert_eq!(stop(0.9, &CORNER), 0.0);
        assert_eq!(stop(0.5, &[]), 0.0);
    }

    #[test]
    fn the_backdrop_matches_the_references_pixels() {
        let image = compose(Key { w: 1278, h: 798, ppp_milli: 1000, play: false });
        let at = |x: usize, y: usize| image.pixels[y * 1278 + x].to_array();
        assert_eq!(at(1000, 700)[..3], [7, 9, 11]);
        let rail = at(16, 2);
        assert!(rail[0] > 40 && rail[0] < 60, "{rail:?}");
    }
}
