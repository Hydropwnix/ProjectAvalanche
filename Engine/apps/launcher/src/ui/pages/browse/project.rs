use eframe::egui::{self, Align, Color32, CursorIcon, Layout, Rect, RichText, Sense, Ui, pos2, vec2};
use ssx_modindex::{Project, Version};

use super::super::about::DISCORD;
use super::parts;
use crate::app::Launcher;
use crate::markdown::{Format, Run};
use crate::mods_browse::{InstalledState, ProjectTab, size_text};
use crate::mods_entries::{self, by_line, fmt_count, fmt_date, latest, newer_beta};
use crate::ui::shapes::{self, Cut};
use crate::ui::text::{self, Fit, Style};
use crate::ui::theme::{self, Face, size};
use crate::ui::widgets::{self, Kind};

const SIDE_W: f32 = 280.0;
const PAGE_GUTTER: f32 = 12.0;
const SIDE_GAP: f32 = 20.0;
const GALLERY_GAP: (f32, f32) = (16.0, 18.0);
const GALLERY_CELL: f32 = 280.0;

fn gallery_cells(width: f32) -> (usize, f32) {
    let (gap, least) = (GALLERY_GAP.0, GALLERY_CELL);
    let columns = (((width + gap) / (least + gap)).floor() as usize).clamp(1, 3);
    (columns, ((width - gap * (columns as f32 - 1.0)) / columns as f32).floor())
}

impl Launcher {
    pub(super) fn browse_project(&mut self, ui: &mut Ui) {
        let Some(project) = self.browse.current_project().cloned() else { return };
        let Some(state) = self.browse.project().cloned() else { return };
        let installed = self.browse.installed_state(&self.mods, &project);
        let record = self.mods.records().and_then(|r| r.of_project(&project.name)).cloned();
        let width = (ui.available_width() - PAGE_GUTTER).max(360.0);
        let mut action = None;
        let mut open_project = None;
        let mut open_url = None;
        let icon = project.icon.as_ref();
        if let Some(media) = icon {
            self.browse.want_picture(media);
        }
        let texture = icon.and_then(|m| self.browse.textures.handle(&m.file)).map(|t| t.id());
        let action_w = 250.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (rect, _) = ui.allocate_exact_size(vec2(96.0, 96.0), Sense::hover());
            parts::picture(ui, rect, texture, &project.title, true);
            ui.add_space(14.0);
            let text_w = (width - 96.0 - 14.0 - 10.0 - action_w).max(160.0);
            ui.allocate_ui_with_layout(vec2(text_w, 0.0), Layout::top_down(Align::Min), |ui| {
                let title = Style::new(Face::Bold, size::TITLE, theme::TEXT);
                let galley = text::layout(ui.painter(), &parts::lines(&project.title, 90), &title, Fit::Wrap(text_w));
                let (rect, _) = ui.allocate_exact_size(vec2(text_w, galley.rect.height()), Sense::hover());
                text::paint(ui.painter(), pos2(rect.left(), rect.top() + size::TITLE * theme::CAP_HEIGHT), galley);
                let summary = Style::new(Face::Text, size::WIDGET + 1.0, theme::TEXT_SOFT).leading(19.0);
                let galley =
                    text::layout(ui.painter(), &parts::lines(&project.summary, 400), &summary, Fit::Wrap(text_w));
                let (rect, _) = ui.allocate_exact_size(vec2(text_w, galley.rect.height() + 6.0), Sense::hover());
                text::paint(
                    ui.painter(),
                    pos2(rect.left(), rect.top() + 4.0 + size::WIDGET * theme::CAP_HEIGHT),
                    galley,
                );
                let meta = Style::new(Face::Text, size::SMALL, theme::TEXT_SOFT);
                let authors = if project.authors.is_empty() {
                    vec![project.owner.login.clone()]
                } else {
                    project.authors.clone()
                };
                let line = format!(
                    "by {}   ·   {} downloads   ·   Updated {}",
                    by_line(&authors),
                    fmt_count(project.downloads),
                    fmt_date(&project.updated)
                );
                let galley = text::layout(ui.painter(), &parts::lines(&line, 200), &meta, Fit::Cut(text_w));
                let (rect, _) = ui.allocate_exact_size(vec2(text_w, 18.0), Sense::hover());
                text::paint(ui.painter(), pos2(rect.left(), rect.top() + size::SMALL * theme::CAP_HEIGHT), galley);
                if latest(&project).is_some() {
                    parts::tags_line(ui, &crate::mods_entries::Entry::of(&project), 6);
                }
            });
            ui.add_space(10.0);
            ui.allocate_ui_with_layout(vec2(action_w, 0.0), Layout::top_down(Align::Max), |ui| {
                let versions = self.browse.chosen_version(&project, record.as_ref());
                if let Some(v) = versions {
                    let too_new = v.api > ssx_content::API_LEVEL;
                    let (label, enabled) = match &installed {
                        InstalledState::Version(found) if **found == v.version => {
                            (format!("Installed {}", v.version), false)
                        }
                        InstalledState::Version(_) | InstalledState::Update(_) => {
                            (format!("Update to {}", v.version), !too_new)
                        }
                        InstalledState::No => (format!("Install v{}", v.version), !too_new),
                    };
                    if widgets::button(ui, &label, Kind::Primary, enabled).clicked() {
                        action = Some((project.name.clone(), v.version.clone()));
                    }
                    let size_line = if too_new {
                        format!("Script API level {}: this game offers {}", v.api, ssx_content::API_LEVEL)
                    } else {
                        format!(
                            "{} .zip from GitHub{}",
                            size_text(v.asset.size),
                            if v.channel == ssx_modindex::Channel::Beta { ", beta" } else { "" }
                        )
                    };
                    widgets::note(ui, &size_line);
                    if let Some(beta) = newer_beta(&project) {
                        let too_new = beta.api > ssx_content::API_LEVEL;
                        let label = format!("Beta v{}", beta.version);
                        if widgets::button(ui, &label, Kind::Plain, !too_new).clicked() {
                            action = Some((project.name.clone(), beta.version.clone()));
                        }
                    }
                    if matches!(installed, InstalledState::Version(_) | InstalledState::Update(_)) {
                        ui.add_space(4.0);
                        let channel = self.browse.follow(&project, record.as_ref());
                        let mut toggle = false;
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 14.0;
                            let label = match channel {
                                ssx_modindex::Channel::Release => "Release",
                                ssx_modindex::Channel::Beta => "Beta",
                            };
                            if parts::inline_button(ui, label) {
                                toggle = true;
                            }
                            ui.label(
                                RichText::new("Updates follow").font(Face::Text.id(size::SMALL)).color(theme::TEXT_DIM),
                            );
                        });
                        if toggle {
                            let next = match channel {
                                ssx_modindex::Channel::Release => ssx_modindex::Channel::Beta,
                                ssx_modindex::Channel::Beta => ssx_modindex::Channel::Release,
                            };
                            self.browse.set_channel(&project.name, next);
                        }
                    }
                }
            });
        });
        ui.add_space(6.0);
        let tabs = self.browse.project_tabs();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
            for tab in &tabs {
                let here = *tab == state.tab;
                let style =
                    Style::new(Face::Title, size::WIDGET + 1.0, if here { theme::TEXT } else { theme::TEXT_DIM });
                let galley = text::layout(ui.painter(), tab.label(), &style, Fit::Free);
                let w = text::width(&galley, &style) + 20.0;
                let (rect, response) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
                let response = response.on_hover_cursor(CursorIcon::PointingHand);
                if self.browse.focus_section == Some(*tab) {
                    response.request_focus();
                }
                parts::focus_frame(ui, rect, &response);
                let colour = if here {
                    theme::TEXT
                } else if response.hovered() {
                    theme::TEXT_SOFT
                } else {
                    theme::TEXT_DIM
                };
                let galley = text::layout(ui.painter(), tab.label(), &style.color(colour), Fit::Free);
                text::paint(ui.painter(), pos2(rect.left() + 10.0, rect.bottom() - 9.0), galley);
                if here {
                    let ppp = ui.pixels_per_point();
                    let y = (rect.bottom() * ppp).round() / ppp;
                    ui.painter().rect_filled(
                        Rect::from_min_max(pos2(rect.left(), y - 2.0), pos2(rect.right(), y)),
                        0.0,
                        theme::CYAN,
                    );
                }
                if response.clicked()
                    && !here
                    && let Some(p) = self.browse.project.as_mut()
                {
                    p.tab = *tab;
                    p.lightbox = None;
                }
            }
        });
        self.browse.focus_section = None;
        let ppp = ui.pixels_per_point();
        let y = (ui.cursor().top() * ppp).round() / ppp;
        ui.painter().rect_filled(
            Rect::from_min_max(pos2(ui.cursor().left(), y), pos2(ui.cursor().right(), y + 1.0 / ppp)),
            0.0,
            theme::LINE_FAINT,
        );
        ui.add_space(8.0);
        let body_w = (width - SIDE_W - SIDE_GAP).max(200.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(vec2(body_w, 0.0), Layout::top_down(Align::Min), |ui| match state.tab {
                ProjectTab::Overview => {
                    if let Some(note) = self.browse.site_note().map(str::to_string) {
                        widgets::status(ui, theme::WARN, format!("The README is not shown: {note}"));
                    }
                    if let Some(readme) = &state.readme {
                        if let Some(url) = parts::markdown(ui, readme) {
                            open_url = Some(url);
                        }
                    } else {
                        for para in project.description.split("\n\n") {
                            if !para.trim().is_empty() {
                                widgets::paragraph(ui, para);
                                ui.add_space(4.0);
                            }
                        }
                    }
                    if let Some(v) = latest(&project) {
                        self.install_box(ui, v);
                    }
                }
                ProjectTab::Gallery => {
                    let width = ui.available_width();
                    let (gap_x, gap_y) = GALLERY_GAP;
                    let (_, cell_w) = gallery_cells(width);
                    let mut asked = Vec::new();
                    ui.with_layout(Layout::left_to_right(Align::Min).with_main_wrap(true), |ui| {
                        ui.spacing_mut().item_spacing = vec2(gap_x, gap_y);
                        for (i, g) in project.gallery.iter().enumerate() {
                            asked.push(g.thumb.clone());
                            let texture = self.browse.textures.handle(&g.thumb.file).map(|t| t.id());
                            ui.allocate_ui_with_layout(vec2(cell_w, 0.0), Layout::top_down(Align::Min), |ui| {
                                let shot = (cell_w * 9.0 / 16.0).floor();
                                let (rect, response) = ui.allocate_exact_size(vec2(cell_w, shot), Sense::click());
                                let response = response.on_hover_cursor(CursorIcon::PointingHand);
                                parts::picture_cover(
                                    ui,
                                    rect,
                                    texture,
                                    &project.title,
                                    vec2(g.thumb.width as f32, g.thumb.height as f32),
                                );
                                parts::focus_frame(ui, rect, &response);
                                if response.clicked()
                                    && let Some(p) = self.browse.project.as_mut()
                                {
                                    p.lightbox = Some(i);
                                    p.opener = Some(response.id);
                                    p.lightbox_opened = true;
                                }
                                if !g.caption.is_empty() {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(parts::lines(&g.caption, 200))
                                                .font(Face::Text.id(size::SMALL))
                                                .color(theme::TEXT_DIM),
                                        )
                                        .wrap(),
                                    );
                                }
                            });
                        }
                    });
                    for media in &asked {
                        self.browse.want_picture(media);
                    }
                    ui.add_space(6.0);
                    widgets::note(ui, "Pictures from the mod's author.");
                }
                ProjectTab::Versions => {
                    if let Some((name, version)) = self.versions_table(ui, &project, &installed) {
                        action = Some((name, version));
                    }
                }
                ProjectTab::Changelog => {
                    for (version, notes) in &state.notes {
                        let v = project.versions.iter().find(|v| v.version == *version);
                        let head = Style::new(Face::Title, size::WIDGET + 1.0, theme::CYAN);
                        let galley = text::layout(ui.painter(), version, &head, Fit::Free);
                        let w = text::width(&galley, &head);
                        let (rect, response) = ui.allocate_exact_size(vec2(w + 4.0, 22.0), Sense::click());
                        let response = response.on_hover_cursor(CursorIcon::PointingHand);
                        let colour = if response.hovered() { theme::TEXT } else { theme::CYAN };
                        let galley = text::layout(ui.painter(), version, &head.color(colour), Fit::Free);
                        text::paint(ui.painter(), pos2(rect.left() + 2.0, rect.bottom() - 5.0), galley);
                        if response.clicked() {
                            open_url =
                                Some(format!("https://github.com/{}/releases/tag/v{version}", project.repo.full_name));
                        }
                        let when = v.map(|v| fmt_date(&v.date)).unwrap_or_default();
                        let beta = v.is_some_and(|v| v.channel == ssx_modindex::Channel::Beta);
                        let meta = Style::new(Face::Text, size::SMALL, theme::TEXT_DIM);
                        text::draw(
                            ui.painter(),
                            pos2(rect.right() + 12.0, rect.bottom() - 5.0),
                            &if beta { format!("{when}, beta") } else { when },
                            &meta,
                        );
                        ui.add_space(4.0);
                        if let Some(url) = parts::markdown(ui, notes) {
                            open_url = Some(url);
                        }
                        ui.add_space(8.0);
                    }
                }
            });
            ui.add_space(SIDE_GAP);
            ui.allocate_ui_with_layout(vec2(SIDE_W, 0.0), Layout::top_down(Align::Min), |ui| {
                self.project_sidebar(ui, &project, &mut open_project, &mut open_url);
            });
        });
        if let Some((name, version)) = action {
            self.install_from_page(&name, &version);
        }
        if let Some(name) = open_project {
            self.browse.open_project(&name);
        }
        if let Some(url) = open_url {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
    }

    fn install_box(&mut self, ui: &mut Ui, v: &Version) {
        ui.add_space(10.0);
        let file = v.asset.url.rsplit('/').next().unwrap_or("the package");
        let plain = |text: String| Run { text, format: Format::default(), link: None };
        let code = |text: String| Run { text, format: Format { code: true, ..Format::default() }, link: None };
        let first = [
            plain(format!("Install v{} above: the launcher downloads ", v.version)),
            code(file.to_string()),
            plain(" from GitHub and checks it against the size and SHA-256 the index pins.".to_string()),
        ];
        let second = [plain(
            "It checks the package (the game's own check, the disc's bytes, the blocklist), switches it on and the \
             game loads it at its next start."
                .to_string(),
        )];
        let third = [plain("Shown on the author's GitHub release: SHA-256 ".to_string()), code(hex(&v.asset.sha256))];
        let frame = egui::Frame::new()
            .fill(theme::W_REST)
            .stroke(egui::Stroke::new(1.0, theme::LINE_FAINT))
            .inner_margin(egui::Margin { left: 14, right: 14, top: 10, bottom: 10 });
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            let head = Style::new(Face::Title, size::WIDGET + 1.0, theme::TEXT);
            let galley = text::layout(ui.painter(), "How to install", &head, Fit::Free);
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), galley.rect.height() + 6.0), Sense::hover());
            text::paint(ui.painter(), pos2(rect.left(), rect.top() + size::WIDGET * theme::CAP_HEIGHT + 2.0), galley);
            let width = ui.available_width();
            for runs in [first.as_slice(), second.as_slice(), third.as_slice()] {
                parts::inline(ui, runs, size::SMALL + 1.0, width);
                ui.add_space(4.0);
            }
        });
    }

    fn versions_table(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        installed: &InstalledState,
    ) -> Option<(String, String)> {
        let width = ui.available_width();
        let head = Style::new(Face::Title, size::SMALL - 1.0, theme::CYAN_SOFT).spaced(0.4);
        let cell = Style::new(Face::Text, size::SMALL, theme::TEXT_SOFT);
        let columns: [(&str, f32); 5] =
            [("VERSION", 92.0), ("CHANNEL", 84.0), ("API", 44.0), ("PUBLISHED", 104.0), ("DOWNLOADS", 96.0)];
        let action_x: f32 = columns.iter().map(|(_, w)| *w).sum();
        let action_w = (width - action_x - 16.0).max(120.0);
        let (rect, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
        let points = shapes::chamfered(rect, Cut::default());
        shapes::fill(ui.painter(), &points, theme::W_REST);
        let mut x = rect.left() + 8.0;
        for (label, w) in columns {
            text::draw(ui.painter(), pos2(x, rect.center().y + 4.0), label, &head);
            x += w;
        }
        let mut action = None;
        for v in &project.versions {
            let (row, response) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
            let at_installed = matches!(installed, InstalledState::Version(found) if *found == v.version);
            let too_new = v.api > ssx_content::API_LEVEL;
            let usable = !too_new && !at_installed;
            let response = if usable { response.on_hover_cursor(CursorIcon::PointingHand) } else { response };
            let (last, colour) = if at_installed {
                ("Installed".to_string(), theme::TEXT_DIM)
            } else if too_new {
                (format!("Needs API {} (this game offers {})", v.api, ssx_content::API_LEVEL), theme::TEXT_DIM)
            } else {
                (format!("Install  {}", size_text(v.asset.size)), theme::CYAN)
            };
            let texts = [
                v.version.clone(),
                if v.channel == ssx_modindex::Channel::Beta { "Beta".to_string() } else { "Release".to_string() },
                v.api.to_string(),
                fmt_date(&v.date),
                fmt_count(v.downloads),
            ];
            let base = row.center().y + 4.0;
            let mut x = row.left() + 8.0;
            for (i, words) in texts.iter().enumerate() {
                let style = if i == 0 { Style::new(Face::Title, size::SMALL + 1.0, theme::TEXT) } else { cell };
                text::draw(ui.painter(), pos2(x, base), words, &style);
                x += columns[i].1;
            }
            let style = Style::new(Face::Title, size::SMALL, colour);
            let galley = text::layout(ui.painter(), &last, &style, Fit::Cut(action_w));
            text::paint(ui.painter(), pos2(row.left() + 8.0 + action_x, base), galley);
            parts::focus_frame(ui, row, &response);
            if response.clicked() && usable {
                action = Some((project.name.clone(), v.version.clone()));
            }
            let ppp = ui.pixels_per_point();
            let y = (row.bottom() * ppp).round() / ppp;
            ui.painter().rect_filled(
                Rect::from_min_max(pos2(row.left(), y), pos2(row.right(), y + 1.0 / ppp)),
                0.0,
                theme::LINE_FAINT,
            );
        }
        action
    }

    fn project_sidebar(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        open_project: &mut Option<String>,
        open_url: &mut Option<String>,
    ) {
        let current = latest(project);
        let Some(v) = current else { return };
        widget_card(ui, "Compatibility", |ui| {
            parts::fact(ui, "Script API level", &v.api.to_string());
            let checked = if v.checked.warnings == 0 {
                format!("Project Avalanche v{}", v.checked.with)
            } else {
                format!(
                    "Project Avalanche v{}, {} warning{}",
                    v.checked.with,
                    v.checked.warnings,
                    if v.checked.warnings > 1 { "s" } else { "" }
                )
            };
            parts::fact(ui, "Checked with", &checked);
            parts::fact(
                ui,
                "On servers",
                match v.online {
                    ssx_modindex::Online::Looks => "Looks only",
                    ssx_modindex::Online::Ride => "Changes the ride",
                },
            );
            if v.online == ssx_modindex::Online::Ride {
                parts::fact_note(ui, "Servers that keep players' mods to their looks switch these changes off.");
            }
            let needs = if v.needs.is_empty() {
                "Nothing beyond the game".to_string()
            } else {
                v.needs
                    .iter()
                    .map(|n| match n {
                        ssx_modindex::Need::ClientScripts => "Client scripts",
                        ssx_modindex::Need::ShaderCode => "Shader code",
                        ssx_modindex::Need::Actionscript => "ActionScript menus",
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            parts::fact(ui, "Needs", &needs);
            if v.needs.iter().any(|n| *n != ssx_modindex::Need::ClientScripts) {
                parts::fact_note(ui, "Servers refuse shader code and ActionScript.");
            }
        });
        widget_card(ui, "What it changes", |ui| {
            parts::fact(ui, "Replaces", &format!("{} of the game's ids", fmt_count(u64::from(v.changes.replaces))));
            parts::fact(ui, "Adds", &fmt_count(u64::from(v.changes.adds)));
            parts::fact(ui, "Patches", &format!("{} records", fmt_count(u64::from(v.changes.patches))));
            let contains = if v.contains.is_empty() {
                "Nothing the game reads yet".to_string()
            } else {
                v.contains.iter().map(|c| parts_contains(*c)).collect::<Vec<_>>().join(", ")
            };
            parts::fact(ui, "Contains", &contains);
        });
        let required_by: Vec<(String, String)> = self
            .browse
            .index()
            .map(|i| {
                i.projects
                    .iter()
                    .filter(|p| latest(p).is_some_and(|l| l.requires.iter().any(|r| r.name == project.name)))
                    .map(|p| (p.name.clone(), p.title.clone()))
                    .collect()
            })
            .unwrap_or_default();
        if !v.requires.is_empty() || !required_by.is_empty() {
            widget_card(ui, "Dependencies", |ui| {
                for r in &v.requires {
                    let listed = self.browse.index().and_then(|i| i.project(&r.name)).map(|p| p.title.clone());
                    let words = match listed {
                        Some(title) => {
                            if parts::fact(ui, "Requires", &format!("{title}  {}", r.range)) {
                                *open_project = Some(r.name.clone());
                            }
                            continue;
                        }
                        None => format!("{}  {}", r.name, r.range),
                    };
                    parts::fact(ui, "Requires", &words);
                }
                for (name, title) in &required_by {
                    if parts::fact(ui, "Required by", title) {
                        *open_project = Some(name.clone());
                    }
                }
            });
        }
        widget_card(ui, "Links", |ui| {
            let repo = format!("https://github.com/{}", project.repo.full_name);
            let mut rows: Vec<(&str, String, bool)> = vec![("Source", repo.clone(), false)];
            rows.push(("Issues", project.links.issues.clone().unwrap_or_else(|| format!("{repo}/issues")), false));
            if let Some(w) = &project.links.wiki {
                rows.push(("Wiki", w.clone(), false));
            }
            if let Some(d) = &project.links.discord {
                rows.push(("Discord", d.clone(), false));
            }
            if let Some(d) = &project.links.donate {
                rows.push(("Donate", d.clone(), false));
            }
            for (label, url, flag) in rows {
                if let Some(clicked) = parts::link_row(ui, label, Some(&url), flag) {
                    *open_url = Some(clicked);
                }
            }
            if let Some(clicked) = parts::link_row(ui, "Report this mod", Some(DISCORD), true) {
                *open_url = Some(clicked);
            }
        });
        widget_card(ui, "Details", |ui| {
            let licence = project.licence.clone();
            let row = parts::fact(ui, "Licence", licence.as_deref().unwrap_or("Not stated"));
            if row && let Some(l) = &licence {
                *open_url = Some(format!("https://spdx.org/licenses/{l}.html"));
            }
            let categories = project
                .categories
                .iter()
                .map(|c| {
                    mods_entries::category_options().into_iter().find(|(k, _)| k == c).map(|(_, l)| l).unwrap_or("")
                })
                .collect::<Vec<_>>()
                .join(", ");
            parts::fact(ui, "Category", &categories);
            parts::fact(ui, "Package name", &project.name);
            if parts::fact(ui, "On GitHub", &project.owner.login) {
                *open_url = Some(format!("https://github.com/{}", project.owner.login));
            }
            parts::fact(ui, "Listed", &fmt_date(&project.published));
            parts::fact(ui, "Updated", &fmt_date(&project.updated));
        });
    }

    pub(super) fn browse_lightbox(&mut self, ui: &mut Ui) {
        let Some(project) = self.browse.current_project().cloned() else { return };
        let Some(state) = self.browse.project().cloned() else { return };
        let Some(at) = state.lightbox else { return };
        if project.gallery.is_empty() {
            return;
        }
        let at = at.min(project.gallery.len() - 1);
        let g = &project.gallery[at];
        self.browse.want_picture(&g.image);
        let texture = self.browse.textures.handle(&g.image.file).map(|t| t.id());
        let mut close = false;
        let mut step = 0isize;
        let mut open = None;
        let mut took_focus = false;
        let frame =
            egui::Frame::new().fill(theme::NIGHT).stroke(egui::Stroke::new(1.0, theme::LINE)).inner_margin(12.0);
        let modal = egui::Modal::new(egui::Id::new("mod-lightbox")).frame(frame).show(ui.ctx(), |ui| {
            ui.set_width(880.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let text_w = (ui.available_width() - 500.0).max(220.0);
                ui.allocate_ui_with_layout(vec2(text_w, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(
                            RichText::new(format!("{} of {}", at + 1, project.gallery.len()))
                                .font(Face::Text.id(size::SMALL))
                                .color(theme::TEXT_DIM),
                        );
                        if !g.caption.is_empty() {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(parts::lines(&g.caption, 200))
                                        .font(Face::Text.id(size::WIDGET))
                                        .color(theme::TEXT),
                                )
                                .wrap(),
                            );
                        }
                    });
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let close_button = widgets::button(ui, "Close", Kind::Plain, true);
                    if state.lightbox_opened && ui.is_enabled() {
                        close_button.request_focus();
                        took_focus = true;
                    }
                    if close_button.clicked() {
                        close = true;
                    }
                    if widgets::button(ui, "Open in browser", Kind::Plain, true).clicked() {
                        open = Some(media_url(&self.browse, &g.image.file));
                    }
                });
            });
            ui.add_space(6.0);
            let room = vec2(880.0 - 24.0, 460.0);
            let declared = vec2(g.image.width as f32, g.image.height as f32);
            let scale = (room.x / declared.x).min(room.y / declared.y).min(1.0);
            let shown = declared * scale;
            let (rect, _) = ui.allocate_exact_size(room, Sense::hover());
            let image_rect = Rect::from_center_size(rect.center(), shown);
            match texture {
                Some(texture) => {
                    ui.painter().image(
                        texture,
                        image_rect,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                None => parts::letter(ui, image_rect, &project.title, true),
            }
            ui.horizontal(|ui| {
                if project.gallery.len() > 1 && widgets::button(ui, "‹ Previous", Kind::Plain, true).clicked() {
                    step = -1;
                }
                if project.gallery.len() > 1 && widgets::button(ui, "Next ›", Kind::Plain, true).clicked() {
                    step = 1;
                }
            });
        });
        let (back, forward) = ui.input(|i| (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight)));
        if step == 0 {
            step = forward as isize - back as isize;
        }
        if took_focus && let Some(p) = self.browse.project.as_mut() {
            p.lightbox_opened = false;
        }
        if (modal.should_close() || close)
            && let Some(p) = self.browse.project.as_mut()
        {
            p.lightbox = None;
            if let Some(opener) = p.opener.take() {
                ui.ctx().memory_mut(|m| m.request_focus(opener));
            }
        }
        if step != 0 {
            let n = project.gallery.len() as isize;
            if let Some(p) = self.browse.project.as_mut() {
                p.lightbox = Some(((at as isize + step).rem_euclid(n)) as usize);
            }
        }
        if let Some(url) = open {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
    }

    fn install_from_page(&mut self, name: &str, version: &str) {
        let installed = self.mods.installed();
        let records = self.mods.records().cloned().unwrap_or_default();
        if let Err(e) = self.browse.request_install(name, version, &installed, &records) {
            self.browse.message = Some((false, e));
        }
    }
}

fn widget_card(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    ui.add_space(8.0);
    let frame = egui::Frame::new()
        .fill(theme::PANEL.gamma_multiply(0.55))
        .stroke(egui::Stroke::new(1.0, theme::LINE_FAINT))
        .inner_margin(egui::Margin { left: 10, right: 10, top: 8, bottom: 10 });
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        let style = Style::new(Face::Title, size::WIDGET + 1.0, theme::TEXT);
        let galley = text::layout(ui.painter(), title, &style, Fit::Free);
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
        text::paint(ui.painter(), pos2(head.left(), head.top() + size::WIDGET * theme::CAP_HEIGHT + 2.0), galley);
        add(ui);
    });
    ui.add_space(6.0);
}

fn media_url(browse: &crate::mods_browse::Browse, file: &str) -> String {
    match browse.loaded.as_ref() {
        Some(loaded) => loaded.addresses.media_url(file),
        None => String::new(),
    }
}

fn parts_contains(c: ssx_modindex::Contains) -> &'static str {
    mods_entries::contains_options().into_iter().find(|(k, _)| *k == c).map(|(_, l)| l).unwrap_or("")
}

fn hex(bytes: &[u8]) -> String {
    crate::mods_index::hex(bytes)
}

#[cfg(test)]
mod tests {
    use super::gallery_cells;

    #[test]
    fn the_gallery_cells_follow_the_site_s_grid() {
        assert_eq!(gallery_cells(810.0), (2, 397.0));
        assert_eq!(gallery_cells(400.0), (1, 400.0));
        assert_eq!(gallery_cells(1000.0), (3, 322.0));
        for width in [200.0, 280.0, 400.0, 576.0, 700.0, 810.0, 1000.0, 1400.0] {
            let (columns, cell) = gallery_cells(width);
            assert!((1..=3).contains(&columns), "{width}: {columns}");
            assert!(cell <= width, "{width}: a {cell}-point cell in it");
            assert!(columns as f32 * cell + 16.0 * (columns as f32 - 1.0) <= width, "{width}: the row overflows");
        }
    }
}
