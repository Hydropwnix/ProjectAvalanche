use super::model::{Kind, Row};

// PORT(choice): the colour editor keeps the 8 colours picked last (the player's, in `settings.json`), moves the wheel's
// cursor and the brightness in steps of 1/20, and lays swatches 8 to a row; the console has no colour picker.
pub const RECENT: usize = 8;
const STEP: f32 = 0.05;
pub const SWATCHES_PER_ROW: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    Wheel,
    Bright,
    Swatches,
    Recent,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Editor {
    pub cursor: (f32, f32),
    pub v: f32,
    pub part: Part,
    pub swatch: usize,
    pub recent: usize,
    pub parts: Vec<Part>,
}

pub fn hsv_rgb(h: f32, s: f32, v: f32) -> u32 {
    let (h, s, v) = (h.rem_euclid(360.0) / 60.0, s.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let byte = |f: f32| ((f + m) * 255.0).round().clamp(0.0, 255.0) as u32;
    byte(r) << 16 | byte(g) << 8 | byte(b)
}

pub fn rgb_hsv(rgb: u32) -> (f32, f32, f32) {
    let [r, g, b] = [(rgb >> 16) & 255, (rgb >> 8) & 255, rgb & 255].map(|c| c as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d <= f32::EPSILON {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, if max <= f32::EPSILON { 0.0 } else { d / max }, max)
}

pub fn wheel_rgb(x: f32, y: f32) -> u32 {
    let s = (x * x + y * y).sqrt().min(1.0);
    hsv_rgb(y.atan2(x).to_degrees(), s, 1.0)
}

impl Editor {
    pub fn of(row: &Row, recent: &[u32]) -> Option<Editor> {
        let Kind::Colour { value, swatches, wheel } = &row.kind else { return None };
        let (h, s, v) = rgb_hsv(*value);
        let mut parts = Vec::new();
        if *wheel {
            parts.extend([Part::Wheel, Part::Bright]);
        }
        if !swatches.is_empty() {
            parts.push(Part::Swatches);
        }
        if !recent.is_empty() {
            parts.push(Part::Recent);
        }
        let swatch = swatches.iter().position(|&c| c == *value).unwrap_or(0);
        let r = h.to_radians();
        let part = parts.first().copied().unwrap_or_default();
        Some(Editor { cursor: (s * r.cos(), s * r.sin()), v, part, swatch, recent: 0, parts })
    }

    pub fn rgb(&self) -> u32 {
        let (x, y) = self.cursor;
        let (h, s, _) = rgb_hsv(wheel_rgb(x, y));
        hsv_rgb(h, s, self.v)
    }

    pub fn take(&mut self, rgb: u32) {
        let (h, s, v) = rgb_hsv(rgb);
        let r = h.to_radians();
        (self.cursor, self.v) = ((s * r.cos(), s * r.sin()), v);
    }

    pub fn nudge(&mut self, dx: i64, dy: i64, swatches: &[u32], recent: &[u32]) {
        match self.part {
            Part::Wheel => {
                let (x, y) = (self.cursor.0 + dx as f32 * STEP, self.cursor.1 + dy as f32 * STEP);
                let d = (x * x + y * y).sqrt();
                self.cursor = if d > 1.0 { (x / d, y / d) } else { (x, y) };
            }
            Part::Bright => self.brighter((dy + dx) as f32),
            Part::Swatches | Part::Recent => {
                let list = if self.part == Part::Swatches { swatches } else { recent };
                let at = if self.part == Part::Swatches { self.swatch } else { self.recent };
                let d = dx - dy * SWATCHES_PER_ROW as i64;
                let next = (at as i64 + d).clamp(0, list.len() as i64 - 1).max(0) as usize;
                if let Some(&c) = list.get(next) {
                    if self.part == Part::Swatches {
                        self.swatch = next
                    } else {
                        self.recent = next
                    }
                    self.take(c);
                }
            }
        }
    }

    pub fn brighter(&mut self, steps: f32) {
        self.v = (self.v + steps * STEP).clamp(0.0, 1.0);
    }

    pub fn next_part(&mut self, d: i64) {
        let n = self.parts.len();
        if n < 2 {
            return;
        }
        let at = self.parts.iter().position(|p| *p == self.part).unwrap_or(0);
        self.part = self.parts[if d > 0 { (at + 1) % n } else { (at + n - 1) % n }];
    }
}

pub fn remember(recent: &mut Vec<u32>, rgb: u32) {
    recent.retain(|&c| c != rgb);
    recent.insert(0, rgb & 0xFF_FFFF);
    recent.truncate(RECENT);
}
