use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{Color32, Context, CornerRadius, Galley, Id, Painter, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};

use super::line_break;
use super::style::{self, Face, Family};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Type {
    pub family: Family,
    pub weight: u16,
    pub size: f32,
    pub line: Option<f32>,
    pub spacing: f32,
    pub upper: bool,
    pub italic: bool,
    pub anywhere: bool,
}

impl Type {
    pub const fn sans(weight: u16, size: f32) -> Self {
        Self {
            family: Family::Sans,
            weight,
            size,
            line: None,
            spacing: 0.0,
            upper: false,
            italic: false,
            anywhere: false,
        }
    }

    pub const fn mono(weight: u16, size: f32) -> Self {
        Self {
            family: Family::Mono,
            weight,
            size,
            line: None,
            spacing: 0.0,
            upper: false,
            italic: false,
            anywhere: false,
        }
    }

    pub const fn line(self, px: f32) -> Self {
        Self { line: Some(px), ..self }
    }

    pub const fn spacing(self, px: f32) -> Self {
        Self { spacing: px, ..self }
    }

    pub const fn upper(self) -> Self {
        Self { upper: true, ..self }
    }

    pub const fn weight(self, weight: u16) -> Self {
        Self { weight, ..self }
    }

    pub const fn italic(self) -> Self {
        Self { italic: true, ..self }
    }

    pub const fn anywhere(self) -> Self {
        Self { anywhere: true, ..self }
    }

    pub fn px(&self) -> f32 {
        self.size.max(min_text())
    }

    fn grown(&self) -> f32 {
        if self.size > 0.0 { self.px() / self.size } else { 1.0 }
    }

    pub fn given_line(&self) -> Option<f32> {
        self.line.map(|line| line * self.grown())
    }

    pub fn tracking(&self) -> f32 {
        self.spacing * self.grown()
    }

    pub fn line_height(&self) -> f32 {
        self.given_line().unwrap_or_else(|| style::normal_line(self.px()))
    }

    pub fn css(&self) -> String {
        let line = self.given_line().map_or_else(|| "normal".to_owned(), |l| format!("{}px", num(l)));
        let style = if self.italic { "italic " } else { "" };
        format!("{style}{} {}px/{} {}", self.weight, num(self.px()), line, self.family.css())
    }
}

static MIN_TEXT: AtomicU32 = AtomicU32::new(0);

pub fn set_min_text(px: f32) {
    MIN_TEXT.store(px.max(0.0).to_bits(), Ordering::Relaxed);
}

fn min_text() -> f32 {
    f32::from_bits(MIN_TEXT.load(Ordering::Relaxed))
}

pub fn num(v: f32) -> String {
    let s = format!("{:.3}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".to_owned() } else { s.to_owned() }
}

struct Run {
    galley: Arc<Galley>,
    x: f32,
    baseline: f32,
}

pub struct Shaped {
    runs: Vec<Run>,
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
}

fn split(ctx: &Context, text: &str, ty: &Type) -> Vec<(Face, String)> {
    let chain = Face::chain(ty.family, ty.weight, ty.spacing != 0.0);
    let mut out: Vec<(Face, String)> = Vec::new();
    ctx.fonts_mut(|f| {
        for c in text.chars() {
            let face = chain
                .iter()
                .copied()
                .find(|face| *face == Face::Rest || f.fonts.font(&face.family()).characters().contains_key(&c))
                .unwrap_or(Face::Rest);
            match out.last_mut() {
                Some((last, run)) if *last == face => run.push(c),
                _ => out.push((face, c.to_string())),
            }
        }
    });
    out
}

fn format(face: Face, ty: &Type, color: Color32) -> TextFormat {
    TextFormat {
        font_id: eframe::egui::FontId::new(ty.px(), face.family()),
        extra_letter_spacing: ty.tracking(),
        italics: ty.italic,
        color,
        ..Default::default()
    }
}

fn shape_line(ctx: &Context, text: &str, ty: &Type, color: Color32) -> Shaped {
    let (mut ascent, mut descent) = Face::chain(ty.family, ty.weight, ty.spacing != 0.0)[0].metrics(ty.px());
    let mut runs = Vec::new();
    let mut x = 0.0;
    for (face, part) in split(ctx, text, ty) {
        let (a, d) = face.metrics(ty.px());
        (ascent, descent) = (ascent.max(a), descent.max(d));
        let mut job = LayoutJob::single_section(part, format(face, ty, color));
        job.wrap.max_width = f32::INFINITY;
        let galley = ctx.fonts_mut(|f| f.layout_job(job));
        let baseline = galley.rows.first().map_or(0.0, |r| r.pos.y + r.row.glyphs.first().map_or(0.0, |g| g.pos.y));
        let advance = galley.size().x + ty.tracking();
        runs.push(Run { galley, x, baseline });
        x += advance;
    }
    Shaped { runs, width: x, ascent, descent }
}

pub fn shape(ctx: &Context, text: &str, ty: &Type) -> Shaped {
    shape_line(ctx, &cased(text, ty), ty, Color32::WHITE)
}

fn cased(text: &str, ty: &Type) -> String {
    if ty.upper { text.to_uppercase() } else { text.to_owned() }
}

pub fn width(ctx: &Context, text: &str, ty: &Type) -> f32 {
    shape(ctx, text, ty).width
}

pub fn line_height(ctx: &Context, text: &str, ty: &Type) -> f32 {
    match ty.given_line() {
        Some(l) => l,
        None => {
            let s = shape(ctx, text, ty);
            s.ascent + s.descent
        }
    }
}

fn paint_line(painter: &Painter, left: f32, top: f32, line: &Shaped, ty: &Type, color: Color32) {
    let baseline = line_baseline(painter.ctx().pixels_per_point(), top, line, ty);
    for run in &line.runs {
        painter.galley(pos2(left + run.x, baseline - run.baseline), run.galley.clone(), color);
    }
}

fn line_baseline(ppp: f32, top: f32, line: &Shaped, ty: &Type) -> f32 {
    let baseline = match ty.given_line() {
        None => top + line.ascent,
        Some(l) => {
            let (a, d) = Face::chain(ty.family, ty.weight, ty.spacing != 0.0)[0].metrics(ty.px());
            top + (l - (a + d)) / 2.0 + a
        }
    };
    (baseline * ppp).round() / ppp
}

pub fn baseline(ctx: &Context, top: f32, text: &str, ty: &Type) -> f32 {
    line_baseline(ctx.pixels_per_point(), top, &shape(ctx, text, ty), ty)
}

pub fn text(painter: &Painter, name: &str, at: Pos2, text: &str, ty: &Type, color: Color32) -> Rect {
    let rect = draw_text(painter, at, text, ty, color);
    record(painter.ctx(), Element::text(name, rect, text, ty, color));
    rect
}

pub fn text_block(painter: &Painter, name: &str, at: Pos2, width: f32, text: &str, ty: &Type, color: Color32) -> Rect {
    let rect = draw_text(painter, at, text, ty, color);
    let block = Rect::from_min_size(at, vec2(width, rect.height()));
    record(painter.ctx(), Element::text(name, block, text, ty, color));
    rect
}

pub fn draw_text(painter: &Painter, at: Pos2, text: &str, ty: &Type, color: Color32) -> Rect {
    let ctx = painter.ctx();
    let line = shape_line(ctx, &cased(text, ty), ty, color);
    paint_line(painter, at.x, at.y, &line, ty, color);
    let h = ty.given_line().unwrap_or(line.ascent + line.descent);
    Rect::from_min_size(at, vec2(line.width, h))
}

pub fn draw_lines(painter: &Painter, at: Pos2, rows: &[String], ty: &Type, color: Color32) {
    let ctx = painter.ctx().clone();
    let plain = Type { upper: false, ..*ty };
    let mut top = at.y;
    for row in rows {
        let line = shape_line(&ctx, row, &plain, color);
        paint_line(painter, at.x, top, &line, ty, color);
        top += ty.given_line().unwrap_or(line.ascent + line.descent);
    }
}

pub fn draw_ellipsed(painter: &Painter, at: Pos2, width: f32, text: &str, ty: &Type, color: Color32) -> Rect {
    let ctx = painter.ctx().clone();
    let shown = cased(text, ty);
    let fits = shape(&ctx, &shown, &Type { upper: false, ..*ty }).width <= width;
    let line = if fits { shown } else { ellipsed(&ctx, &shown, ty, width) };
    draw_text(painter, at, &line, &Type { upper: false, ..*ty }, color)
}

pub fn lines(ctx: &Context, text: &str, ty: &Type, width: f32) -> Vec<String> {
    let shown = line_break::collapse_str(&cased(text, ty));
    let plain = Type { upper: false, ..*ty };
    line_break::fill(&shown, width, ty.anywhere, |r| shape_line(ctx, &shown[r], &plain, Color32::WHITE).width)
        .into_iter()
        .map(|r| shown[r].to_owned())
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    pub at: Pos2,
    pub width: f32,
    pub max_lines: Option<usize>,
}

pub fn paragraph(painter: &Painter, name: &str, block: Block, text: &str, ty: &Type, color: Color32) -> Rect {
    let Block { at, width, max_lines } = block;
    let ctx = painter.ctx().clone();
    let mut rows = lines(&ctx, text, ty, width);
    if let Some(max) = max_lines.filter(|m| rows.len() > *m && *m > 0) {
        rows.truncate(max);
        if let Some(last) = rows.last_mut() {
            *last = ellipsed(&ctx, last, ty, width);
        }
    }
    let plain = Type { upper: false, ..*ty };
    let mut top = at.y;
    for row in &rows {
        let line = shape_line(&ctx, row, &plain, color);
        paint_line(painter, at.x, top, &line, ty, color);
        top += ty.given_line().unwrap_or(line.ascent + line.descent);
    }
    if rows.is_empty() {
        top += ty.line_height();
    }
    let rect = Rect::from_min_max(at, pos2(at.x + width, top));
    record(&ctx, Element::text(name, rect, text, ty, color));
    rect
}

pub fn paragraph_height(ctx: &Context, text: &str, ty: &Type, width: f32, max_lines: Option<usize>) -> f32 {
    let mut rows = lines(ctx, text, ty, width);
    if let Some(max) = max_lines.filter(|m| rows.len() > *m && *m > 0) {
        rows.truncate(max);
    }
    let plain = Type { upper: false, ..*ty };
    match rows.is_empty() {
        true => ty.line_height(),
        false => rows.iter().map(|r| ty.given_line().unwrap_or_else(|| line_height(ctx, r, &plain))).sum(),
    }
}

fn ellipsed(ctx: &Context, line: &str, ty: &Type, width: f32) -> String {
    let plain = Type { upper: false, ..*ty };
    let mut chars: Vec<char> = line.chars().collect();
    loop {
        let candidate: String = chars.iter().collect::<String>().trim_end().to_owned() + "…";
        if chars.is_empty() || shape(ctx, &candidate, &plain).width <= width {
            return candidate;
        }
        chars.pop();
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Piece<'a> {
    pub text: &'a str,
    pub ty: Type,
    pub color: Color32,
    pub path: Option<&'a str>,
}

pub fn rich(
    painter: &Painter,
    block: Block,
    pieces: &[Piece<'_>],
    strut: &Type,
    line: f32,
) -> (Rect, Vec<Option<Rect>>) {
    let ctx = painter.ctx().clone();
    let (rect, spans) = rich_spans(painter, block, pieces, strut, line);
    let mut boxes: Vec<Option<Rect>> = vec![None; pieces.len()];
    for (i, r) in spans {
        if boxes[i].is_none() {
            boxes[i] = Some(r);
        }
    }
    for (piece, rect) in pieces.iter().zip(&boxes) {
        if let (Some(path), Some(rect)) = (piece.path, rect) {
            record(&ctx, Element::text(path, *rect, piece.text, &Type { line: Some(line), ..piece.ty }, piece.color));
        }
    }
    (rect, boxes)
}

pub fn rich_spans(
    painter: &Painter,
    block: Block,
    pieces: &[Piece<'_>],
    strut: &Type,
    line: f32,
) -> (Rect, Vec<(usize, Rect)>) {
    let ctx = painter.ctx().clone();
    let para = RichText::new(&ctx, pieces, block.width);
    let (a, d) = Face::chain(strut.family, strut.weight, strut.spacing != 0.0)[0].metrics(strut.px());
    let ppp = ctx.pixels_per_point();
    let mut spans: Vec<(usize, Rect)> = Vec::new();
    let mut top = block.at.y;
    for row in para.rows.iter().take(block.max_lines.unwrap_or(usize::MAX)) {
        let baseline = ((top + (line - (a + d)) / 2.0 + a) * ppp).round() / ppp;
        let mut x = block.at.x;
        for (i, text) in para.groups(row.clone()) {
            let Some(piece) = pieces.get(i) else { continue };
            let plain = Type { upper: false, ..piece.ty };
            let shaped = shape_line(&ctx, text, &plain, piece.color);
            for run in &shaped.runs {
                painter.galley(pos2(x + run.x, baseline - run.baseline), run.galley.clone(), piece.color);
            }
            let (pa, pd) =
                Face::chain(piece.ty.family, piece.ty.weight, piece.ty.spacing != 0.0)[0].metrics(piece.ty.px());
            let visible = shape(&ctx, text.trim_end(), &plain).width;
            if !text.trim().is_empty() {
                spans.push((i, Rect::from_min_size(pos2(x, baseline - pa), vec2(visible, pa + pd))));
            }
            x += shaped.width;
        }
        top += line;
    }
    let rect = Rect::from_min_max(block.at, pos2(block.at.x + block.width, top));
    (rect, spans)
}

struct RichText {
    text: String,
    owner: Vec<usize>,
    rows: Vec<std::ops::Range<usize>>,
}

impl RichText {
    fn new(ctx: &Context, pieces: &[Piece<'_>], width: f32) -> Self {
        let chars = line_break::collapse(
            pieces
                .iter()
                .enumerate()
                .flat_map(|(i, p)| cased(p.text, &p.ty).chars().map(move |c| (c, i)).collect::<Vec<_>>()),
        );
        let mut text = String::new();
        let mut owner = Vec::new();
        for (c, i) in chars {
            text.push(c);
            owner.extend(std::iter::repeat_n(i, c.len_utf8()));
        }
        let mut para = Self { text, owner, rows: Vec::new() };
        let anywhere = pieces.iter().any(|p| p.ty.anywhere);
        let rows = line_break::fill(&para.text, width, anywhere, |r| para.width(ctx, pieces, r));
        para.rows = rows;
        para
    }

    fn groups(&self, range: std::ops::Range<usize>) -> Vec<(usize, &str)> {
        let mut out: Vec<(usize, &str)> = Vec::new();
        let mut start = range.start;
        for (b, _) in self.text[range.clone()].char_indices().map(|(b, c)| (b + range.start, c)) {
            if b > start && self.owner[b] != self.owner[start] {
                out.push((self.owner[start], &self.text[start..b]));
                start = b;
            }
        }
        if start < range.end {
            out.push((self.owner[start], &self.text[start..range.end]));
        }
        out
    }

    fn width(&self, ctx: &Context, pieces: &[Piece<'_>], range: std::ops::Range<usize>) -> f32 {
        self.groups(range)
            .into_iter()
            .filter_map(|(i, text)| {
                pieces.get(i).map(|p| shape_line(ctx, text, &Type { upper: false, ..p.ty }, p.color).width)
            })
            .sum()
    }
}

// PORT(choice): Geist's own underline from its post table (underlinePosition −100, underlineThickness 50 per 1000
// em): 1.3 px under the baseline at 13 px, rounded to a physical pixel, at least one physical pixel thick. The mockup's
// references show no hover, so it is not compared. The console had no launcher.
pub fn underline(painter: &Painter, piece: Rect, strut: &Type, line: f32, color: Color32) {
    let ppp = painter.ctx().pixels_per_point();
    let (a, d) = Face::chain(strut.family, strut.weight, strut.spacing != 0.0)[0].metrics(strut.px());
    let baseline = ((piece.min.y + (line - (a + d)) / 2.0 + a) * ppp).round() / ppp;
    let top = baseline + (strut.px() * 0.1 * ppp).round() / ppp;
    let thick = (strut.px() * 0.05 * ppp).round().max(1.0) / ppp;
    painter.rect_filled(Rect::from_x_y_ranges(piece.x_range(), top..=top + thick), 0.0, color);
}

pub fn rich_height(ctx: &Context, pieces: &[Piece<'_>], width: f32, line: f32) -> f32 {
    RichText::new(ctx, pieces, width).rows.len() as f32 * line
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub fill: Color32,
    pub border: Option<(f32, Color32)>,
    pub radius: f32,
}

impl Look {
    pub const fn fill(fill: Color32) -> Self {
        Self { fill, border: None, radius: 0.0 }
    }

    pub const fn border(self, width: f32, color: Color32) -> Self {
        Self { border: Some((width, color)), ..self }
    }

    pub const fn radius(self, radius: f32) -> Self {
        Self { radius, ..self }
    }
}

pub fn boxed(painter: &Painter, name: &str, rect: Rect, look: Look) {
    fill_box(painter, rect, look);
    record(painter.ctx(), Element::boxed(name, rect, &look));
}

pub fn fill_box(painter: &Painter, rect: Rect, look: Look) {
    let rect = snapped(painter.ctx(), rect);
    let radius = CornerRadius::from(look.radius);
    painter.rect_filled(rect, radius, look.fill);
    if let Some((w, c)) = look.border {
        painter.rect_stroke(rect, radius, Stroke::new(w, c), StrokeKind::Inside);
    }
}

pub fn snapped(ctx: &Context, rect: Rect) -> Rect {
    let ppp = ctx.pixels_per_point();
    let snap = |v: f32| (v * ppp).round() / ppp;
    Rect::from_min_max(pos2(snap(rect.min.x), snap(rect.min.y)), pos2(snap(rect.max.x), snap(rect.max.y)))
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Element {
    pub path: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spacing: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transform: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius: Option<String>,
}

pub fn css_color(c: Color32) -> String {
    if let Some((_, [r, g, b], alpha)) = style::TRANSLUCENT.iter().find(|(token, ..)| *token == c) {
        return format!("rgba({r}, {g}, {b}, {})", num(*alpha));
    }
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    if a == 255 {
        return format!("rgb({r}, {g}, {b})");
    }
    let alpha = (1..=4)
        .map(|digits| {
            let scale = 10f32.powi(digits);
            (f32::from(a) / 255.0 * scale).round() / scale
        })
        .find(|v| (v * 255.0).round() as u8 == a)
        .unwrap_or(f32::from(a) / 255.0);
    format!("rgba({r}, {g}, {b}, {})", num(alpha))
}

impl Element {
    pub fn area(path: &str, rect: Rect) -> Self {
        Self {
            path: path.to_owned(),
            x: rect.min.x,
            y: rect.min.y,
            w: rect.width(),
            h: rect.height(),
            ..Default::default()
        }
    }

    pub fn text(path: &str, rect: Rect, text: &str, ty: &Type, color: Color32) -> Self {
        Self {
            text: Some(text.to_owned()),
            font: Some(ty.css()),
            color: Some(css_color(color)),
            spacing: Some(if ty.spacing == 0.0 { "normal".to_owned() } else { format!("{}px", num(ty.tracking())) }),
            transform: Some(if ty.upper { "uppercase" } else { "none" }.to_owned()),
            ..Self::area(path, rect)
        }
    }

    fn boxed(path: &str, rect: Rect, look: &Look) -> Self {
        Self {
            bg: (look.fill.a() > 0).then(|| css_color(look.fill)),
            border: look.border.map(|(w, c)| format!("{}px solid {}", num(w), css_color(c))),
            radius: (look.radius > 0.0).then(|| format!("{}px", num(look.radius))),
            ..Self::area(path, rect)
        }
    }

    pub fn with_look(self, look: &Look) -> Self {
        let rect = Rect::from_min_size(pos2(self.x, self.y), vec2(self.w, self.h));
        let b = Self::boxed(&self.path, rect, look);
        Self { bg: b.bg, border: b.border, radius: b.radius, ..self }
    }
}

#[derive(Clone, Default)]
struct Dump {
    on: bool,
    elements: Vec<Element>,
}

fn dump_id() -> Id {
    Id::new("launcher2 layout dump")
}

pub fn start_dump(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(dump_id(), Dump { on: true, elements: Vec::new() }));
}

pub fn begin_frame(ctx: &Context) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Dump>(dump_id()).elements.clear());
}

pub fn dumping(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<Dump>(dump_id()).is_some_and(|d| d.on))
}

pub fn record(ctx: &Context, e: Element) {
    ctx.data_mut(|d| {
        let dump = d.get_temp_mut_or_default::<Dump>(dump_id());
        if dump.on {
            dump.elements.push(e);
        }
    });
}

pub fn dumped(ctx: &Context, origin: Pos2) -> Vec<Element> {
    let elements = ctx.data(|d| d.get_temp::<Dump>(dump_id()).map(|d| d.elements).unwrap_or_default());
    elements.into_iter().map(|e| Element { x: e.x - origin.x, y: e.y - origin.y, ..e }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_read_as_chromes() {
        assert_eq!(css_color(style::FG_2), "rgb(180, 190, 199)");
        assert_eq!(css_color(style::CARD), "rgba(16, 21, 26, 0.92)");
        assert_eq!(css_color(style::LINE_2), "rgba(255, 255, 255, 0.14)");
    }

    #[test]
    fn widths_are_the_references() {
        let ctx = Context::default();
        crate::ui::theme::install(&ctx);
        ctx.run_ui(eframe::egui::RawInput::default(), |_| {}).drop_without_applying_deltas();
        for (text, ty, want) in [
            ("v0.4.4", Type::mono(400, 13.0), 46.8),
            ("Release", Type::sans(700, 14.0), 55.1),
            ("PLAY", Type::sans(600, 17.0).spacing(1.02), 46.1),
            ("Patch notes", Type::mono(500, 11.0).spacing(0.99).upper(), 83.5),
            ("Settings", Type::sans(500, 14.0).spacing(0.28), 57.7),
            ("Content", Type::sans(500, 14.0).spacing(0.28), 54.6),
            ("Project Avalanche", Type::sans(400, 48.0).spacing(-0.48), 386.1),
            ("Rider_01", Type::sans(400, 14.0), 125.3 - 2.0 - 16.0 - 24.0 - 20.0 - 7.0),
        ] {
            let got = width(&ctx, text, &ty);
            assert!((got - want).abs() < 0.15, "{text}: {got} for {want}");
        }
    }

    #[test]
    fn a_type_names_its_font_as_the_reference_does() {
        assert_eq!(Type::sans(500, 14.0).css(), "500 14px/normal Geist");
        assert_eq!(Type::mono(400, 12.0).css(), "400 12px/normal Geist Mono");
        assert_eq!(Type::sans(400, 48.0).line(52.8).css(), "400 48px/52.8px Geist");
        assert_eq!(Type::sans(400, 13.0).line(19.5).css(), "400 13px/19.5px Geist");
    }
}
