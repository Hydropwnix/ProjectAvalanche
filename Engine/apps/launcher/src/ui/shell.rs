use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui::{self, Color32, CursorIcon, Id, Order, Painter, Rect, Sense, Ui, pos2, vec2};

use super::backdrop::Backdrop;
use super::css::{self, Look, Type};
use super::frame::{Frame, MARGIN_L, MARGIN_R, TITLEBAR_H, TOPBAR_H};
use super::picture::{Mips, Pictures};
use super::play_state::PlayState;
use super::style::{self as st, CYAN, FG, FG_2, FG_3, FG_STRONG, LINE, LINE_2};
use crate::news::News;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pop {
    Profile,
    Channel,
    Gear,
}

// PORT(choice): test tooling of the round (the mockup's reference states `open=profilepop|chanpop|gearpop|notes` and
// `chan=<channel>`; Content's two menus and the first row's Remove besides), never set without `--open`. The console
// had no launcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    Pop(Pop),
    Notes,
    Channel(usize),
    RowMenu,
    InstallMenu,
    Remove,
}

impl Open {
    pub const NAMES: [&str; 10] = [
        "profilepop",
        "chanpop",
        "gearpop",
        "notes",
        "chan-Release",
        "chan-Release-candidate",
        "chan-Dev",
        "morepop",
        "installpop",
        "remove",
    ];
    const ALL: [Self; 10] = [
        Self::Pop(Pop::Profile),
        Self::Pop(Pop::Channel),
        Self::Pop(Pop::Gear),
        Self::Notes,
        Self::Channel(0),
        Self::Channel(1),
        Self::Channel(2),
        Self::RowMenu,
        Self::InstallMenu,
        Self::Remove,
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Self::NAMES.iter().position(|n| *n == name).map(|i| Self::ALL[i])
    }
}

// PORT(choice): the approved mockup's four tabs, index.html `.tabs`: Play, Content, Hosting, Settings (the old Online
// page is Hosting, the old Extras page's parts live in Settings, Content and the update drawer). The console had no
// launcher.
pub const TABS: [(&str, super::Page); 4] = [
    ("Play", super::Page::Play),
    ("Content", super::Page::Content),
    ("Hosting", super::Page::Hosting),
    ("Settings", super::Page::Settings),
];

type Loaded = (News, HashMap<u64, Mips>);

#[derive(Default)]
pub struct Redesign {
    pub backdrop: Backdrop,
    pub pictures: Pictures,
    pub news: News,
    pub mips: HashMap<u64, Mips>,
    pub pop: Option<Pop>,
    pub forced: Option<PlayState>,
    loading: Option<Receiver<Loaded>>,
    made_for: Option<(egui::Vec2, f32)>,
    pub key: Option<super::backdrop::Key>,
    pub settings: super::settings::State,
    pub limit_custom: bool,
    pub news_on: bool,
    pub controls_keyboard: bool,
    pub creating: bool,
    pub content_pop: Option<crate::content_screen::Pop>,
    pub details: Option<crate::content_screen::Details>,
    pub drawer: bool,
    pub channel_ask: Option<usize>,
    pub hosting: super::hosting::State,
    pub open_menu: Option<Open>,
    pub ask_link: Option<String>,
    pub reader: crate::news::reader::Reader,
    pub notes: Option<crate::news::Post>,
}

impl Redesign {
    pub fn new(news: Option<PathBuf>, forced: Option<PlayState>) -> Self {
        let loading = news.map(|path| {
            let (send, receive) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let news = match News::read(&path) {
                    Ok(news) => news,
                    Err(e) => {
                        ssx_core::eprintln!("news: {e}");
                        News::default()
                    }
                };
                let mips = stills(&news);
                let _ = send.send((news, mips));
            });
            receive
        });
        Self { forced, loading, ..Self::default() }
    }

    pub fn loading(&self) -> bool {
        self.loading.is_some() || self.reader.busy()
    }

    pub fn poll(&mut self, f: &Frame) {
        if let Some(receive) = &self.loading {
            match receive.try_recv() {
                Ok(loaded) => {
                    self.take_news(loaded);
                    self.loading = None;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.loading = None,
            }
        }
        let now = (f.window.size(), f.ppp);
        if self.made_for != Some(now) {
            self.pictures.clear();
            self.made_for = Some(now);
        }
    }
}

impl Redesign {
    pub fn take_news(&mut self, (mut news, mips): Loaded) {
        for post in news.pinned.iter_mut().chain(news.recent.iter_mut()) {
            post.picture = None;
        }
        (self.news, self.mips) = (news, mips);
    }
}

fn stills(news: &News) -> HashMap<u64, Mips> {
    let posts =
        news.pinned.iter().map(|p| (1, p)).chain(news.recent.iter().enumerate().map(|(i, p)| (2 + i as u64, p)));
    posts
        .filter_map(|(id, post)| {
            let p = post.picture.as_ref()?;
            Some((id, Mips::new(u32::try_from(p.width).ok()?, u32::try_from(p.height).ok()?, p.rgba.clone())))
        })
        .collect()
}

pub fn border(painter: &Painter, f: &Frame) {
    if f.border {
        let radius = if super::corners::OURS { super::corners::RADIUS } else { 0.0 };
        painter.rect_stroke(f.window, radius, egui::Stroke::new(1.0, st::WINDOW_BORDER), egui::StrokeKind::Inside);
    }
}

pub fn corners(ctx: &egui::Context, f: &Frame) {
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Debug, egui::Id::new("window corners")));
    super::corners::round(&painter, f.window, f.border);
}

// PORT(choice): the top bar of the approved mockup, styles.css `.topbar` (56 px under the title bar, padding 0 40 0
// 56), `.tabs` (28 apart; Geist 500 14, letter spacing .02em, --fg-2, --fg under the pointer, the page's --fg-strong
// with a 2 px cyan line 1 px under the bar), `.profile` (36 high, padding 0 10 0 6, 10 between its parts, --line-2,
// r 6, --surface; the avatar 24 × 24 r 5 --surface-3 with the initials mono 600 11 cyan; the name 14 --fg; ▾ --fg-3).
// The console had no launcher.
const TAB_GAP: f32 = 28.0;
const TAB: Type = Type::sans(500, 14.0).spacing(0.28);
const PROFILE_H: f32 = 36.0;
const AVATAR: f32 = 24.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TopBar {
    pub tab: Option<super::Page>,
    pub profile: bool,
    pub profile_rect: Option<Rect>,
}

// PORT(choice): the approved mockup's avatar shows "R1" for Rider_01 (index.html `.avatar`); the rule that makes it
// from any name is the port's: the first letter or digit, upper case, then the last character when it is a digit.
// The console had no launcher.
pub fn initials(name: &str) -> String {
    let mut out: String = name.chars().find(|c| c.is_alphanumeric()).into_iter().flat_map(char::to_uppercase).collect();
    if let Some(last) = name.chars().last().filter(char::is_ascii_digit)
        && name.chars().filter(|c| c.is_alphanumeric()).count() > 1
    {
        out.push(last);
    }
    out
}

pub fn topbar(
    ui: &mut Ui,
    f: &Frame,
    page: super::Page,
    profile: Option<&str>,
    forced: Option<&str>,
    ring: bool,
) -> TopBar {
    let painter = ui.painter().clone();
    let ctx = ui.ctx().clone();
    let mut out = TopBar::default();
    css::record(&ctx, css::Element::area("topbar", f.topbar()));
    let line = css::line_height(&ctx, "Play", &TAB);
    let tabs_w =
        TABS.iter().map(|(name, _)| css::width(&ctx, name, &TAB)).sum::<f32>() + TAB_GAP * (TABS.len() - 1) as f32;
    css::record(&ctx, css::Element::area("tabs", f.rect(MARGIN_L, TITLEBAR_H, tabs_w, TOPBAR_H)));
    let mut x = MARGIN_L;
    for (name, target) in TABS {
        let w = css::width(&ctx, name, &TAB);
        let rect = f.rect(x, TITLEBAR_H, w, TOPBAR_H);
        let id = ui.id().with(("tab", name));
        let response = ui.interact(rect, id, Sense::CLICK).on_hover_cursor(CursorIcon::PointingHand);
        let on = page == target;
        let hovered = response.hovered() || forced == Some(&format!("tab_{}", name.to_lowercase())[..]);
        let colour = match (on, hovered) {
            (true, _) => FG_STRONG,
            (false, true) => FG,
            (false, false) => FG_2,
        };
        let path = format!("tab.{}", name.to_lowercase());
        css::draw_text(&painter, f.at(x, TITLEBAR_H + (TOPBAR_H - line) / 2.0), name, &TAB, colour);
        css::record(&ctx, css::Element::text(&path, rect, name, &TAB, colour));
        if on {
            let under = f.rect(x, TITLEBAR_H + TOPBAR_H - 1.0, w, 2.0);
            css::boxed(&painter, &format!("{path}.on"), under, Look::fill(CYAN));
            if ring {
                super::nav::ring_around(&painter, rect, 0.0);
            }
        }
        if response.clicked() {
            out.tab = Some(target);
        }
        x += w + TAB_GAP;
    }
    if let Some(name) = profile {
        let name_ty = Type::sans(400, 14.0);
        let caret_w = css::width(&ctx, "\u{25BE}", &name_ty);
        let w = 1.0 + 6.0 + AVATAR + 10.0 + css::width(&ctx, name, &name_ty) + 10.0 + caret_w + 10.0 + 1.0;
        let top = TITLEBAR_H + (TOPBAR_H - PROFILE_H) / 2.0;
        let rect = f.rect(f.w() - MARGIN_R - w, top, w, PROFILE_H);
        css::boxed(&painter, "profile", rect, Look::fill(st::SURFACE).border(1.0, LINE_2).radius(st::R_SM));
        let avatar = Rect::from_min_size(pos2(rect.min.x + 7.0, rect.center().y - AVATAR / 2.0), vec2(AVATAR, AVATAR));
        css::boxed(&painter, "profile.avatar", avatar, Look::fill(st::SURFACE_3).radius(5.0));
        let mono = Type::mono(600, 11.0);
        let letters = initials(name);
        let (lw, lh) = (css::width(&ctx, &letters, &mono), css::line_height(&ctx, &letters, &mono));
        let at = pos2(avatar.center().x - lw / 2.0, avatar.center().y - lh / 2.0);
        css::text(&painter, "profile.avatar.text", at, &letters, &mono, CYAN);
        let nh = css::line_height(&ctx, name, &name_ty);
        let at = pos2(avatar.max.x + 10.0, rect.center().y - nh / 2.0);
        let shown = css::text(&painter, "profile.name", at, name, &name_ty, FG);
        let ch = css::line_height(&ctx, "\u{25BE}", &name_ty);
        let at = pos2(shown.max.x + 10.0, rect.center().y - ch / 2.0);
        css::text(&painter, "profile.caret", at, "\u{25BE}", &name_ty, FG_3);
        let response =
            ui.interact(rect, ui.id().with("profile"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        out.profile = response.clicked();
        out.profile_rect = Some(rect);
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    Empty,
    On,
    Plus,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Opt {
    pub tick: Option<Tick>,
    pub title: String,
    pub sub: Option<String>,
    pub sep: bool,
}

impl Opt {
    pub fn new(title: impl Into<String>) -> Self {
        Self { tick: None, title: title.into(), sub: None, sep: false }
    }

    pub fn ticked(self, on: bool) -> Self {
        Self { tick: Some(if on { Tick::On } else { Tick::Empty }), ..self }
    }

    pub fn plus(self) -> Self {
        Self { tick: Some(Tick::Plus), ..self }
    }

    pub fn sub(self, sub: impl Into<String>) -> Self {
        Self { sub: Some(sub.into()), ..self }
    }

    pub fn sep(self) -> Self {
        Self { sep: true, ..self }
    }
}

// PORT(choice): the popovers of the approved mockup, styles.css `.pop` (--surface, 1 px --line-2, r 10, padding 6,
// the shadow 0 18 50 rgba(0,0,0,.55)) and `.opt` (padding 10 12, r 6, Geist 14, 10 between the tick column, 14 wide
// and cyan, and the text; the line under it 12 px --fg-3, 3 below, line height 1.4; --surface-2 under the pointer;
// `.sep`: a 1 px --line rule, 4 above, the padding above 12), placed as index.html places them in the Ready state,
// measured from their openers: the profile menu 280 wide, 6 under the switcher, right-aligned with it; the channels
// 368 wide, 18 above the picker, left-aligned with it; the quick actions 260 wide (its inline `width: 250px` loses to
// `.pop`'s `min-width: 260px`: the reference measures 260), 16 above the gear, 78 left of it. The console had no
// launcher.
pub const PROFILE_POP_W: f32 = 280.0;
pub const CHANNEL_POP_W: f32 = 368.0;
pub const GEAR_POP_W: f32 = 260.0;
pub const PROFILE_POP_GAP: f32 = 6.0;
pub const CHANNEL_POP_GAP: f32 = 18.0;
pub const GEAR_POP_GAP: f32 = 16.0;
pub const GEAR_POP_LEFT: f32 = 78.0;
const POP_PAD: f32 = 6.0;
const SUB: Type = Type::sans(400, 12.0).line(16.8);
const OPT_TEXT: Type = Type::sans(400, 14.0);
const TICK_W: f32 = 14.0;
const TICK_GAP: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Anchor {
    TopRight(egui::Pos2),
    BottomLeft(egui::Pos2),
    TopLeft(egui::Pos2),
}

fn opt_height(ctx: &egui::Context, opt: &Opt, text_w: f32) -> f32 {
    let title = css::line_height(ctx, &opt.title, &OPT_TEXT);
    let sub = opt.sub.as_ref().map_or(0.0, |s| 3.0 + css::paragraph_height(ctx, s, &SUB, text_w, None));
    let sep = if opt.sep { 4.0 + 1.0 + 2.0 } else { 0.0 };
    let tick = tick_glyph(opt.tick).map_or(0.0, |g| css::line_height(ctx, g, &OPT_TEXT));
    sep + 10.0 + (title + sub).max(tick) + 10.0
}

fn tick_glyph(tick: Option<Tick>) -> Option<&'static str> {
    match tick {
        Some(Tick::On) => Some("\u{2713}"),
        Some(Tick::Plus) => Some("+"),
        Some(Tick::Empty) | None => None,
    }
}

pub fn popover(ui: &Ui, id: &str, anchor: Anchor, width: f32, opts: &[Opt], opener: Rect) -> (Option<usize>, bool) {
    popover_in(ui, id, Fit { anchor, width, max_h: f32::INFINITY, show: None, focus: None }, opts, opener)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub anchor: Anchor,
    pub width: f32,
    pub max_h: f32,
    pub show: Option<usize>,
    pub focus: Option<usize>,
}

impl Fit {
    pub fn list(anchor: Anchor, width: f32, max_h: f32, opened: bool, on: Option<usize>) -> Fit {
        let show = if opened { on } else { None };
        Fit { anchor, width, max_h, show, focus: opened.then_some(on.unwrap_or(0)) }
    }
}

pub fn popover_height(ctx: &egui::Context, width: f32, opts: &[Opt]) -> f32 {
    let inner_w = width - 2.0 - 2.0 * POP_PAD;
    let ticks = opts.iter().any(|o| o.tick.is_some());
    let text_w = inner_w - 24.0 - if ticks { 24.0 } else { 0.0 };
    2.0 + 2.0 * POP_PAD + opts.iter().map(|o| opt_height(ctx, o, text_w)).sum::<f32>()
}

pub(crate) fn opt_id(id: &str, i: usize) -> Id {
    Id::new(("popover opt", id, i))
}

pub fn popover_in(ui: &Ui, id: &str, fit: Fit, opts: &[Opt], opener: Rect) -> (Option<usize>, bool) {
    let ctx = ui.ctx().clone();
    let width = fit.width;
    let inner_w = width - 2.0 - 2.0 * POP_PAD;
    let ticks = opts.iter().any(|o| o.tick.is_some());
    let text_w = inner_w - 24.0 - if ticks { 24.0 } else { 0.0 };
    let heights: Vec<f32> = opts.iter().map(|o| opt_height(&ctx, o, text_w)).collect();
    let content_h = heights.iter().sum::<f32>();
    let height = (2.0 + 2.0 * POP_PAD + content_h).min(fit.max_h);
    let min = match fit.anchor {
        Anchor::TopRight(p) => pos2(p.x - width, p.y),
        Anchor::BottomLeft(p) => pos2(p.x, p.y - height),
        Anchor::TopLeft(p) => p,
    };
    let rect = Rect::from_min_size(min, vec2(width, height));
    let mut clicked = None;
    let inner = rect.shrink(1.0 + POP_PAD);
    let jump = fit.show.filter(|i| *i < opts.len()).map(|i| {
        let top = heights[..i].iter().sum::<f32>();
        crate::ui::settings::scroll::Jump { top, bottom: top + heights[i], center: true, smooth: false }
    });
    let area = egui::Area::new(Id::new(("popover area", id))).order(Order::Foreground).fixed_pos(rect.min);
    area.show(&ctx, |ui| {
        let painter = ui.painter().clone().with_clip_rect(ctx.content_rect());
        let shadow =
            egui::epaint::Shadow { offset: [0, 18], blur: 100, spread: 0, color: Color32::from_black_alpha(140) };
        painter.add(shadow.as_shape(rect, st::R));
        css::boxed(&painter, id, rect, Look::fill(st::SURFACE).border(1.0, LINE_2).radius(st::R));
        ui.set_min_size(rect.size());
        let salt = format!("popover scroll {id}");
        let scrolled_h = if 2.0 + 2.0 * POP_PAD + content_h > fit.max_h { content_h } else { inner.height() };
        crate::ui::settings::scroll::show(ui, &salt, inner, scrolled_h, jump, |ui, origin| {
            let since = crate::ui::panel::widgets_so_far(ui);
            let keys_in = ctx.memory(|m| m.focused()).is_some_and(|f| (0..opts.len()).any(|i| f == opt_id(id, i)));
            let moved = ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
            let painter = ui.painter().clone();
            let row_w = ui.max_rect().width().min(inner.width());
            let mut y = origin.y;
            for (i, (opt, h)) in opts.iter().zip(&heights).enumerate() {
                let mut top = y;
                if opt.sep {
                    painter.hline(origin.x..=origin.x + row_w, y + 4.0 + 0.5, egui::Stroke::new(1.0, LINE));
                    top += 4.0;
                }
                let row = Rect::from_min_max(pos2(origin.x, top), pos2(origin.x + row_w, y + h));
                let response =
                    ui.interact(row, opt_id(id, i), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                if keys_in && response.hovered() && moved {
                    response.request_focus();
                }
                if response.hovered() || response.has_focus() {
                    let radius = if opt.sep { 0.0 } else { st::R_SM };
                    painter.rect_filled(row, radius, st::SURFACE_2);
                }
                let path = format!("{id}.opt{i}");
                let row_look =
                    if opt.sep { Look::default().border(1.0, LINE) } else { Look::default().radius(st::R_SM) };
                let row_path = if opt.sep { format!("{path}.row.sep") } else { format!("{path}.row") };
                css::record(&ctx, css::Element::area(&row_path, row).with_look(&row_look));
                let content_top = row.min.y + if opt.sep { 1.0 + 12.0 } else { 10.0 };
                let mut x = row.min.x + 12.0;
                if opt.tick.is_some() {
                    if let Some(glyph) = tick_glyph(opt.tick) {
                        let at = pos2(x, content_top);
                        css::draw_text(&painter, at, glyph, &OPT_TEXT, CYAN);
                        let tick = Rect::from_min_size(at, vec2(TICK_W, css::line_height(&ctx, glyph, &OPT_TEXT)));
                        css::record(&ctx, css::Element::text(&format!("{path}.tick"), tick, glyph, &OPT_TEXT, CYAN));
                    }
                    x += TICK_W + TICK_GAP;
                }
                let title_h = css::line_height(&ctx, &opt.title, &OPT_TEXT);
                let rows = opt.sub.as_ref().map(|s| css::lines(&ctx, s, &SUB, text_w)).unwrap_or_default();
                let sub_w = rows.iter().map(|r| css::width(&ctx, r, &SUB)).fold(0.0, f32::max);
                let block_w = if rows.len() > 1 { text_w } else { css::width(&ctx, &opt.title, &OPT_TEXT).max(sub_w) };
                let sub_h = opt.sub.as_ref().map_or(0.0, |s| css::paragraph_height(&ctx, s, &SUB, text_w, None));
                let block_h = title_h + if opt.sub.is_some() { 3.0 + sub_h } else { 0.0 };
                let block = Rect::from_min_size(pos2(x, content_top), vec2(block_w, block_h));
                css::record(&ctx, css::Element::area(&format!("{path}.div"), block));
                css::text(&painter, &format!("{path}.title"), pos2(x, content_top), &opt.title, &OPT_TEXT, FG);
                if let Some(sub) = &opt.sub {
                    let at = pos2(x, content_top + title_h + 3.0);
                    css::draw_lines(&painter, at, &rows, &SUB, FG_3);
                    let rect = Rect::from_min_size(at, vec2(block_w, sub_h));
                    css::record(&ctx, css::Element::text(&format!("{path}.sub"), rect, sub, &SUB, FG_3));
                }
                if response.clicked() {
                    clicked = Some(i);
                }
                if fit.focus == Some(i) {
                    response.request_focus();
                }
                y += h;
            }
            if fit.show.is_none() {
                crate::ui::panel::keep_focus_in_view(ui, since);
            }
        });
    });
    let outside = ctx.input(|i| i.pointer.any_pressed())
        && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| !rect.contains(p) && !opener.contains(p));
    let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    (clicked, outside || esc)
}

#[cfg(test)]
mod tests {
    use super::{Open, Pop};

    #[test]
    fn every_open_name_is_read_and_others_refused() {
        for name in Open::NAMES {
            assert!(Open::parse(name).is_some(), "{name}");
        }
        assert_eq!(Open::parse("gearpop"), Some(Open::Pop(Pop::Gear)));
        assert_eq!(Open::parse("chan-Dev"), Some(Open::Channel(2)));
        for bad in ["", "notes ", "chan-dev", "chan-", "drawer"] {
            assert_eq!(Open::parse(bad), None, "{bad:?}");
        }
    }
}
