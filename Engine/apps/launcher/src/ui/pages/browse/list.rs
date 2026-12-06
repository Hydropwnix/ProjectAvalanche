use eframe::egui::{self, Align, Layout, RichText, Ui, vec2};

use super::parts;
use crate::app::Launcher;
use crate::mods_browse::InstalledState;
use crate::mods_entries::{self, View, fmt_count};
use crate::ui::nav;
use crate::ui::theme;
use crate::ui::widgets;

use super::parts::Mark;

impl Launcher {
    pub(super) fn browse_list(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.browse.refresh_list();
        let counts = self.browse.type_counts();
        let focus = self.browse.focus_kind.take();
        if let Some(kind) = parts::type_tabs(ui, self.browse.list.kind, &counts, focus) {
            self.browse.list.set_kind(kind);
        }
        if let Some(note) = self.browse.site_note().map(str::to_string) {
            widgets::note(ui, &format!("The mods' READMEs and release notes are not shown: {note}"));
        }
        ui.add_space(2.0);
        let filters_w = 210.0;
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(filters_w, 0.0), Layout::top_down(Align::Min), |ui| {
                self.browse_filters(ui);
            });
            ui.add_space(20.0);
            ui.vertical(|ui| {
                self.browse_bar(ui);
                if let Some(page) = self.browse_results(ui) {
                    self.browse.list.set_page(page);
                }
            });
        });
        let _ = ctx;
    }

    fn browse_filters(&mut self, ui: &mut Ui) {
        let counts = self.browse.counts();
        let query = self.browse.list.query.clone();
        let mut clear = false;
        ui.horizontal(|ui| {
            parts::group_heading(ui, "Filters");
            if query.filtered() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if parts::inline_button(ui, "Clear all") {
                        clear = true;
                    }
                });
            }
        });
        if clear {
            self.browse.list.clear_filters();
        }
        if !counts.contains.is_empty() {
            parts::group_heading(ui, "Contains");
            let more = counts.contains.len().saturating_sub(mods_entries::SHORT);
            let shown = if self.browse.list.show_more {
                counts.contains.len()
            } else {
                counts.contains.len().min(mods_entries::SHORT)
            };
            for option in counts.contains.iter().take(shown) {
                let on = query.contains.contains(&option.value);
                let label = mods_entries::contains_options()
                    .into_iter()
                    .find(|(c, _)| *c == option.value)
                    .map(|(_, l)| l)
                    .unwrap_or("");
                let id = ui.id().with(("contains", option.value.as_str()));
                if parts::option(ui, id, label, option.count, on, false, option.count == 0 && !on) {
                    self.browse.list.toggle_contains(option.value);
                }
            }
            if more > 0 {
                let label =
                    if self.browse.list.show_more { "Show fewer".to_string() } else { format!("Show {more} more") };
                if parts::inline_button(ui, &label) {
                    self.browse.list.toggle_more();
                }
            }
        }
        parts::group_heading(ui, "On servers");
        let any = query.online.is_none();
        if parts::option(ui, ui.id().with("online-any"), "Any", 1, any, true, false) && !any {
            self.browse.list.set_online(None);
        }
        for option in &counts.online {
            let on = query.online == Some(option.value);
            let label = mods_entries::online_options()
                .into_iter()
                .find(|(o, _)| *o == option.value)
                .map(|(_, l)| l)
                .unwrap_or("");
            if parts::option(
                ui,
                ui.id().with(("online", option.value.as_str())),
                label,
                option.count,
                on,
                true,
                option.count == 0 && !on,
            ) {
                self.browse.list.set_online(Some(option.value));
            }
        }
        parts::hint(ui, "Servers that keep players' mods to their looks switch off what changes the ride.");
        parts::group_heading(ui, "Leave out mods with");
        for option in &counts.without {
            let on = query.without.contains(&option.value);
            let label = mods_entries::need_options()
                .into_iter()
                .find(|(n, _)| *n == option.value)
                .map(|(_, l)| l)
                .unwrap_or("");
            if parts::option(
                ui,
                ui.id().with(("without", option.value.as_str())),
                label,
                option.count,
                on,
                false,
                option.count == 0 && !on,
            ) {
                self.browse.list.toggle_without(option.value);
            }
        }
        if !counts.categories.is_empty() {
            parts::group_heading(ui, "Category");
            for option in &counts.categories {
                let on = query.categories.contains(&option.value);
                let label = mods_entries::category_options()
                    .into_iter()
                    .find(|(c, _)| *c == option.value)
                    .map(|(_, l)| l)
                    .unwrap_or("");
                if parts::option(
                    ui,
                    ui.id().with(("category", option.value.as_str())),
                    label,
                    option.count,
                    on,
                    false,
                    option.count == 0 && !on,
                ) {
                    self.browse.list.toggle_category(option.value);
                }
            }
        }
        parts::group_heading(ui, "Licence");
        if parts::option(
            ui,
            ui.id().with("open"),
            "Open licence only",
            counts.open,
            query.open,
            false,
            counts.open == 0 && !query.open,
        ) {
            self.browse.list.set_open(!query.open);
        }
    }

    fn browse_bar(&mut self, ui: &mut Ui) {
        let width = ui.available_width();
        ui.horizontal(|ui| {
            let noun = self.browse.list.noun();
            let mut q = self.browse.list.query.q.clone();
            let field_w = (width - 430.0).max(200.0);
            let (rect, _) = ui.allocate_exact_size(vec2(field_w, 32.0), egui::Sense::hover());
            let ppp = ui.pixels_per_point();
            let snap = |v: f32| (v * ppp).round() / ppp;
            let boxed = eframe::egui::Rect::from_min_max(
                eframe::egui::pos2(snap(rect.left()), snap(rect.top())),
                eframe::egui::pos2(snap(rect.right()), snap(rect.bottom())),
            );
            let points = crate::ui::shapes::chamfered(boxed, crate::ui::shapes::Cut::default());
            crate::ui::shapes::fill(ui.painter(), &points, theme::W_REST);
            crate::ui::shapes::outline(ui.painter(), &points, 1.0 / ppp, theme::LINE);
            parts::mark(
                ui.painter(),
                Mark::Search,
                eframe::egui::Rect::from_min_size(
                    eframe::egui::pos2(boxed.left() + 12.0, boxed.center().y - 8.0),
                    vec2(16.0, 16.0),
                ),
                theme::TEXT_DIM,
            );
            let edit_rect = eframe::egui::Rect::from_min_max(boxed.min + vec2(36.0, 4.0), boxed.max - vec2(8.0, 4.0));
            let tagged = format!("Search {noun}");
            let edit = egui::TextEdit::singleline(&mut q)
                .id(ui.id().with("mods-search"))
                .frame(egui::Frame::NONE)
                .vertical_align(Align::Center)
                .hint_text(RichText::new(tagged).color(theme::TEXT_DIM))
                .font(crate::ui::theme::Face::Text.id(crate::ui::theme::size::WIDGET))
                .text_color(theme::TEXT)
                .char_limit(100);
            let mut field_ui = ui.new_child(egui::UiBuilder::new().max_rect(edit_rect));
            let response = field_ui.add_sized(edit_rect.size(), edit);
            nav::single_line(ui.ctx(), response.id);
            let (at_start, at_end) = caret_edges(ui.ctx(), response.id, q.chars().count());
            nav::field_caret(ui.ctx(), response.id, at_start, at_end);
            if response.has_focus() {
                parts::focus_frame(ui, boxed, &response);
            }
            if response.changed() {
                self.browse.list.set_q(q);
            }
            ui.add_space(6.0);
            let sort = self.browse.list.sort();
            let sort_button = parts::dropdown(ui, "Sort", sort.label());
            self.browse.sort_id = Some(sort_button.id);
            if sort_button.clicked() {
                self.browse.sort_menu = !self.browse.sort_menu;
                self.browse.sort_menu_opened = self.browse.sort_menu;
            }
            if self.browse.sort_menu {
                let opened = self.browse.sort_menu_opened;
                let mut open = true;
                let mut chosen = None;
                let mut took_focus = false;
                let width = sort_button.rect.width().max(210.0);
                let popup =
                    egui::Popup::new(egui::Id::new("mods-sort-menu"), ui.ctx().clone(), &sort_button, ui.layer_id())
                        .kind(egui::PopupKind::Menu)
                        .width(width)
                        .open_bool(&mut open)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .frame(
                            egui::Frame::new()
                                .fill(theme::PANEL_DEEP)
                                .stroke(egui::Stroke::new(1.0, theme::LINE))
                                .inner_margin(egui::Margin::same(6)),
                        );
                popup.show(|ui| {
                    ui.set_width(width - 12.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for choice in mods_entries::Sort::ALL {
                        let here = choice == sort;
                        let id = ui.id().with(("sort-choice", choice.label()));
                        if opened && here && ui.is_enabled() {
                            ui.ctx().memory_mut(|m| m.request_focus(id));
                            took_focus = true;
                        }
                        if parts::choice(ui, id, choice.label(), here) {
                            chosen = Some(choice);
                        }
                    }
                });
                if took_focus {
                    self.browse.sort_menu_opened = false;
                }
                if let Some(choice) = chosen {
                    self.browse.list.set_sort(Some(choice));
                    self.browse.sort_menu = false;
                    self.browse.sort_menu_opened = false;
                    ui.ctx().memory_mut(|m| m.request_focus(sort_button.id));
                } else if !open {
                    self.browse.sort_menu = false;
                }
            }
            ui.add_space(8.0);
            let view = self.browse.list.view;
            if let Some(view) = parts::view_switch(ui, view) {
                self.browse.list.set_view(view);
            }
        });
        ui.add_space(2.0);
    }

    fn browse_results(&mut self, ui: &mut Ui) -> Option<usize> {
        let total = self.browse.hit_count();
        let page = self.browse.list.page;
        let pages = self.browse.page_count();
        let page = page.min(pages);
        let (from, to) = if total == 0 {
            (0, 0)
        } else {
            (
                (page - 1) * mods_entries::PAGE_SIZE + 1,
                ((page - 1) * mods_entries::PAGE_SIZE + mods_entries::PAGE_SIZE).min(total),
            )
        };
        let noun = self.browse.list.noun();
        let order = self.browse.list.sort().order();
        if total == 0 {
            let mut clear = false;
            ui.horizontal(|ui| {
                let words = if self.browse.entries().is_empty() {
                    format!("No {noun} are listed yet.")
                } else {
                    format!("No {noun} match.")
                };
                ui.label(
                    RichText::new(words)
                        .font(crate::ui::theme::Face::Text.id(crate::ui::theme::size::SMALL))
                        .color(theme::TEXT_DIM),
                );
                if !self.browse.entries().is_empty() && parts::inline_button(ui, "Clear the search and filters") {
                    clear = true;
                }
            });
            if clear {
                self.browse.list.clear_filters();
            }
            return None;
        }
        let line = format!("{from}–{to} of {}, {order}", fmt_count(total as u64));
        ui.label(
            RichText::new(line)
                .font(crate::ui::theme::Face::Text.id(crate::ui::theme::size::SMALL))
                .color(theme::TEXT_DIM),
        );
        ui.add_space(2.0);
        let view = self.browse.list.view;
        let page_hits = self.browse.page_hits();
        let mut open = None;
        let mut asked = Vec::new();
        match view {
            View::List => {
                for i in page_hits {
                    let (entry, texture, state) = self.row_parts(i);
                    if let Some(media) = &entry.icon {
                        asked.push(media.clone());
                    }
                    let id = ui.id().with(("mod-row", entry.name.as_str()));
                    let response = parts::row(ui, id, &entry, texture, &state);
                    if response.clicked() {
                        open = Some(entry.name.clone());
                    }
                }
            }
            View::Gallery => {
                let width = ui.available_width();
                let (gap_x, gap_y) = (16.0, 26.0);
                let columns = (((width + gap_x) / (250.0 + gap_x)).floor() as usize).max(1);
                let card_w = ((width - gap_x * (columns as f32 - 1.0)) / columns as f32).floor();
                ui.with_layout(Layout::left_to_right(Align::Min).with_main_wrap(true), |ui| {
                    ui.spacing_mut().item_spacing = vec2(gap_x, gap_y);
                    for i in &page_hits {
                        let (entry, texture, state) = self.row_parts(*i);
                        if let Some(media) = entry.thumb.clone().or_else(|| entry.icon.clone()) {
                            asked.push(media);
                        }
                        let id = ui.id().with(("mod-card", entry.name.as_str()));
                        let response = parts::card(ui, id, &entry, texture, card_w, &state);
                        if response.clicked() {
                            open = Some(entry.name.clone());
                        }
                    }
                });
            }
        }
        for media in &asked {
            self.browse.want_picture(media);
        }
        if let Some(name) = open {
            self.browse.open_project(&name);
            return None;
        }
        ui.add_space(8.0);
        parts::pager(ui, page, pages)
    }

    fn row_parts(&self, at: usize) -> (crate::mods_entries::Entry, Option<egui::TextureId>, InstalledState) {
        let entry = self.browse.entries()[at].clone();
        let media = match self.browse.list.view {
            View::List => entry.icon.clone(),
            View::Gallery => entry.thumb.clone().or_else(|| entry.icon.clone()),
        };
        let texture = media.as_ref().and_then(|m| self.browse.textures.handle(&m.file)).map(|t| t.id());
        let state = match self.browse.index().and_then(|i| i.project(&entry.name)) {
            Some(project) => self.browse.installed_state(&self.mods, project),
            None => InstalledState::No,
        };
        (entry, texture, state)
    }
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
