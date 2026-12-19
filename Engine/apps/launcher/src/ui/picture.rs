use std::collections::HashMap;

use eframe::egui::{Color32, ColorImage, Mesh, Painter, Pos2, Rect, Shape, TextureHandle, TextureOptions, pos2, vec2};

pub struct Mips {
    levels: Vec<(u32, u32, Vec<u8>)>,
}

impl Mips {
    pub fn new(w: u32, h: u32, mut rgba: Vec<u8>) -> Self {
        for px in rgba.as_chunks_mut::<4>().0 {
            let a = u32::from(px[3]);
            for v in &mut px[..3] {
                *v = ((u32::from(*v) * a + 127) / 255) as u8;
            }
        }
        let mut levels = vec![(w, h, rgba)];
        while let Some((w, h, px)) = levels.last().filter(|(w, h, _)| *w >= 2 && *h >= 2 && levels.len() < 6) {
            let (w, nw, nh) = (*w as usize, (*w / 2) as usize, (*h / 2) as usize);
            let mut out = vec![0u8; nw * nh * 4];
            for y in 0..nh {
                for x in 0..nw {
                    for k in 0..4 {
                        let at = |xx: usize, yy: usize| u32::from(px[(yy * w + xx) * 4 + k]);
                        let sum =
                            at(2 * x, 2 * y) + at(2 * x + 1, 2 * y) + at(2 * x, 2 * y + 1) + at(2 * x + 1, 2 * y + 1);
                        out[(y * nw + x) * 4 + k] = (sum / 4) as u8;
                    }
                }
            }
            levels.push((nw as u32, nh as u32, out));
        }
        Self { levels }
    }

    pub fn size(&self) -> (u32, u32) {
        self.levels.first().map_or((0, 0), |(w, h, _)| (*w, *h))
    }

    pub fn level_for(&self, scale: f32) -> usize {
        let lod = (1.0 / scale.max(1e-6)).log2().round().max(0.0) as usize;
        lod.min(self.levels.len().saturating_sub(1))
    }

    pub fn sample(&self, level: usize, u: f32, v: f32) -> [f32; 4] {
        let Some((w, h, px)) = self.levels.get(level) else { return [0.0; 4] };
        let f = (1u32 << level) as f32;
        let (fu, fv) = (u / f - 0.5, v / f - 0.5);
        let (x0, y0) = (fu.floor(), fv.floor());
        let (ax, ay) = (fu - x0, fv - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let at = |x: i64, y: i64, k: usize| {
            let (x, y) = (x.clamp(0, i64::from(*w) - 1) as usize, y.clamp(0, i64::from(*h) - 1) as usize);
            f32::from(px[(y * *w as usize + x) * 4 + k])
        };
        let mut out = [0.0; 4];
        for (k, o) in out.iter_mut().enumerate() {
            let top = at(x0, y0, k) * (1.0 - ax) + at(x0 + 1, y0, k) * ax;
            let bottom = at(x0, y0 + 1, k) * (1.0 - ax) + at(x0 + 1, y0 + 1, k) * ax;
            *o = top * (1.0 - ay) + bottom * ay;
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cover {
    pub x: f32,
    pub y: f32,
}

fn coverage(rect: Rect, r: [f32; 4], x: f32, y: f32) -> f32 {
    let edge = |d: f32| (d + 0.5).clamp(0.0, 1.0);
    let mut c = edge(x - rect.min.x).min(edge(rect.max.x - x)).min(edge(y - rect.min.y)).min(edge(rect.max.y - y));
    let corners = [
        (r[0], rect.min.x + r[0], rect.min.y + r[0], x < rect.min.x + r[0] && y < rect.min.y + r[0]),
        (r[1], rect.max.x - r[1], rect.min.y + r[1], x > rect.max.x - r[1] && y < rect.min.y + r[1]),
        (r[2], rect.max.x - r[2], rect.max.y - r[2], x > rect.max.x - r[2] && y > rect.max.y - r[2]),
        (r[3], rect.min.x + r[3], rect.max.y - r[3], x < rect.min.x + r[3] && y > rect.max.y - r[3]),
    ];
    for (radius, cx, cy, inside) in corners {
        if radius > 0.0 && inside {
            let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
            c = c.min(edge(radius - d));
        }
    }
    c
}

pub fn compose(mips: &Mips, rect: Rect, cover: Cover, radii: [f32; 4]) -> (Pos2, ColorImage) {
    let (iw, ih) = mips.size();
    let (iw, ih) = (iw.max(1) as f32, ih.max(1) as f32);
    let scale = (rect.width() / iw).max(rect.height() / ih);
    let (dw, dh) = (iw * scale, ih * scale);
    let (ox, oy) = (rect.min.x + (rect.width() - dw) * cover.x, rect.min.y + (rect.height() - dh) * cover.y);
    let level = mips.level_for(scale);
    let (x0, y0) = (rect.min.x.floor(), rect.min.y.floor());
    let (w, h) = ((rect.max.x.ceil() - x0).max(1.0) as usize, (rect.max.y.ceil() - y0).max(1.0) as usize);
    let mut pixels = Vec::with_capacity(w * h);
    for py in 0..h {
        for px in 0..w {
            let (x, y) = (x0 + px as f32 + 0.5, y0 + py as f32 + 0.5);
            let c = coverage(rect, radii, x, y);
            if c <= 0.0 {
                pixels.push(Color32::TRANSPARENT);
                continue;
            }
            let s = mips.sample(level, (x - ox) / scale, (y - oy) / scale);
            let [r, g, b, a] = s.map(|v| (v * c).round().clamp(0.0, 255.0) as u8);
            pixels.push(Color32::from_rgba_premultiplied(r, g, b, a));
        }
    }
    (pos2(x0, y0), ColorImage::new([w, h], pixels))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub id: u64,
    pub rect: Rect,
    pub cover: Cover,
    pub radii: [f32; 4],
}

#[derive(Default)]
pub struct Pictures {
    made: HashMap<(u64, [i32; 4], [i32; 4]), TextureHandle>,
}

impl Pictures {
    pub fn draw(&mut self, painter: &Painter, mips: &Mips, placed: Placed) {
        let Placed { id, rect, cover, radii } = placed;
        let ctx = painter.ctx();
        let ppp = ctx.pixels_per_point();
        let phys =
            Rect::from_min_max(pos2(rect.min.x * ppp, rect.min.y * ppp), pos2(rect.max.x * ppp, rect.max.y * ppp));
        let q = |v: f32| (v * 64.0).round() as i32;
        let key = (id, [q(phys.min.x), q(phys.min.y), q(phys.max.x), q(phys.max.y)], radii.map(|r| q(r * ppp)));
        let texture = self.made.entry(key).or_insert_with(|| {
            let (_, image) = compose(mips, phys, cover, radii.map(|r| r * ppp));
            ctx.load_texture(format!("picture {id}"), image, TextureOptions::NEAREST)
        });
        let [w, h] = texture.size();
        let at = pos2(phys.min.x.floor() / ppp, phys.min.y.floor() / ppp);
        let mut mesh = Mesh::with_texture(texture.id());
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        mesh.add_rect_with_uv(Rect::from_min_size(at, vec2(w as f32, h as f32) / ppp), uv, Color32::WHITE);
        painter.add(Shape::mesh(mesh));
    }

    pub fn clear(&mut self) {
        self.made.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_truncated_box_averages() {
        let m = Mips::new(2, 2, vec![0, 0, 0, 255, 1, 1, 1, 255, 1, 1, 1, 255, 1, 1, 1, 255]);
        assert_eq!(m.levels[1].2, vec![0, 0, 0, 255]);
        assert_eq!(m.level_for(0.5225), 1);
        assert_eq!(m.level_for(1.5), 0);
    }

    #[test]
    fn rounded_corners_cover_their_inside_only() {
        let r = Rect::from_min_size(pos2(0.0, 0.0), vec2(20.0, 20.0));
        assert_eq!(coverage(r, [6.0; 4], 10.0, 10.0), 1.0);
        assert_eq!(coverage(r, [6.0; 4], 0.5, 0.5), 0.0);
        assert_eq!(coverage(r, [0.0; 4], 0.5, 0.5), 1.0);
        assert!(coverage(r, [0.0; 4], 20.3, 5.0) > 0.0);
    }
}
