use eframe::egui::{self, Id, Rect, Ui, pos2, vec2};
use ssx_modindex::ProjectType;

use super::parts::{self, CardText, ListState};
use crate::app::Launcher;
use crate::mods_browse::InstalledState;
use crate::mods_entries::{self, Entry, View, fmt_count};
use crate::ui::content::{self, Empty};
use crate::ui::css;
use crate::ui::nav;
use crate::ui::parts::{self as page_parts, Picture, RowText};
use crate::ui::settings::controls;
use crate::ui::settings::layout;
use crate::ui::settings::page as side;
use crate::ui::settings::table::Button;
use crate::ui::style::{FG_2, FG_3};

pub(super) enum Pick {
    Kind(Option<ProjectType>),
    Contains(ssx_modindex::Contains),
    More,
    Online(Option<ssx_modindex::Online>),
    Without(ssx_modindex::Need),
    Category(ssx_modindex::Category),
    Open(bool),
}

// PORT(choice): the browser's list laid out as the approved mockup's Settings page (styles.css `.side`, `.sbody`): the
// sidebar 208 wide with the search box pinned at its top (its placeholder "Search mods" and so on, no shortcut: the
// browser has none), the types and each filter group under a `.label` and each option a `.nav` (a chosen one as the
// open section, --surface-2 with the cyan bar) with its count; "Show N more" a `.link` in a `.nav`'s place; the On
// servers note in a `.set`'s description type (13 px / 18.2 --fg-3) 10 in; the results 240 from the sidebar's left
// edge. The mockup has no Browse page. The console had no launcher.
const NOTE_IN: f32 = 10.0;

impl Launcher {
    pub(super) fn browse_list(&mut self, ui: &mut Ui, rect: Rect) {
        self.browse.refresh_list();
        let side = SideView {
            counts: self.browse.counts(),
            types: self.browse.type_counts(),
            query: self.browse.list.query.clone(),
            kind: self.browse.list.kind,
            show_more: self.browse.list.show_more,
        };
        let pages = self.browse.page_count();
        let found = ResultsView {
            total: self.browse.hit_count(),
            pages,
            page: self.browse.list.page.clamp(1, pages.max(1)),
            noun: self.browse.list.noun(),
            sort: self.browse.list.sort(),
            view: self.browse.list.view,
            filtered: self.browse.list.query.filtered(),
            listed: !self.browse.entries().is_empty(),
            shown: self.browse.page_hits().into_iter().filter_map(|i| self.shown(i)).collect(),
        };
        let mut q = side.query.q.clone();
        let mut sort_list = ListState { open: self.browse.sort_menu, opened: self.browse.sort_menu_opened };
        let (pick, asked) = list_page(ui, rect, (&side, &mut q), &found, &mut sort_list);
        self.browse.sort_id = Some(Id::new(SORT_ID));
        self.browse.sort_menu = sort_list.open;
        self.browse.sort_menu_opened = sort_list.opened;
        for s in &found.shown {
            let media = match found.view {
                View::List => s.entry.icon.clone(),
                View::Gallery => s.entry.thumb.clone().or_else(|| s.entry.icon.clone()),
            };
            if let Some(media) = media {
                self.browse.want_picture(&media);
            }
        }
        let list = &mut self.browse.list;
        if q != side.query.q {
            list.set_q(q);
        }
        match pick {
            Some(Pick::Kind(k)) => list.set_kind(k),
            Some(Pick::Contains(c)) => list.toggle_contains(c),
            Some(Pick::More) => list.toggle_more(),
            Some(Pick::Online(o)) => list.set_online(o),
            Some(Pick::Without(n)) => list.toggle_without(n),
            Some(Pick::Category(c)) => list.toggle_category(c),
            Some(Pick::Open(on)) => list.set_open(on),
            None => {}
        }
        if asked.clear {
            list.clear_filters();
        }
        if let Some(s) = asked.sort {
            list.set_sort(Some(s));
        }
        if let Some(view) = asked.view {
            list.set_view(view);
        }
        if let Some(page) = asked.page {
            list.set_page(page);
        }
        if let Some((name, version)) = asked.install {
            self.install_from_page(&name, &version);
        }
        if let Some(name) = asked.open {
            self.browse.open_project(&name);
        }
    }
}

pub(super) fn list_page(
    ui: &mut Ui,
    rect: Rect,
    (side, q): (&SideView, &mut String),
    found: &ResultsView,
    sort_list: &mut ListState,
) -> (Option<Pick>, Asked) {
    let side_rect = Rect::from_min_size(rect.min, vec2(side::SIDE_W, rect.height()));
    let body = Rect::from_min_max(pos2(rect.min.x + side::BODY_FROM_SIDE, rect.min.y), rect.max);
    let (pick, inner_w) = side_list(ui, side_rect, side);
    let r = Rect::from_min_size(rect.min, vec2(inner_w, side::SEARCH_H));
    search(ui, r, side_rect, q, &found.noun);
    (pick, results(ui, body, found, sort_list))
}

pub(super) struct SideView {
    pub counts: mods_entries::Counts,
    pub types: Vec<(Option<ProjectType>, usize)>,
    pub query: mods_entries::Query,
    pub kind: Option<ProjectType>,
    pub show_more: bool,
}

pub(super) fn side_list(ui: &mut Ui, rect: Rect, v: &SideView) -> (Option<Pick>, f32) {
    let SideView { counts, types, query, kind, show_more } = v;
    let (kind, show_more) = (*kind, *show_more);
    let mut pick = None;
    let mut inner_w = rect.width();
    {
        crate::ui::panel::flow(ui, "mods side", rect, |ui, origin, width| {
            inner_w = width;
            let mut y = origin.y + side::SEARCH_H;
            let group = |ui: &mut Ui, y: &mut f32, label: &str| {
                *y += side::SEARCH_BELOW.max(side::LABEL_TOP);
                *y += side::side_label(ui.painter(), pos2(origin.x, *y), width, label) + side::LABEL_BELOW;
            };
            let nav = |ui: &mut Ui, y: &mut f32, id: Id, label: &str, on: bool, count: Option<usize>| {
                let r = Rect::from_min_size(pos2(origin.x, *y), vec2(width, side::NAV_H));
                *y += side::NAV_H;
                parts::side_nav(ui, id, r, label, on, count)
            };
            group(ui, &mut y, "Type");
            for (k, n) in types {
                let label = k.map_or("All", |t| mods_entries::type_info(t).1);
                let response = nav(ui, &mut y, Id::new(("mods type", *k)), label, *k == kind, Some(*n));
                if response.clicked() && *k != kind {
                    pick = Some(Pick::Kind(*k));
                }
            }
            if !counts.contains.is_empty() {
                group(ui, &mut y, "Contains");
                let shown =
                    if show_more { counts.contains.len() } else { counts.contains.len().min(mods_entries::SHORT) };
                for o in counts.contains.iter().take(shown) {
                    let label = option_label(mods_entries::contains_options(), o.value);
                    let id = Id::new(("mods contains", o.value.as_str()));
                    if nav(ui, &mut y, id, label, query.contains.contains(&o.value), Some(o.count)).clicked() {
                        pick = Some(Pick::Contains(o.value));
                    }
                }
                let more = counts.contains.len().saturating_sub(mods_entries::SHORT);
                if more > 0 {
                    let words = if show_more { "Show fewer".to_owned() } else { format!("Show {more} more") };
                    let line = css::line_height(ui.ctx(), &words, &parts::LINK);
                    let at = pos2(origin.x + side::NAV_PAD, y + (side::NAV_H - line) / 2.0);
                    if parts::link(ui, "side.more", at, &words).1 {
                        pick = Some(Pick::More);
                    }
                    y += side::NAV_H;
                }
            }
            group(ui, &mut y, "On servers");
            let any = query.online.is_none();
            if nav(ui, &mut y, Id::new("mods online any"), "Any", any, None).clicked() && !any {
                pick = Some(Pick::Online(None));
            }
            for o in &counts.online {
                let label = option_label(mods_entries::online_options(), o.value);
                let on = query.online == Some(o.value);
                if nav(ui, &mut y, Id::new(("mods online", o.value.as_str())), label, on, Some(o.count)).clicked()
                    && !on
                {
                    pick = Some(Pick::Online(Some(o.value)));
                }
            }
            let note = "Servers that keep players' mods to their looks switch off what changes the ride.";
            let block = css::Block { at: pos2(origin.x + NOTE_IN, y), width: width - NOTE_IN, max_lines: None };
            y = css::paragraph(ui.painter(), "side.note", block, note, &layout::DESC, FG_3).max.y;
            group(ui, &mut y, "Leave out mods with");
            for o in &counts.without {
                let label = option_label(mods_entries::need_options(), o.value);
                let on = query.without.contains(&o.value);
                if nav(ui, &mut y, Id::new(("mods without", o.value.as_str())), label, on, Some(o.count)).clicked() {
                    pick = Some(Pick::Without(o.value));
                }
            }
            if !counts.categories.is_empty() {
                group(ui, &mut y, "Category");
                for o in &counts.categories {
                    let label = option_label(mods_entries::category_options(), o.value);
                    let on = query.categories.contains(&o.value);
                    let id = Id::new(("mods category", o.value.as_str()));
                    if nav(ui, &mut y, id, label, on, Some(o.count)).clicked() {
                        pick = Some(Pick::Category(o.value));
                    }
                }
            }
            group(ui, &mut y, "Licence");
            let id = Id::new("mods open licence");
            if nav(ui, &mut y, id, "Open licence only", query.open, Some(counts.open)).clicked() {
                pick = Some(Pick::Open(!query.open));
            }
            y - origin.y
        });
    }
    (pick, inner_w)
}

fn option_label<T: PartialEq>(options: Vec<(T, &'static str)>, value: T) -> &'static str {
    options.into_iter().find(|(v, _)| *v == value).map_or("", |(_, l)| l)
}

pub(super) fn search(ui: &mut Ui, r: Rect, side_rect: Rect, q: &mut String, noun: &str) {
    let ctx = ui.ctx().clone();
    let id = Id::new("mods-search");
    let focused = ctx.memory(|m| m.has_focus(id));
    let input = side::search_frame(ui, r, side_rect, focused, None);
    let box_sense = egui::Sense::CLICK;
    let rest = ui.interact(r, id.with("box"), box_sense).on_hover_cursor(egui::CursorIcon::Text);
    if rest.clicked() {
        ctx.memory_mut(|m| m.request_focus(id));
    }
    let out = side::search_input(ui, id, input, q, &format!("Search {noun}"));
    nav::single_line(&ctx, out.response.id);
    let (at_start, at_end) = caret_edges(&ctx, out.response.id, q.chars().count());
    nav::field_caret(&ctx, out.response.id, at_start, at_end);
}

pub(super) struct Shown {
    pub entry: Entry,
    pub picture: Option<Picture>,
    pub state: InstalledState,
    pub action: Option<(Button, String)>,
}

#[derive(Default)]
pub(super) struct Asked {
    pub open: Option<String>,
    pub install: Option<(String, String)>,
    pub page: Option<usize>,
    pub sort: Option<mods_entries::Sort>,
    pub view: Option<View>,
    pub clear: bool,
}

// PORT(choice): the results' head as a `.panel > p` line (13 px / 1.5, --fg-2: "1–20 of 27, most downloaded first",
// with "Clear all" a `.link` 10 after it while anything narrows the list) and at its right the sort's `.select` and the
// view's `.seg`, 8 apart, the line 14 above the list (the content page's lines); when they do not fit beside it, the
// controls go on a line of their own under it. A row is the Content list's `.row` (the picture in its `.tile`, the
// title, "by …", the version, the type line with what it contains, how it behaves on servers and its downloads) with
// its install or update as a `.btn` in the switch's place. The mockup has no Browse page. The console had no launcher.
const HEAD_GAP: f32 = 10.0;
const CONTROL_GAP: f32 = 8.0;
const BELOW: f32 = 14.0;

impl Launcher {
    fn shown(&self, at: usize) -> Option<Shown> {
        let entry = self.browse.entries().get(at)?.clone();
        let media = match self.browse.list.view {
            View::List => entry.icon.clone(),
            View::Gallery => entry.thumb.clone().or_else(|| entry.icon.clone()),
        };
        let picture = media.as_ref().and_then(|m| {
            let texture = self.browse.textures.handle(&m.file)?.id();
            Some(Picture { texture, size: vec2(m.width as f32, m.height as f32) })
        });
        let project = self.browse.index().and_then(|i| i.project(&entry.name));
        let state = project.map_or(InstalledState::No, |p| self.browse.installed_state(&self.mods, p));
        let action =
            project.and_then(|p| self.primary_action(p)).map(|a| (Button::new(a.label).enabled(a.enabled), a.version));
        Some(Shown { entry, picture, state, action })
    }
}

fn count_line(page: usize, total: usize, order: &str) -> String {
    let from = (page - 1) * mods_entries::PAGE_SIZE + 1;
    let to = (from + mods_entries::PAGE_SIZE - 1).min(total);
    format!("{from}\u{2013}{to} of {}, {order}", fmt_count(total as u64))
}

fn rest_of(entry: &Entry) -> String {
    let mut tags = mods_entries::tags(entry, 3);
    if entry.kind != ProjectType::Mod && !tags.is_empty() {
        tags.remove(0);
    }
    tags.push(format!("{} downloads", fmt_count(entry.downloads)));
    tags.iter().map(|t| format!(" \u{b7} {t}")).collect()
}

fn state_words(state: &InstalledState) -> (String, bool) {
    match state {
        InstalledState::No => (String::new(), false),
        InstalledState::Version(v) => (format!("Installed {}", parts::line(v, 64)), false),
        InstalledState::Update(v) => (format!("Update {}", parts::line(v, 64)), true),
    }
}

const SORT_ID: &str = "mods sort";

pub(super) struct ResultsView {
    pub total: usize,
    pub pages: usize,
    pub page: usize,
    pub noun: String,
    pub sort: mods_entries::Sort,
    pub view: View,
    pub filtered: bool,
    pub listed: bool,
    pub shown: Vec<Shown>,
}

pub(super) fn results(ui: &mut Ui, rect: Rect, v: &ResultsView, sort_list: &mut ListState) -> Asked {
    let ResultsView { total, pages, page, noun, sort, view, filtered, listed, shown } = v;
    let (total, pages, page, sort, view, filtered, listed) = (*total, *pages, *page, *sort, *view, *filtered, *listed);
    let mut asked = Asked::default();
    {
        crate::ui::panel::flow(ui, "mods results", rect, |ui, origin, width| {
            let ctx = ui.ctx().clone();
            if total == 0 {
                let text = if listed { format!("No {noun} match.") } else { format!("No {noun} are listed yet.") };
                let buttons = if listed { vec![Button::new("Clear the search and filters")] } else { Vec::new() };
                let (h, clicked) = content::empty_list(ui, "mods empty", origin, width, &Empty { text, buttons });
                asked.clear = clicked.is_some();
                return h;
            }
            let sorts: Vec<String> = mods_entries::Sort::ALL.iter().map(|s| s.label().to_owned()).collect();
            let views = ["List", "Gallery"];
            let select = parts::select_size(&ctx, sort.label());
            let controls_w = select.x + CONTROL_GAP + parts::seg_w(&ctx, &views);
            let line = count_line(page, total, sort.order());
            let clear_w = if filtered { HEAD_GAP + css::width(&ctx, "Clear all", &parts::LINK) } else { 0.0 };
            let text_w = css::width(&ctx, &line, &parts::P) + clear_w;
            let row_h = select.y.max(controls::height(
                &ctx,
                &crate::ui::settings::table::Control::Segments { options: Vec::new(), on: None },
            ));
            let beside = text_w + HEAD_GAP + controls_w <= width;
            let text_top = origin.y + if beside { (row_h - parts::P.line_height()) / 2.0 } else { 0.0 };
            let text = css::text(ui.painter(), "results.count", pos2(origin.x, text_top), &line, &parts::P, FG_2);
            if filtered && parts::link(ui, "results.clear", pos2(text.max.x + HEAD_GAP, text_top), "Clear all").1 {
                asked.clear = true;
            }
            let controls_top = if beside { origin.y } else { text.max.y + CONTROL_GAP };
            let x = origin.x + width - controls_w;
            let on = mods_entries::Sort::ALL.iter().position(|s| *s == sort);
            let id = Id::new(SORT_ID);
            if let Some(i) = parts::select(ui, id, pos2(x, controls_top), (sort.label(), &sorts, on), sort_list) {
                asked.sort = mods_entries::Sort::ALL.get(i).copied();
            }
            let at = pos2(x + select.x + CONTROL_GAP, controls_top + (row_h - select.y) / 2.0);
            let on = Some(if view == View::List { 0 } else { 1 });
            if let Some(i) = parts::seg(ui, Id::new("mods view"), at, &views, on) {
                asked.view = Some(if i == 0 { View::List } else { View::Gallery });
            }
            let mut y = controls_top + row_h + BELOW;
            y += match view {
                View::List => rows(ui, pos2(origin.x, y), width, shown, &mut asked),
                View::Gallery => cards(ui, pos2(origin.x, y), width, shown, &mut asked),
            };
            if pages > 1 {
                y += parts::PAGER_TOP;
                asked.page = parts::pager(ui, pos2(origin.x, y), page, pages);
                y += controls::BTN_H;
            }
            y - origin.y
        });
    }
    asked
}

fn rows(ui: &mut Ui, at: egui::Pos2, width: f32, shown: &[Shown], asked: &mut Asked) -> f32 {
    let ctx = ui.ctx().clone();
    let words: Vec<RowWords> = shown.iter().map(RowWords::of).collect();
    let texts: Vec<RowText<'_>> = shown.iter().zip(&words).map(|(s, w)| w.text(s)).collect();
    let h = content::rows_h(&ctx, width, &texts);
    page_parts::rows_box(ui.painter(), at, width, h - 2.0);
    let mut y = at.y + 1.0;
    for (i, (s, text)) in shown.iter().zip(&texts).enumerate() {
        let row_h = page_parts::row_h(&ctx, i == 0, width - 2.0, text);
        let rect = Rect::from_min_size(pos2(at.x + 1.0, y), vec2(width - 2.0, row_h));
        let out = page_parts::row(ui, Id::new(("mod-row", s.entry.name.as_str())), rect, i == 0, text);
        if out.opened {
            asked.open = Some(s.entry.name.clone());
        }
        if out.action
            && let Some((_, version)) = &s.action
        {
            asked.install = Some((s.entry.name.clone(), version.clone()));
        }
        y += row_h;
    }
    h
}

struct RowWords {
    title: String,
    by: String,
    version: String,
    tile: String,
    rest: String,
}

impl RowWords {
    fn of(s: &Shown) -> Self {
        let title = parts::line(&s.entry.title, 256);
        RowWords {
            by: format!("by {}", parts::line(&mods_entries::by_line(&s.entry.authors), 256)),
            version: parts::line(&s.entry.version, 64),
            tile: crate::content_screen::tile(&title),
            rest: parts::line(&rest_of(&s.entry), 512),
            title,
        }
    }

    fn text<'a>(&'a self, s: &'a Shown) -> RowText<'a> {
        RowText {
            tile: &self.tile,
            picture: s.picture,
            title: &self.title,
            by: &self.by,
            version: &self.version,
            ty: mods_entries::type_info(s.entry.kind).0,
            rest: &self.rest,
            warn: "",
            switch: None,
            enabled: true,
            action: s.action.as_ref().map(|(b, _)| b),
            more: false,
            open: true,
        }
    }
}

fn cards(ui: &mut Ui, at: egui::Pos2, width: f32, shown: &[Shown], asked: &mut Asked) -> f32 {
    let ctx = ui.ctx().clone();
    let across = (((width + parts::CARD_GAP) / (parts::CARD_W + parts::CARD_GAP)).floor() as usize).max(1);
    let mut y = at.y;
    for line in shown.chunks(across) {
        let mut line_h: f32 = 0.0;
        for (i, s) in line.iter().enumerate() {
            let title = parts::line(&s.entry.title, 256);
            let summary = parts::line(&s.entry.summary, 400);
            let tile = crate::content_screen::tile(&title);
            let (state, update) = state_words(&s.state);
            let c = CardText {
                kind: mods_entries::type_info(s.entry.kind).0,
                state: &state,
                update,
                title: &title,
                summary: &summary,
                picture: s.picture,
                tile: &tile,
            };
            let x = at.x + i as f32 * (parts::CARD_W + parts::CARD_GAP);
            if parts::card(ui, Id::new(("mod-card", s.entry.name.as_str())), pos2(x, y), &c) {
                asked.open = Some(s.entry.name.clone());
            }
            line_h = line_h.max(parts::card_h(&ctx, &c));
        }
        y += line_h + parts::CARD_GAP;
    }
    (y - at.y - parts::CARD_GAP).max(0.0)
}

fn caret_edges(ctx: &egui::Context, id: egui::Id, chars: usize) -> (bool, bool) {
    let Some(state) = egui::text_edit::TextEditState::load(ctx, id) else { return (false, false) };
    let Some(range) = state.cursor.char_range() else { return (false, false) };
    if range.primary.index.0 != range.secondary.index.0 {
        return (false, false);
    }
    let at = range.primary.index.0;
    (at == 0, at == chars)
}
