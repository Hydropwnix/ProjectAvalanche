use eframe::egui::{self, Color32, CursorIcon, Painter, Pos2, Rect, Sense, Ui, pos2, vec2};

use super::css::{self, Block, Look, Piece, Type};
use super::frame::Frame;
use super::picture::{Cover, Placed};
use super::play_state::{Action, Fill, Glyph, Span, View};
use super::shell::Redesign;
use super::style::{self as st, CARD, CYAN, FG, FG_2, FG_3, FG_STRONG, GOLD, ITEM, LINE, LINE_2};
use super::vector::{self, Icon};

pub struct PlayOut {
    pub intents: Vec<Intent>,
    pub channel: Rect,
    pub gear: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    PlayButton,
    Gear,
    Channel,
    Link(Action),
    OpenNews(usize),
    AllNews,
    ChooseImage,
    ChangeFolder,
    LocateFolder,
    UseFolderAnyway,
    InstallTuFile,
    InstallTuFolder,
}

// PORT(choice): the Play page's places of the approved mockup, styles.css: `.hero` at 56, 30 (h1 Geist 48/400, line
// 1.1, letter spacing −.01em; `.small` 36), the micro label 10 below (mono 500 11, .09em, upper case, --fg-2); `.news`
// and `.setup` 140 below the page's top (`.small` 120), the card 420 wide (picture 21:9, `object-position` 50% 60%;
// body padding 14 18 16), the recent column 330 wide 16 to its right (items padding 10, picture 104 × 58 r 6, gap 12,
// 10 apart), `.small`: the card 600 wide lying flat (picture 200 wide 16:9, body padding 12 16, the title 15 px, no
// summary, no recent column); `.playblock` 26 above the page's bottom (`.small` 16), 368 wide. The console had no
// launcher.
const LEFT: f32 = 56.0;
const HERO_TOP: f32 = 30.0;
const NEWS_TOP: f32 = 140.0;
const NEWS_TOP_SMALL: f32 = 120.0;
const CARD_W: f32 = 420.0;
const CARD_W_SMALL: f32 = 600.0;
const RECENT_W: f32 = 330.0;
const GAP: f32 = 16.0;
const BLOCK_W: f32 = 368.0;
const BLOCK_BOTTOM: f32 = 26.0;
const BLOCK_BOTTOM_SMALL: f32 = 16.0;

// PORT(choice): the summary and the titles of the news at most two lines, the last one ended with "…" (the approved
// design's "title, two lines of summary"; the mockup's samples take two lines and set no limit): a long post cannot push
// the card into the play block. The console had no launcher.
const NEWS_LINES: usize = 2;

const LABEL: Type = Type::mono(500, 11.0).spacing(0.99).upper();

fn area(ctx: &egui::Context, path: &str, rect: Rect) {
    css::record(ctx, css::Element::area(path, rect));
}

fn target(ui: &mut Ui, id: &str, rect: Rect) -> egui::Response {
    ui.interact(rect, ui.id().with(("play", id)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand)
}

fn hovered(ui: &mut Ui, id: &str, rect: Rect) -> (egui::Response, f32) {
    let response = target(ui, id, rect);
    super::nav::radius(ui.ctx(), response.id, st::R);
    let t = st::transition(ui.ctx(), response.id.with("hover"), response.hovered());
    (response, t)
}

impl Redesign {
    pub fn play_page(&mut self, ui: &mut Ui, f: &Frame, view: &View, steps: &[Step; 3], ring: bool) -> PlayOut {
        let painter = ui.painter().clone();
        let ctx = ui.ctx().clone();
        let mut out = Vec::new();
        area(&ctx, "page", f.page());
        self.hero(&painter, f);
        if view.setup {
            setup(ui, &painter, f, steps, &mut out);
        } else if view.update_step {
            update_step(ui, &painter, f, view.update_note.as_deref(), &mut out);
        } else if self.news_on && (!self.news.is_empty() || self.notes.is_some()) {
            self.news(ui, &painter, f, &mut out);
        }
        let (channel, gear) = play_block(ui, &painter, f, view, ring, &mut out);
        PlayOut { intents: out, channel, gear }
    }

    fn hero(&mut self, painter: &Painter, f: &Frame) {
        let size = if f.small { 36.0 } else { 48.0 };
        let h1 = Type::sans(400, size).line((size * 1.1 * 64.0).round() / 64.0).spacing(-0.01 * size);
        let at = f.at(LEFT, f_top(f) + HERO_TOP);
        let ctx = painter.ctx();
        let (title_text, label_text) = ("Project Avalanche", "SSX (2012) · native PC port");
        let w = css::width(ctx, title_text, &h1).max(css::width(ctx, label_text, &LABEL));
        let title = css::text_block(painter, "hero.h1", at, w, title_text, &h1, FG_STRONG);
        let label_at = pos2(at.x, title.bottom() + 10.0);
        let label = css::text_block(painter, "hero.label", label_at, w, label_text, &LABEL, FG_2);
        area(ctx, "hero", Rect::from_min_max(at, pos2(at.x + w, label.bottom())));
    }
}

fn f_top(_f: &Frame) -> f32 {
    super::frame::PAGE_TOP
}

fn kind_line(painter: &Painter, at: Pos2, width: f32, pinned: bool, kind: &str, path: &str) -> f32 {
    let ctx = painter.ctx();
    let mut x = at.x;
    let mut h = css::line_height(ctx, kind, &LABEL);
    if pinned {
        h = h.max(css::line_height(ctx, "◆ Pinned", &LABEL));
        let r = css::text(painter, &format!("{path}.pin"), at, "◆ Pinned", &LABEL, GOLD);
        x = r.right() + 10.0;
    }
    css::text(painter, &format!("{path}.kind"), pos2(x, at.y), kind, &LABEL, CYAN);
    area(ctx, &format!("{path}.kindline"), Rect::from_min_size(at, vec2(width, h)));
    h
}

impl Redesign {
    fn news(&mut self, ui: &mut Ui, painter: &Painter, f: &Frame, out: &mut Vec<Intent>) {
        let ctx = painter.ctx().clone();
        let top = f_top(f) + if f.small { NEWS_TOP_SMALL } else { NEWS_TOP };
        let mut right = LEFT;
        let mut bottom = top;
        let card = if self.news.is_empty() { self.notes.clone() } else { self.news.pinned.clone() };
        if let Some(post) = card {
            let (card, clicked) = if f.small {
                self.card_flat(ui, painter, f, top, &post)
            } else {
                self.card(ui, painter, f, top, &post)
            };
            if clicked {
                out.push(Intent::OpenNews(0));
            }
            right = f.local(card.max).x;
            bottom = f.local(card.max).y;
        }
        if !f.small && !self.news.recent.is_empty() {
            let x = if self.news.pinned.is_some() { right + GAP } else { LEFT };
            let mut y = top;
            for (i, post) in self.news.recent.clone().iter().enumerate() {
                let (item, clicked) = self.item(ui, painter, f, pos2(x, y), i, post);
                if clicked {
                    out.push(Intent::OpenNews(1 + i));
                }
                y = f.local(item.max).y + 10.0;
            }
            let link = Type::sans(400, 13.0);
            let text = "All news on the website →";
            let h = css::line_height(&ctx, text, &link) + 8.0;
            let rect = f.rect(x, y, RECENT_W, h);
            let shown = css::text(painter, "news.allnews", pos2(rect.min.x + 2.0, rect.min.y + 4.0), text, &link, CYAN);
            area(&ctx, "news.allnews.box", rect);
            let response = target(ui, "all news", rect);
            super::nav::radius(&ctx, response.id, 0.0);
            if response.hovered() {
                css::underline(painter, shown, &link, shown.height(), CYAN);
            }
            if response.clicked() {
                out.push(Intent::AllNews);
            }
            area(&ctx, "news.recent", Rect::from_min_max(f.at(x, top), rect.max));
            right = x + RECENT_W;
            bottom = bottom.max(f.local(rect.max).y);
        }
        area(&ctx, "news", Rect::from_min_max(f.at(LEFT, top), f.at(right, bottom)));
    }

    fn card(&mut self, ui: &mut Ui, painter: &Painter, f: &Frame, top: f32, post: &crate::news::Post) -> (Rect, bool) {
        let ctx = painter.ctx().clone();
        let inner_w = CARD_W - 2.0;
        let img_h = if self.mips.contains_key(&1) { inner_w * 9.0 / 21.0 } else { 0.0 };
        let body_w = inner_w - 36.0;
        let h3 = Type::sans(500, 17.0).line(22.1);
        let p = Type::sans(400, 13.0).line(19.5);
        let mut kind_h = css::line_height(&ctx, &post.kind, &LABEL);
        if post.pinned {
            kind_h = kind_h.max(css::line_height(&ctx, "◆ Pinned", &LABEL));
        }
        let title_h = css::paragraph_height(&ctx, &post.title, &h3, body_w, Some(NEWS_LINES));
        let summary_h = match post.summary.is_empty() {
            true => 0.0,
            false => 6.0 + css::paragraph_height(&ctx, &post.summary, &p, body_w, Some(NEWS_LINES)),
        };
        let body_h = 14.0 + kind_h + 6.0 + title_h + summary_h + 16.0;
        let card = f.rect(LEFT, top, CARD_W, 2.0 + img_h + body_h);
        let (response, t) = hovered(ui, "news card", card);
        let line = st::mix(LINE_2, st::CARD_HOVER_LINE, t);
        css::boxed(painter, "news.card", card, Look::fill(CARD).border(1.0, line).radius(st::R));
        let img = f.rect(LEFT + 1.0, top + 1.0, inner_w, img_h);
        self.picture(painter, 1, img, Cover { x: 0.5, y: 0.6 }, [st::R - 1.0, st::R - 1.0, 0.0, 0.0]);
        area(&ctx, "news.card.img", img);
        let x = LEFT + 1.0 + 18.0;
        let y = top + 1.0 + img_h + 14.0;
        area(&ctx, "news.card.body", f.rect(LEFT + 1.0, top + 1.0 + img_h, inner_w, body_h));
        kind_line(painter, f.at(x, y), body_w, post.pinned, &post.kind, "news.card");
        let title_y = y + kind_h + 6.0;
        let block = Block { at: f.at(x, title_y), width: body_w, max_lines: Some(NEWS_LINES) };
        let t = css::paragraph(painter, "news.card.h3", block, &post.title, &h3, FG);
        if !post.summary.is_empty() {
            let block = Block { at: pos2(t.min.x, t.max.y + 6.0), width: body_w, max_lines: Some(NEWS_LINES) };
            css::paragraph(painter, "news.card.p", block, &post.summary, &p, FG_2);
        }
        (card, response.clicked())
    }

    fn card_flat(
        &mut self,
        ui: &mut Ui,
        painter: &Painter,
        f: &Frame,
        top: f32,
        post: &crate::news::Post,
    ) -> (Rect, bool) {
        let ctx = painter.ctx().clone();
        let (img_w, img_h) = if self.mips.contains_key(&1) { (200.0, 112.5) } else { (0.0, 0.0) };
        let body_w = CARD_W_SMALL - 2.0 - img_w;
        let h3 = Type::sans(500, 15.0).line(19.5);
        let mut kind_h = css::line_height(&ctx, &post.kind, &LABEL);
        if post.pinned {
            kind_h = kind_h.max(css::line_height(&ctx, "◆ Pinned", &LABEL));
        }
        let title_h = css::paragraph_height(&ctx, &post.title, &h3, body_w - 32.0, Some(NEWS_LINES));
        let body_h = 12.0 + kind_h + 6.0 + title_h + 12.0;
        let inner_h = f32::max(img_h, body_h);
        let card = f.rect(LEFT, top, CARD_W_SMALL, inner_h + 2.0);
        let (response, t) = hovered(ui, "news card", card);
        let line = st::mix(LINE_2, st::CARD_HOVER_LINE, t);
        css::boxed(painter, "news.card", card, Look::fill(CARD).border(1.0, line).radius(st::R));
        let img = f.rect(LEFT + 1.0, top + 1.0, img_w, img_h);
        self.picture(painter, 1, img, Cover { x: 0.5, y: 0.6 }, [st::R - 1.0, 0.0, 0.0, st::R - 1.0]);
        area(&ctx, "news.card.img", img);
        let body_top = top + 1.0 + (inner_h - body_h) / 2.0;
        area(&ctx, "news.card.body", f.rect(LEFT + 1.0 + img_w, body_top, body_w, body_h));
        let x = LEFT + 1.0 + img_w + 16.0;
        let y = body_top + 12.0;
        kind_line(painter, f.at(x, y), body_w - 32.0, post.pinned, &post.kind, "news.card");
        let block = Block { at: f.at(x, y + kind_h + 6.0), width: body_w - 32.0, max_lines: Some(NEWS_LINES) };
        css::paragraph(painter, "news.card.h3", block, &post.title, &h3, FG);
        (card, response.clicked())
    }

    fn item(
        &mut self,
        ui: &mut Ui,
        painter: &Painter,
        f: &Frame,
        at: Pos2,
        i: usize,
        post: &crate::news::Post,
    ) -> (Rect, bool) {
        let ctx = painter.ctx().clone();
        let img_w = if self.mips.contains_key(&(2 + i as u64)) { 104.0 + 12.0 } else { 0.0 };
        let text_w = RECENT_W - 2.0 - 20.0 - img_w;
        let h4 = Type::sans(500, 14.0).line(18.2);
        let date = Type::mono(400, 12.0);
        let kind_h = css::line_height(&ctx, &post.kind, &LABEL);
        let title_h = css::paragraph_height(&ctx, &post.title, &h4, text_w, Some(NEWS_LINES));
        let date_h = css::line_height(&ctx, &post.date, &date);
        let text_h = kind_h + 4.0 + title_h + 4.0 + date_h;
        let rect = f.rect(at.x, at.y, RECENT_W, if img_w > 0.0 { text_h.max(58.0) } else { text_h } + 22.0);
        let path = format!("news.item{i}");
        let (response, t) = hovered(ui, &path, rect);
        let line = st::mix(LINE, st::ITEM_HOVER_LINE, t);
        css::boxed(painter, &path, rect, Look::fill(ITEM).border(1.0, line).radius(st::R));
        let img = f.rect(at.x + 11.0, at.y + 11.0, 104.0, 58.0);
        self.picture(painter, 2 + i as u64, img, Cover { x: 0.5, y: 0.5 }, [st::R_SM; 4]);
        area(&ctx, &format!("{path}.img"), img);
        let x = at.x + 11.0 + img_w;
        let y = at.y + 11.0;
        area(&ctx, &format!("{path}.text"), f.rect(x, y, text_w, text_h));
        css::text_block(painter, &format!("{path}.kind"), f.at(x, y), text_w, &post.kind, &LABEL, CYAN);
        let block = Block { at: f.at(x, y + kind_h + 4.0), width: text_w, max_lines: Some(NEWS_LINES) };
        let t = css::paragraph(painter, &format!("{path}.h4"), block, &post.title, &h4, FG);
        css::text_block(
            painter,
            &format!("{path}.date"),
            pos2(t.min.x, t.max.y + 4.0),
            text_w,
            &post.date,
            &date,
            FG_3,
        );
        (rect, response.clicked())
    }

    fn picture(&mut self, painter: &Painter, id: u64, rect: Rect, cover: Cover, radii: [f32; 4]) {
        let Some(mips) = self.mips.get(&id) else { return };
        self.pictures.draw(painter, mips, Placed { id, rect, cover, radii });
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub title: String,
    pub text: String,
    pub done: bool,
    pub button: String,
    pub ghost: bool,
    pub intent: Option<Intent>,
}

// PORT(choice): the approved mockup's sample texts of the setup (index.html `#setup`): test tooling for `--state`, as
// the play block's samples. The console had no launcher.
pub fn sample_steps() -> [Step; 3] {
    let step = |title: &str, text: &str, done, button: &str, ghost, intent| Step {
        title: title.into(),
        text: text.into(),
        done,
        button: button.into(),
        ghost,
        intent,
    };
    [
        step(
            "Disc image",
            "SSX (2012) Xbox 360 ISO, checked: the retail disc.",
            true,
            "Choose another…",
            false,
            Some(Intent::ChooseImage),
        ),
        step(
            "Where the data goes",
            "Beside the launcher, in GameData. About 4.7 GB free needed; 212 GB free.",
            false,
            "Change folder…",
            false,
            Some(Intent::ChangeFolder),
        ),
        step(
            "Extract",
            "About 3 to 10 minutes. You can cancel and resume later.",
            false,
            "Starts with the button below",
            true,
            None,
        ),
    ]
}

// PORT(choice): the setup's look of the approved mockup, styles.css `.setup` (720 wide; `.small` 840 and 120 down),
// the gold micro label "First start", the heading Geist 28/400 (`.small` 22) 6 below, the intro 14/1.5 --fg-2 at most
// 600 wide (not in `.small`), the steps 16 below in three columns 12 apart (`.step`: padding 18, `.small` 14; the
// number mono 500 11 cyan, --fg-3 when done; the title 16/500 with "  ✓" in cyan when done, 8 below; the text 13/1.5
// --fg-2 6 below, not in `.small`; the button 14 below: `.btn` 40 high, padding 0 16, or the ghost's, no padding).
// The console had no launcher.
const SETUP_W: f32 = 720.0;
const SETUP_W_SMALL: f32 = 840.0;
const INTRO: &str = "Project Avalanche includes no game data. Pick an ISO image of your own Xbox 360 disc of SSX (2012); the launcher extracts about 4.7 GB once and never changes the image. Then comes SSX's title update 3.02, which it downloads when you press Download.";

fn button(ui: &mut Ui, painter: &Painter, f: &Frame, path: &str, at: Pos2, text: &str, ghost: bool) -> (Rect, bool) {
    let ty = Type::sans(500, 14.0);
    let pad = if ghost { 0.0 } else { 16.0 };
    let w = css::width(painter.ctx(), text, &ty) + 2.0 * pad + 2.0;
    let rect = f.rect(at.x, at.y, w, 40.0);
    let response = match ghost {
        true => ui.interact(rect, ui.id().with(("play", path)), Sense::hover()),
        false => target(ui, path, rect),
    };
    let t = st::transition(ui.ctx(), response.id.with("hover"), response.hovered());
    let (look, color) = match ghost {
        true => {
            (Look::fill(Color32::TRANSPARENT).border(1.0, Color32::TRANSPARENT).radius(st::R_SM), st::mix(FG_2, FG, t))
        }
        false => {
            let border = st::mix(LINE_2, st::HOVER_LINE, t);
            (Look::fill(st::mix(st::SURFACE, st::SURFACE_2, t)).border(1.0, border).radius(st::R_SM), FG)
        }
    };
    let s = pressed(ui, &response);
    let shown = scaled(rect, s);
    css::fill_box(painter, shown, Look { radius: look.radius * s, ..look });
    let line = css::line_height(painter.ctx(), text, &ty);
    let at = scaled_pos(rect, pos2(rect.min.x + 1.0 + pad, rect.center().y - line / 2.0), s);
    css::draw_text(painter, at, text, &Type { size: ty.size * s, ..ty }, color);
    css::record(painter.ctx(), css::Element::text(path, rect, text, &ty, color).with_look(&look));
    (rect, !ghost && response.clicked())
}

fn pressed(ui: &Ui, response: &egui::Response) -> f32 {
    1.0 - 0.03 * st::transition(ui.ctx(), response.id.with("active"), response.is_pointer_button_down_on())
}

fn scaled(rect: Rect, s: f32) -> Rect {
    Rect::from_center_size(rect.center(), rect.size() * s)
}

fn scaled_pos(rect: Rect, p: Pos2, s: f32) -> Pos2 {
    rect.center() + (p - rect.center()) * s
}

fn setup(ui: &mut Ui, painter: &Painter, f: &Frame, steps: &[Step; 3], out: &mut Vec<Intent>) {
    let ctx = painter.ctx().clone();
    let top = f_top(f) + if f.small { NEWS_TOP_SMALL } else { NEWS_TOP };
    let width = if f.small { SETUP_W_SMALL } else { SETUP_W };
    let label = css::text_block(painter, "setup.label", f.at(LEFT, top), width, "First start", &LABEL, GOLD);
    let h2 = Type::sans(400, if f.small { 22.0 } else { 28.0 });
    let head_at = pos2(label.min.x, label.max.y + 6.0);
    let head = css::text_block(painter, "setup.h2", head_at, width, "Set up the game from your own disc", &h2, FG);
    let mut y = f.local(head.max).y;
    if !f.small {
        let intro = Type::sans(400, 14.0).line(21.0);
        let block = Block { at: f.at(LEFT, y + 4.0), width: 600.0, max_lines: None };
        y = f.local(css::paragraph(painter, "setup.intro", block, INTRO, &intro, FG_2).max).y;
    }
    let steps_top = y + 16.0;
    let col = (width - 24.0) / 3.0;
    let pad = if f.small { 14.0 } else { 18.0 };
    let n_ty = Type::mono(500, 11.0).spacing(0.99);
    let h4 = Type::sans(500, 16.0);
    let p = Type::sans(400, 13.0).line(19.5);
    let inner = col - 2.0 - 2.0 * pad;
    let title_gap = if f.small { 10.0 } else { 6.0 };
    let content = |s: &Step| {
        let title = if s.done { format!("{}  ✓", s.title) } else { s.title.clone() };
        let text_h = if f.small { 0.0 } else { css::paragraph_height(&ctx, &s.text, &p, inner, None) + 14.0 };
        css::line_height(&ctx, "STEP 1", &n_ty) + 8.0 + css::line_height(&ctx, &title, &h4) + title_gap + text_h + 40.0
    };
    let step_h = steps.iter().map(content).fold(0.0, f32::max) + 2.0 * pad + 2.0;
    for (i, s) in steps.iter().enumerate() {
        let x = LEFT + (col + 12.0) * i as f32;
        let path = format!("setup.step{}", i + 1);
        css::boxed(
            painter,
            &path,
            f.rect(x, steps_top, col, step_h),
            Look::fill(CARD).border(1.0, LINE_2).radius(st::R),
        );
        let (cx, mut cy) = (x + 1.0 + pad, steps_top + 1.0 + pad);
        let n_colour = if s.done { FG_3 } else { CYAN };
        let n = css::text_block(
            painter,
            &format!("{path}.n"),
            f.at(cx, cy),
            inner,
            &format!("STEP {}", i + 1),
            &n_ty,
            n_colour,
        );
        cy = f.local(n.max).y + 8.0;
        let t = css::draw_text(painter, f.at(cx, cy), &s.title, &h4, FG);
        let mut title_h = t.height();
        if s.done {
            title_h = title_h.max(css::draw_text(painter, pos2(t.max.x, t.min.y), " ✓", &h4, CYAN).height());
        }
        let block = Rect::from_min_size(t.min, vec2(inner, title_h));
        css::record(&ctx, css::Element::text(&format!("{path}.h4"), block, &s.title, &h4, FG));
        cy += title_h + title_gap;
        if !f.small {
            let block = Block { at: f.at(cx, cy), width: inner, max_lines: None };
            cy = f.local(css::paragraph(painter, &format!("{path}.p"), block, &s.text, &p, FG_2).max).y + 14.0;
        }
        let (_, clicked) = button(ui, painter, f, &format!("{path}.btn"), pos2(cx, cy), &s.button, s.ghost);
        if clicked && let Some(intent) = s.intent {
            out.push(intent);
        }
    }
    area(&ctx, "setup.steps", f.rect(LEFT, steps_top, width, step_h));
    area(&ctx, "setup", f.rect(LEFT, top, width, steps_top + step_h - top));
}

// PORT(choice): title update 3.02's step in the setup's look (round tuauto1; the approved mockup has no such step): the
// gold micro label "Before you play", the heading Geist 28/400 (`.small` 22) 6 below, the text 14/1.5 --fg-2 at most
// 600 wide (`.small` the setup's 840), the note (a failure's exact reason, an install's report) mono 12/1.5 --fg-3 at
// most four lines 8 below, the fallback's two `.btn`s 16 below, 12 apart. The console had no launcher.
const NOTE_LINES: usize = 4;

fn update_step(ui: &mut Ui, painter: &Painter, f: &Frame, note: Option<&str>, out: &mut Vec<Intent>) {
    use crate::tu_words as w;
    let ctx = painter.ctx().clone();
    let top = f_top(f) + if f.small { NEWS_TOP_SMALL } else { NEWS_TOP };
    let width = if f.small { SETUP_W_SMALL } else { SETUP_W };
    let label = css::text_block(painter, "tustep.label", f.at(LEFT, top), width, "Before you play", &LABEL, GOLD);
    let h2 = Type::sans(400, if f.small { 22.0 } else { 28.0 });
    let head = css::text_block(painter, "tustep.h2", pos2(label.min.x, label.max.y + 6.0), width, w::HEADING, &h2, FG);
    let intro = Type::sans(400, 14.0).line(21.0);
    let block = Block {
        at: f.at(LEFT, f.local(head.max).y + 4.0),
        width: if f.small { width } else { 600.0 },
        max_lines: None,
    };
    let mut y = f.local(css::paragraph(painter, "tustep.intro", block, w::INTRO, &intro, FG_2).max).y;
    if let Some(note) = note {
        let mono = Type::mono(400, 12.0).line(18.0);
        let block = Block { at: f.at(LEFT, y + 8.0), width, max_lines: Some(NOTE_LINES) };
        y = f.local(css::paragraph(painter, "tustep.note", block, note, &mono, FG_3).max).y;
    }
    let (file, clicked) = button(ui, painter, f, "tustep.file", pos2(LEFT, y + 16.0), w::FROM_FILE, false);
    if clicked {
        out.push(Intent::InstallTuFile);
    }
    let at = pos2(f.local(file.max).x + 12.0, y + 16.0);
    let (folder, clicked) = button(ui, painter, f, "tustep.folder", at, w::FROM_FOLDER, false);
    if clicked {
        out.push(Intent::InstallTuFolder);
    }
    area(&ctx, "tustep", f.rect(LEFT, top, width, f.local(folder.max).y - top));
}

// PORT(choice): the play block of the approved mockup, styles.css: `.channel` 40 high, 8 above the row (padding 0 12,
// --line-2, r 6, the card's fill; the name a `<b>` 700 14, the version mono 13 --fg-2 8 to its right, ▾ --fg-3 at
// the right; a test channel's border rgba(242,193,78,.5) and its name gold 500); `.play` 56 high, r 6, Geist 600 17
// with .06em letter spacing, the icon 16 px 10 left of the label (`.progress`: --surface-2, the label --fg-strong, the
// border rgba(92,210,242,.5), the fill rgba(92,210,242,.32); `.outline`: no fill, cyan label); the gear 56 × 56 8 to
// its right (its 20 px icon --fg-2, stroke 1.7; the pause's 2.2); `.sub` 8 below, 13/1.45 --fg-2, links cyan
// (`.notice`: padding 10 14, rgba(242,193,78,.35) border with a 3 px gold left one, r 6, --gold-soft, its lead 600
// gold, its text --fg); `.status` 8 below, mono 12 --fg-3, the 7 px dot (cyan, gold for a warning) 8 left of it;
// `.pad .focus`: a 2 px cyan outline 2 px out; the progress fill's width moves over 600 ms with the ease (`.play
// .fill`). The console had no launcher.
const CHANNEL_H: f32 = 40.0;
const PROGRESS_S: f32 = 0.6;
const ROW_H: f32 = 56.0;
const SUB: Type = Type::sans(400, 13.0);
const SUB_LINE: f32 = 18.85;
// PORT(choice): the gold notice beside the play row, not under it: the user's change to the approved mockup of
// 2026-12-18 ("yes looks fine", over a copy of the mockup with `.sub:has(.notice) { position: absolute; left: calc(100%
// + 16px); top: 48px; height: 56px; width: 382px; display: flex; align-items: center }`): 16 right of the play block,
// centred on the 56 px row, 382 wide so that its right edge meets the news column's (56 + 420 + 16 + 330 = 822), at
// both window sizes; the play block keeps its place, so the news stays clear of it. The grey lines stay under the
// button. The console had no launcher.
const NOTICE_GAP: f32 = 16.0;
const NOTICE_W: f32 = CARD_W + GAP + RECENT_W - BLOCK_W - NOTICE_GAP;

fn pieces_color(view: &View) -> Color32 {
    if view.notice { FG } else { FG_2 }
}

fn pieces(view: &View) -> Vec<Piece<'_>> {
    let text = pieces_color(view);
    view.sub
        .iter()
        .map(|span| match span {
            Span::Text(t) => Piece { text: t, ty: SUB, color: text, path: None },
            Span::Bold(t) => Piece { text: t, ty: SUB.weight(600), color: GOLD, path: Some("playsub.b") },
            Span::Link(t, _) => Piece { text: t, ty: SUB, color: CYAN, path: Some("playsub.link") },
        })
        .collect()
}

fn play_block(
    ui: &mut Ui,
    painter: &Painter,
    f: &Frame,
    view: &View,
    ring: bool,
    out: &mut Vec<Intent>,
) -> (Rect, Rect) {
    let ctx = painter.ctx().clone();
    let status_ty = Type::mono(400, 12.0);
    let status_text = format!("{} · {} · {}", view.version, view.channel, view.status);
    let status_w = BLOCK_W - 7.0 - 8.0;
    let status_h = css::paragraph_height(&ctx, &status_text, &status_ty, status_w, None);
    let pieces = pieces(view);
    let sub_w = if view.notice { NOTICE_W - 3.0 - 1.0 - 28.0 } else { BLOCK_W };
    let sub_text_h = if pieces.is_empty() { 0.0 } else { css::rich_height(&ctx, &pieces, sub_w, SUB_LINE) };
    let sub_h = match (pieces.is_empty(), view.notice) {
        (true, _) => 0.0,
        (false, false) => sub_text_h,
        (false, true) => sub_text_h + 20.0 + 2.0,
    };
    let bottom = f.h() - super::frame::FOOTER_H - if f.small { BLOCK_BOTTOM_SMALL } else { BLOCK_BOTTOM };
    let below = if sub_h > 0.0 && !view.notice { 8.0 + sub_h } else { 0.0 };
    let height = CHANNEL_H + 8.0 + ROW_H + below + 8.0 + status_h;
    let top = bottom - height;
    area(&ctx, "playblock", f.rect(LEFT, top, BLOCK_W, height));

    let test = view.channel != "Release";
    let channel = f.rect(LEFT, top, BLOCK_W, CHANNEL_H);
    let line = if test { st::TEST_CHANNEL_LINE } else { LINE_2 };
    css::boxed(painter, "channel", channel, Look::fill(CARD).border(1.0, line).radius(st::R_SM));
    let name_ty = if test { Type::sans(500, 14.0) } else { Type::sans(700, 14.0) };
    let row_top = top + (CHANNEL_H - 18.0) / 2.0;
    let name = css::text(
        painter,
        "channel.name",
        f.at(LEFT + 13.0, row_top),
        &view.channel,
        &name_ty,
        if test { GOLD } else { FG },
    );
    let ver_ty = Type::mono(400, 13.0);
    let ver = css::text(painter, "channel.ver", pos2(name.max.x + 8.0, name.min.y + 1.0), &view.version, &ver_ty, FG_2);
    area(&ctx, "channel.span", Rect::from_min_max(name.min, pos2(ver.max.x, name.max.y)));
    let caret_ty = Type::sans(400, 14.0);
    let caret_w = css::width(&ctx, "▾", &caret_ty);
    css::text(painter, "channel.caret", f.at(LEFT + BLOCK_W - 13.0 - caret_w, row_top), "▾", &caret_ty, FG_3);
    if target(ui, "channel", channel).clicked() {
        out.push(Intent::Channel);
    }

    let row = top + CHANNEL_H + 8.0;
    let play = f.rect(LEFT, row, BLOCK_W - ROW_H - 8.0, ROW_H);
    let response = target(ui, "play button", play);
    if response.clicked() {
        out.push(Intent::PlayButton);
    }
    let (fill, border, label) = match view.fill {
        Fill::Solid => (CYAN, CYAN, st::CYAN_INK),
        Fill::Progress(_) => (st::SURFACE_2, st::PROGRESS_LINE, FG_STRONG),
        Fill::Outline => (Color32::TRANSPARENT, CYAN, CYAN),
    };
    let look = Look::fill(fill).border(1.0, border).radius(st::R_SM);
    let h = st::transition(&ctx, response.id.with("hover"), super::settings::controls::lit(&response));
    let (fill, border, label) = match view.fill {
        Fill::Solid => (st::mix(CYAN, st::CYAN_HOVER, h), border, label),
        Fill::Progress(_) => (fill, st::mix(border, CYAN, h), label),
        Fill::Outline => (fill, st::mix(CYAN, st::CYAN_HOVER, h), st::mix(CYAN, st::CYAN_HOVER, h)),
    };
    let s = pressed(ui, &response);
    let shown = scaled(play, s);
    let shown_fill = st::glide_color(&ctx, response.id.with("fill"), fill, st::TRANSITION_S);
    css::fill_box(painter, shown, Look { fill: shown_fill, radius: st::R_SM * s, ..look.border(1.0, border) });
    let progress = match view.fill {
        Fill::Progress(p) => p.clamp(0.0, 1.0),
        _ => 0.0,
    };
    let progress = st::glide(&ctx, response.id.with("progress"), progress, PROGRESS_S);
    if matches!(view.fill, Fill::Progress(_)) && progress > 0.0 {
        let inner = shown.shrink(s);
        progress_fill(painter, inner, inner.width() * progress, (st::R_SM - 1.0) * s);
    }
    let label_ty = Type::sans(600, 17.0).spacing(1.02);
    let label_w = css::width(&ctx, &view.label, &label_ty);
    let icon_w = if view.glyph == Glyph::None { 0.0 } else { 16.0 + 10.0 };
    let x = play.min.x + 1.0 + (play.width() - 2.0 - icon_w - label_w) / 2.0;
    let icon = match view.glyph {
        Glyph::None => None,
        Glyph::Play => Some(Icon::Play),
        Glyph::Download => Some(Icon::Download),
    };
    if let Some(icon) = icon {
        let r = Rect::from_min_size(pos2(x, play.min.y + 20.0), vec2(16.0, 16.0));
        vector::draw(painter, icon, Rect::from_min_size(scaled_pos(play, r.min, s), r.size() * s), label);
        area(&ctx, "playicon", r);
        vector::record(&ctx, icon, r, "playicon");
    }
    let label_h = css::line_height(&ctx, &view.label, &label_ty);
    let label_at = pos2(x + icon_w, play.min.y + 1.0 + (ROW_H - 2.0 - label_h) / 2.0);
    let shown_ty = Type { size: label_ty.size * s, spacing: label_ty.spacing * s, ..label_ty };
    css::draw_text(painter, scaled_pos(play, label_at, s), &view.label, &shown_ty, label);
    let label_rect = Rect::from_min_size(label_at, vec2(label_w, label_h));
    css::record(&ctx, css::Element::text("playlabel", label_rect, &view.label, &label_ty, label));
    css::record(&ctx, css::Element::area("playbtn", play).with_look(&look));
    if ring {
        super::nav::ring_around(painter, play, st::R_SM);
    }
    let gear = f.rect(LEFT + BLOCK_W - ROW_H, row, ROW_H, ROW_H);
    let gear_response = target(ui, "gear", gear);
    let h = st::transition(&ctx, gear_response.id.with("hover"), super::settings::controls::lit(&gear_response));
    let gear_look = Look::fill(CARD).border(1.0, LINE_2).radius(st::R_SM);
    let shown_look = Look::fill(st::mix(CARD, st::SURFACE_2, h)).border(1.0, st::mix(LINE_2, st::HOVER_LINE, h));
    css::fill_box(painter, gear, shown_look.radius(st::R_SM));
    css::record(&ctx, css::Element::area("gear", gear).with_look(&gear_look));
    let icon_rect = Rect::from_center_size(gear.center(), vec2(20.0, 20.0));
    vector::draw(painter, if view.pause { Icon::Pause } else { Icon::Gear }, icon_rect, st::mix(FG_2, FG, h));
    area(&ctx, "gear.svg", icon_rect);
    vector::record(&ctx, if view.pause { Icon::Pause } else { Icon::Gear }, icon_rect, "gear.svg");
    area(&ctx, "playrow", f.rect(LEFT, row, BLOCK_W, ROW_H));
    if gear_response.clicked() {
        out.push(Intent::Gear);
    }

    let mut y = row + ROW_H + 8.0;
    if sub_h > 0.0 {
        let (sub, at) = if view.notice {
            let holder = f.rect(LEFT + BLOCK_W + NOTICE_GAP, row, NOTICE_W, ROW_H);
            let rect = f.rect(LEFT + BLOCK_W + NOTICE_GAP, row + (ROW_H - sub_h) / 2.0, NOTICE_W, sub_h);
            notice(painter, rect, "playsub.notice.box");
            (holder, pos2(rect.min.x + 3.0 + 14.0, rect.min.y + 1.0 + 10.0))
        } else {
            let sub = f.rect(LEFT, y, BLOCK_W, sub_h);
            (sub, sub.min)
        };
        let block = Block { at, width: sub_w, max_lines: None };
        let (para, boxes) = css::rich(painter, block, &pieces, &SUB, SUB_LINE);
        let own: Vec<&str> = pieces.iter().filter(|p| p.path.is_none()).map(|p| p.text.trim()).collect();
        let own = own.into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
        let (holder, holder_rect) = if view.notice { ("playsub.span", para) } else { ("playsub", sub) };
        if view.notice {
            css::record(&ctx, css::Element::area("playsub", sub));
        }
        let ty = Type { line: Some(SUB_LINE), ..SUB };
        match own.is_empty() {
            true => css::record(&ctx, css::Element::area(holder, holder_rect)),
            false => css::record(&ctx, css::Element::text(holder, holder_rect, &own, &ty, pieces_color(view))),
        }
        for (span, rect) in view.sub.iter().zip(boxes) {
            if let (Span::Link(_, action), Some(rect)) = (span, rect) {
                let response = target(ui, &format!("link {action:?}"), rect);
                super::nav::radius(ui.ctx(), response.id, 0.0);
                if response.hovered() {
                    css::underline(painter, rect, &SUB, SUB_LINE, CYAN);
                }
                if response.clicked() {
                    out.push(Intent::Link(*action));
                }
            }
        }
        if !view.notice {
            y += sub_h + 8.0;
        }
    }

    let status = f.rect(LEFT, y, BLOCK_W, status_h);
    let dot = Rect::from_min_size(pos2(status.min.x, status.min.y + (status_h - 7.0) / 2.0), vec2(7.0, 7.0));
    let dot_look = Look::fill(if view.warn { GOLD } else { CYAN }).radius(3.5);
    css::boxed(painter, "status.dot", dot, dot_look);
    let block = Block { at: pos2(status.min.x + 15.0, status.min.y), width: status_w, max_lines: None };
    css::paragraph(painter, "status.text", block, &status_text, &status_ty, FG_3);
    area(&ctx, "status", status);
    (channel, gear)
}

fn progress_fill(painter: &Painter, inner: Rect, w: f32, r: f32) {
    let right = inner.min.x + w;
    let clipped: Vec<Pos2> = clip_right(&rounded(inner, r), right);
    if clipped.len() >= 3 {
        painter.add(egui::Shape::convex_polygon(clipped, st::PROGRESS_FILL, egui::Stroke::NONE));
    }
}

fn rounded(rect: Rect, r: f32) -> Vec<Pos2> {
    let r = r.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    let corners = [
        (pos2(rect.max.x - r, rect.min.y + r), -90.0f32),
        (pos2(rect.max.x - r, rect.max.y - r), 0.0),
        (pos2(rect.min.x + r, rect.max.y - r), 90.0),
        (pos2(rect.min.x + r, rect.min.y + r), 180.0),
    ];
    let mut out = Vec::with_capacity(4 * 17);
    for (c, start) in corners {
        for i in 0..=16 {
            let a = (start + 90.0 * i as f32 / 16.0).to_radians();
            out.push(pos2(c.x + r * a.cos(), c.y + r * a.sin()));
        }
    }
    out
}

fn clip_right(points: &[Pos2], x: f32) -> Vec<Pos2> {
    let mut out = Vec::with_capacity(points.len() + 2);
    for (i, &a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        let (ina, inb) = (a.x <= x, b.x <= x);
        if ina {
            out.push(a);
        }
        if ina != inb {
            let t = (x - a.x) / (b.x - a.x);
            out.push(pos2(x, a.y + (b.y - a.y) * t));
        }
    }
    out
}

pub(crate) fn notice(painter: &Painter, rect: Rect, path: &str) {
    let line = (1.0, st::NOTICE_LINE);
    let look = vector::Bordered { fill: st::GOLD_SOFT, sides: [line, line, line, (3.0, GOLD)], radius: st::R_SM };
    vector::bordered(painter, rect, look);
    let recorded = Look::fill(st::GOLD_SOFT).border(1.0, st::NOTICE_LINE).radius(st::R_SM);
    css::record(painter.ctx(), css::Element::area(path, rect).with_look(&recorded));
}
