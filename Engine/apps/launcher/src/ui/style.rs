use std::sync::{Arc, OnceLock};

use eframe::egui::epaint::text::{FontTweak, VariationCoords};
use eframe::egui::{Color32, FontData, FontDefinitions, FontFamily};

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied_const(r, g, b, (a * 255.0 + 0.5) as u8)
}

// PORT(choice): the colours of the approved mockup, styles.css `:root` (the website's tokens): --bg #07090b, --bg-2 #0b0f13, --surface #10151a, --surface-2 #161d23, --surface-3 #1c252c,
// --line rgba(255,255,255,.08), --line-2 rgba(255,255,255,.14), --rail rgba(150,165,178,.30), --grid
// rgba(150,165,178,.19), --fg #eef4f7, --fg-strong #fff, --fg-2 #b4bec7, --fg-3 #7c8893, --cyan #5cd2f2, --cyan-ink
// #07090b, --cyan-soft rgba(92,210,242,.12), --gold #f2c14e, --gold-soft rgba(242,193,78,.1); each defined here with
// the first page that draws it (--bg-2 and --cyan-soft: the Settings rows, the redesign's M2). The console had no
// launcher.
pub const BG: Color32 = rgb(0x07, 0x09, 0x0b);
pub const BG_2: Color32 = rgb(0x0b, 0x0f, 0x13);
pub const SURFACE: Color32 = rgb(0x10, 0x15, 0x1a);
pub const SURFACE_2: Color32 = rgb(0x16, 0x1d, 0x23);
pub const SURFACE_3: Color32 = rgb(0x1c, 0x25, 0x2c);
pub const LINE: Color32 = rgba(255, 255, 255, 0.08);
pub const LINE_2: Color32 = rgba(255, 255, 255, 0.14);
pub const RAIL: Color32 = rgba(150, 165, 178, 0.30);
pub const GRID: Color32 = rgba(150, 165, 178, 0.19);
pub const FG: Color32 = rgb(0xee, 0xf4, 0xf7);
pub const FG_STRONG: Color32 = rgb(0xff, 0xff, 0xff);
pub const FG_2: Color32 = rgb(0xb4, 0xbe, 0xc7);
pub const FG_3: Color32 = rgb(0x7c, 0x88, 0x93);
pub const CYAN: Color32 = rgb(0x5c, 0xd2, 0xf2);
pub const CYAN_INK: Color32 = rgb(0x07, 0x09, 0x0b);
pub const CYAN_SOFT: Color32 = rgba(92, 210, 242, 0.12);
pub const GOLD: Color32 = rgb(0xf2, 0xc1, 0x4e);
pub const GOLD_SOFT: Color32 = rgba(242, 193, 78, 0.1);

// PORT(choice): the colours the mockup's rules use besides the tokens, styles.css: the window's border #3a4148
// (`.win`); the crossings `rgba(176,190,202,.62)` and the grid's `.40` (`.rails u`); the title bar's hovered button
// `rgba(255,255,255,.07)` and close's #c42b1c (`.caps span:hover`); the cards' `rgba(16,21,26,.92)` and the recent
// items' `.88` (`.card`, `.item`, `.channel`, `.gear`, `.step`); a hovered card's border `rgba(92,210,242,.45)` and an
// item's `.40`; a Play button with progress:
// border `rgba(92,210,242,.5)`, fill `.32` (`.play.progress`); the notice's border `rgba(242,193,78,.35)`; a test
// channel's border `rgba(242,193,78,.5)` (`.channel.test`). The console had no launcher.
pub const WINDOW_BORDER: Color32 = rgb(0x3a, 0x41, 0x48);
pub const CROSS: Color32 = rgba(176, 190, 202, 0.62);
pub const CROSS_GRID: Color32 = rgba(176, 190, 202, 0.40);
pub const CAP_HOVER: Color32 = rgba(255, 255, 255, 0.07);
pub const CLOSE_HOVER: Color32 = rgb(0xc4, 0x2b, 0x1c);
pub const CARD: Color32 = rgba(16, 21, 26, 0.92);
pub const ITEM: Color32 = rgba(16, 21, 26, 0.88);
pub const CARD_HOVER_LINE: Color32 = rgba(92, 210, 242, 0.45);
pub const ITEM_HOVER_LINE: Color32 = rgba(92, 210, 242, 0.40);
pub const PROGRESS_LINE: Color32 = rgba(92, 210, 242, 0.5);
pub const PROGRESS_FILL: Color32 = rgba(92, 210, 242, 0.32);
pub const NOTICE_LINE: Color32 = rgba(242, 193, 78, 0.35);
pub const TEST_CHANNEL_LINE: Color32 = rgba(242, 193, 78, 0.5);
// PORT(choice): the Settings page's colours besides the tokens, styles.css: a row found by the search
// `rgba(92,210,242,.10)` (`@keyframes flash`); the scrollbar's thumb `rgba(180,190,199,.22)`, `.40` under the
// pointer (`::-webkit-scrollbar-thumb`). The console had no launcher.
pub const FLASH: Color32 = rgba(92, 210, 242, 0.10);
pub const THUMB: Color32 = rgba(180, 190, 199, 0.22);
pub const THUMB_HOVER: Color32 = rgba(180, 190, 199, 0.40);
// PORT(choice): every control answers the pointer (the players' report of build 7: "Theres no Hover State for any
// Button and Dropdown and Slider and Switch and Checkbox"; styles.css has `:hover` for .btn, .link, .tab, .nav, .row,
// .opt, .card and a few more, none for .play, .gear, .switch, .select, .slider or `.seg span`), in the design's own
// colours: what is --cyan at rest (the Play button, a switch that is on, a slider's fill) turns the mockup's
// `.btn.primary:hover` #7bdcf5; a boxed control whose mockup hover is only --surface-2 (`.btn`, the gear, a dropdown)
// also gets the website's `.mods-sort:hover` border --fg-3 (its dropdown), so it shows at a glance; a switch that is
// off gets the website's `.mods-option:hover input:not(:checked)` border --fg-2; a segment not chosen
// `.stepper button:hover` (--surface-2, --fg); a slider's knob the hovered card's ring rgba(92,210,242,.45) in place
// of its --bg one. Each over --t with --ease (none with Reduce motion); the keys' focus looks like the pointer. The
// console had no launcher.
pub const CYAN_HOVER: Color32 = rgb(0x7b, 0xdc, 0xf5);
pub const HOVER_LINE: Color32 = FG_3;
pub const OFF_HOVER_LINE: Color32 = FG_2;

pub const TRANSLUCENT: [(Color32, [u8; 3], f32); 20] = [
    (LINE, [255, 255, 255], 0.08),
    (LINE_2, [255, 255, 255], 0.14),
    (RAIL, [150, 165, 178], 0.30),
    (GRID, [150, 165, 178], 0.19),
    (CYAN_SOFT, [92, 210, 242], 0.12),
    (GOLD_SOFT, [242, 193, 78], 0.1),
    (CROSS, [176, 190, 202], 0.62),
    (CROSS_GRID, [176, 190, 202], 0.40),
    (CAP_HOVER, [255, 255, 255], 0.07),
    (CARD, [16, 21, 26], 0.92),
    (ITEM, [16, 21, 26], 0.88),
    (CARD_HOVER_LINE, [92, 210, 242], 0.45),
    (ITEM_HOVER_LINE, [92, 210, 242], 0.40),
    (PROGRESS_LINE, [92, 210, 242], 0.5),
    (PROGRESS_FILL, [92, 210, 242], 0.32),
    (NOTICE_LINE, [242, 193, 78], 0.35),
    (TEST_CHANNEL_LINE, [242, 193, 78], 0.5),
    (FLASH, [92, 210, 242], 0.10),
    (THUMB, [180, 190, 199], 0.22),
    (THUMB_HOVER, [180, 190, 199], 0.40),
];

// PORT(choice): radii of the approved mockup, styles.css `:root`: --r-sm 6, --r 10 (its --r-lg 12 is used by no rule of
// the mockup). The console had no launcher.
pub const R_SM: f32 = 6.0;
pub const R: f32 = 10.0;

// PORT(choice): on a Steam Deck (its 7-inch 1280 x 800 screen, about 216 px per inch) no text under 12 px (the brief of
// round launcher2, M5: "text at least 12 px at 1280 × 800 (Steam Deck)"); the approved mockup's micro labels and keycaps
// are 10 and 11 px (styles.css `.label`, `.kind`, `.key`, `.orig`), kept on every other screen. Their letter spacing
// and given line heights grow with them. The console had no launcher.
pub const DECK_MIN_TEXT: f32 = 12.0;

pub fn steam_deck() -> bool {
    if std::env::var_os("SteamDeck").is_some_and(|v| v == "1") {
        return true;
    }
    let read = |name: &str| std::fs::read_to_string(format!("/sys/class/dmi/id/{name}")).unwrap_or_default();
    cfg!(target_os = "linux")
        && read("sys_vendor").trim() == "Valve"
        && matches!(read("product_name").trim(), "Jupiter" | "Galileo")
}

// PORT(choice): 150 ms with ease-out cubic-bezier(.23, 1, .32, 1), styles.css `:root` (--t, --ease); "Reduce motion"
// (Settings, Launcher) turns every transition off. The console had no launcher.
pub const TRANSITION_S: f32 = 0.150;

fn reduce_id() -> eframe::egui::Id {
    eframe::egui::Id::new("launcher-reduce-motion")
}

pub fn set_reduce_motion(ctx: &eframe::egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(reduce_id(), on));
}

pub fn reduced(ctx: &eframe::egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(reduce_id())).unwrap_or(false)
}

pub fn transition(ctx: &eframe::egui::Context, id: eframe::egui::Id, on: bool) -> f32 {
    let secs = if reduced(ctx) { 0.0 } else { TRANSITION_S };
    ctx.animate_bool_with_time_and_easing(id, on, secs, ease)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Glide {
    from: [f32; 4],
    to: [f32; 4],
    start: f64,
}

fn glide4(ctx: &eframe::egui::Context, id: eframe::egui::Id, target: [f32; 4], secs: f32) -> [f32; 4] {
    let now = ctx.input(|i| i.time);
    let value = |g: &Glide| {
        let t = ease(((now - g.start) as f32 / secs.max(f32::EPSILON)).clamp(0.0, 1.0));
        std::array::from_fn(|k| g.from[k] + (g.to[k] - g.from[k]) * t)
    };
    let mut glide = ctx.data(|d| d.get_temp::<Glide>(id)).unwrap_or(Glide { from: target, to: target, start: now });
    if reduced(ctx) {
        ctx.data_mut(|d| d.insert_temp(id, Glide { from: target, to: target, start: now }));
        return target;
    }
    if glide.to != target {
        glide = Glide { from: value(&glide), to: target, start: now };
    }
    ctx.data_mut(|d| d.insert_temp(id, glide));
    if now - glide.start < f64::from(secs) {
        ctx.request_repaint();
    }
    value(&glide)
}

pub fn glide(ctx: &eframe::egui::Context, id: eframe::egui::Id, target: f32, secs: f32) -> f32 {
    glide4(ctx, id, [target, 0.0, 0.0, 0.0], secs)[0]
}

pub fn glide_color(ctx: &eframe::egui::Context, id: eframe::egui::Id, target: Color32, secs: f32) -> Color32 {
    let v = glide4(ctx, id, target.to_array().map(f32::from), secs);
    let [r, g, b, a] = v.map(|c| c.round().clamp(0.0, 255.0) as u8);
    Color32::from_rgba_premultiplied(r, g, b, a)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t)
}

pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let (x1, y1, x2, y2) = (0.23f32, 1.0f32, 0.32f32, 1.0f32);
    let bez = |a: f32, b: f32, s: f32| 3.0 * a * s * (1.0 - s).powi(2) + 3.0 * b * s * s * (1.0 - s) + s.powi(3);
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if bez(x1, x2, mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bez(y1, y2, (lo + hi) / 2.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    Sans,
    Mono,
}

impl Family {
    pub fn css(self) -> &'static str {
        match self {
            Self::Sans => "Geist",
            Self::Mono => "Geist Mono",
        }
    }
}

// PORT(choice): the weights the approved mockup uses, styles.css and the reference's computed fonts: Geist 400, 500,
// 600 (the Play button) and 700 (a `<b>`: the channel's name); Geist Mono 400, 500 (the labels) and 600 (the avatar's
// initials, a key's glyph). Each is the website's variable font (`wght` 100 to 900) at that weight, set through egui
// 0.36's variation coordinates (`FontTweak::coords`): the website's own outlines. The console had no launcher.
const SANS_WEIGHTS: [u16; 4] = [400, 500, 600, 700];
const MONO_WEIGHTS: [u16; 3] = [400, 500, 600];

static GEIST: &[u8] = include_bytes!("../../assets/fonts/Geist-Variable.ttf");
static GEIST_MONO: &[u8] = include_bytes!("../../assets/fonts/GeistMono-Variable.ttf");

fn family_name(family: Family, weight: u16) -> String {
    match family {
        Family::Sans => format!("geist-{weight}"),
        Family::Mono => format!("geist-mono-{weight}"),
    }
}

const LIGA_OFF: [u8; 4] = *b"lig_";

pub fn without_ligatures(font: &[u8]) -> Option<Vec<u8>> {
    let u16_at = |at: usize| font.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    let u32_at = |at: usize| font.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    let tables = usize::from(u16_at(4)?);
    let gsub = (0..tables).find_map(|i| {
        let record = 12 + 16 * i;
        (font.get(record..record + 4)? == b"GSUB").then(|| u32_at(record + 8))?
    })?;
    let gsub = usize::try_from(gsub).ok()?;
    let list = gsub + usize::from(u16_at(gsub + 6)?);
    let count = usize::from(u16_at(list)?);
    let mut out = font.to_vec();
    let mut renamed = 0;
    for i in 0..count {
        let tag = list + 2 + 6 * i;
        if out.get(tag..tag + 4)? == b"liga" {
            out[tag..tag + 4].copy_from_slice(&LIGA_OFF);
            renamed += 1;
        }
    }
    (renamed > 0).then_some(out)
}

fn installed(family: Family, weight: u16) -> u16 {
    let list: &[u16] = match family {
        Family::Sans => &SANS_WEIGHTS,
        Family::Mono => &MONO_WEIGHTS,
    };
    *list.iter().min_by_key(|w| w.abs_diff(weight)).unwrap_or(&400)
}

static DEJAVU_SANS: &[u8] = include_bytes!("../../assets/fonts/DejaVuSans.ttf");
static NOTO_SANS_MONO: &[u8] = include_bytes!("../../assets/fonts/NotoSansMono-Regular.ttf");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    Geist(u16),
    GeistMono(u16),
    GeistSpaced(u16),
    DejaVuSans,
    NotoSansMono,
    Rest,
}

impl Face {
    fn name(self) -> String {
        match self {
            Self::Geist(w) => family_name(Family::Sans, w),
            Self::GeistMono(w) => family_name(Family::Mono, w),
            Self::GeistSpaced(w) => format!("{}-spaced", family_name(Family::Sans, w)),
            Self::DejaVuSans => "dejavu-sans".into(),
            Self::NotoSansMono => "noto-sans-mono".into(),
            Self::Rest => "launcher-rest".into(),
        }
    }

    pub fn chain(family: Family, weight: u16, spaced: bool) -> [Self; 4] {
        let w = installed(family, weight);
        match (family, spaced) {
            (Family::Sans, false) => [Self::Geist(w), Self::DejaVuSans, Self::Rest, Self::Rest],
            (Family::Sans, true) => [Self::GeistSpaced(w), Self::DejaVuSans, Self::Rest, Self::Rest],
            (Family::Mono, _) => [Self::GeistMono(w), Self::NotoSansMono, Self::DejaVuSans, Self::Rest],
        }
    }

    pub fn family(self) -> FontFamily {
        static NAMES: OnceLock<Vec<(Face, FontFamily)>> = OnceLock::new();
        let names = NAMES.get_or_init(|| {
            let sans = SANS_WEIGHTS.iter().flat_map(|w| [Face::Geist(*w), Face::GeistSpaced(*w)]);
            let mono = MONO_WEIGHTS.iter().map(|w| Face::GeistMono(*w));
            let rest = [Face::DejaVuSans, Face::NotoSansMono, Face::Rest];
            sans.chain(mono).chain(rest).map(|f| (f, FontFamily::Name(Arc::from(f.name())))).collect()
        });
        names.iter().find(|(f, _)| *f == self).map_or(FontFamily::Proportional, |(_, n)| n.clone())
    }

    pub fn metrics(self, size: f32) -> (f32, f32) {
        let (a, d) = match self {
            Self::Geist(_) | Self::GeistMono(_) | Self::GeistSpaced(_) | Self::Rest => (1.005, 0.295),
            Self::DejaVuSans => (1901.0 / 2048.0, 483.0 / 2048.0),
            Self::NotoSansMono => (1.069, 0.293),
        };
        ((a * size).round(), (d * size).round())
    }
}

pub fn add_fonts(fonts: &mut FontDefinitions, fallback: &[String]) {
    let mut add = |face: Face, data: FontData| {
        let name = face.name();
        fonts.font_data.insert(name.clone(), Arc::new(data));
        fonts.families.insert(FontFamily::Name(Arc::from(name.as_str())), vec![name]);
    };
    static GEIST_SPACED: OnceLock<Vec<u8>> = OnceLock::new();
    let spaced = GEIST_SPACED.get_or_init(|| without_ligatures(GEIST).unwrap_or_else(|| GEIST.to_vec()));
    let at = |w: u16| FontTweak { coords: VariationCoords::new([(b"wght", f32::from(w))]), ..Default::default() };
    for &w in &SANS_WEIGHTS {
        add(Face::Geist(w), FontData::from_static(GEIST).tweak(at(w)));
        add(Face::GeistSpaced(w), FontData::from_static(spaced).tweak(at(w)));
    }
    for &w in &MONO_WEIGHTS {
        add(Face::GeistMono(w), FontData::from_static(GEIST_MONO).tweak(at(w)));
    }
    add(Face::DejaVuSans, FontData::from_static(DEJAVU_SANS));
    add(Face::NotoSansMono, FontData::from_static(NOTO_SANS_MONO));
    fonts.families.insert(FontFamily::Name(Arc::from(Face::Rest.name().as_str())), fallback.to_vec());
    for family in [Family::Sans, Family::Mono] {
        let chain = Face::chain(family, 400, false);
        let mut names: Vec<String> = chain.iter().filter(|f| **f != Face::Rest).map(|f| f.name()).collect();
        names.extend(fallback.iter().cloned());
        fonts.families.insert(input_family(family), names);
    }
}

pub fn input_family(family: Family) -> FontFamily {
    static NAMES: OnceLock<[FontFamily; 2]> = OnceLock::new();
    let [sans, mono] = NAMES.get_or_init(|| {
        [FontFamily::Name(Arc::from("launcher-input-sans")), FontFamily::Name(Arc::from("launcher-input-mono"))]
    });
    match family {
        Family::Sans => sans.clone(),
        Family::Mono => mono.clone(),
    }
}

pub fn ascent_px(size: f32) -> f32 {
    Face::Geist(400).metrics(size).0
}

pub fn descent_px(size: f32) -> f32 {
    Face::Geist(400).metrics(size).1
}

pub fn normal_line(size: f32) -> f32 {
    ascent_px(size) + descent_px(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_lines_are_the_references() {
        for (size, line) in [(11.0, 14.0), (12.0, 16.0), (13.0, 17.0), (14.0, 18.0), (17.0, 22.0)] {
            assert_eq!(normal_line(size), line, "{size} px");
        }
    }

    #[test]
    fn the_ease_curve_runs_from_0_to_1_and_rises_fast() {
        assert!(ease(0.0).abs() < 1e-4 && (ease(1.0) - 1.0).abs() < 1e-4);
        assert!(ease(0.25) > 0.75, "ease-out: {}", ease(0.25));
        let mut last = 0.0;
        for i in 0..=20 {
            let y = ease(i as f32 / 20.0);
            assert!(y + 1e-4 >= last);
            last = y;
        }
    }

    #[test]
    fn fallback_metrics_are_chromes() {
        assert_eq!(Face::NotoSansMono.metrics(11.0), (12.0, 3.0));
        assert_eq!(Face::DejaVuSans.metrics(14.0), (13.0, 3.0));
        assert_eq!(Face::GeistMono(500).metrics(11.0), (11.0, 3.0));
    }

    #[test]
    fn weights_fall_to_the_nearest_installed() {
        assert_eq!(installed(Family::Sans, 400), 400);
        assert_eq!(installed(Family::Sans, 650), 600);
        assert_eq!(installed(Family::Mono, 700), 600);
        assert_ne!(
            Face::chain(Family::Sans, 500, false)[0].family(),
            Face::chain(Family::Mono, 500, false)[0].family()
        );
        assert_eq!(Face::chain(Family::Mono, 500, false)[1], Face::NotoSansMono);
        assert_eq!(Face::chain(Family::Sans, 500, true)[0], Face::GeistSpaced(500));
    }

    #[test]
    fn geists_ligatures_turn_off() {
        let Some(off) = without_ligatures(GEIST) else { panic!("Geist has no liga feature") };
        assert_eq!(off.len(), GEIST.len());
        let changed = off.iter().zip(GEIST).filter(|(a, b)| a != b).count();
        assert!((1..=8).contains(&changed), "{changed} bytes changed");
        assert!(without_ligatures(&off).is_none(), "a second pass finds no liga");
        assert!(without_ligatures(GEIST_MONO).is_none() && without_ligatures(b"not a font").is_none());
    }

    #[test]
    fn alphas_are_chromes() {
        assert_eq!(LINE.a(), 20);
        assert_eq!(LINE_2.a(), 36);
        assert_eq!(CARD.a(), 235);
        assert_eq!(RAIL.a(), 77);
    }
}
