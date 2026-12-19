use eframe::egui::{self, Id, Pos2, Rect, Ui, pos2, vec2};
use ssx_modindex::{Channel, Project, Version};

use super::parts::{self, Fact};
use super::prose;
use crate::app::Launcher;
use crate::mods_browse::{InstalledState, ProjectTab, size_text};
use crate::mods_entries::{self, by_line, fmt_count, fmt_date, latest, newer_beta};
use crate::ui::DISCORD;
use crate::ui::content::{self, Line};
use crate::ui::css::{self, Block, Piece, Type};
use crate::ui::parts::{self as page_parts, Picture, RowText};
use crate::ui::settings::controls;
use crate::ui::settings::table::Button;
use crate::ui::style::{self as st, FG, FG_2, FG_3};

// PORT(choice): a project's page in the approved mockup's components: the project as a Content `.row` in its `.rows`
// box (the icon in the `.tile`, the title, "by …", the newest version, the type line; the install or update a
// `.btn.primary` in the switch's place), 14 below it the summary as `.pagehead p` (14 px / 1.5 --fg-2) and what the
// install takes as a `.panel > p` line (13 px / 1.5 --fg-3); the newer beta a `.btn` and the channel its updates follow
// a `.seg` after a `.panel > p` label, 8 apart, 14 below; the sections a `.seg` 18 below that (the page head's gap);
// the section and, 16 to its right, the facts' panels in the Play page's recent column width (330), under the section
// when the section would be narrower than 360. The mockup has no project page. The console had no launcher.
const BELOW: f32 = 14.0;
const GAP: f32 = 8.0;
const SECTIONS_BELOW: f32 = 18.0;
const SIDE_W: f32 = 330.0;
const SIDE_GAP: f32 = 16.0;
const MAIN_MIN: f32 = 360.0;
const SUMMARY: Type = Type::sans(400, 14.0).line(21.0).anywhere();
// PORT(choice): a creator's words on the page (the summary, the description, what the install takes, the captions, the
// install's file name and hash) break a word wider than their line inside, as the website's `.prose`, `.mod-facts dd`
// and `.mod-install .small` do (`overflow-wrap: anywhere`): they never leave their box. The console had no launcher.
const WORDS: Type = parts::P.anywhere();
const CODE: Type = Type::mono(400, 12.0).anywhere();

// PORT(choice): the gallery as cells of at least 280 (the site's `.mod-gallery`) 16 apart (the cards' gap), each its
// picture 16:9 with an `.item img`'s corners (r 6) and its caption 6 under it as a card's summary (13 px / 1.5 --fg-2);
// "Pictures from the mod's author." a `.panel > p` line --fg-3 under them. The console had no launcher.
const CELL_MIN: f32 = 280.0;
const CELL_GAP: f32 = 16.0;
const CAPTION_TOP: f32 = 6.0;

fn gallery_cells(width: f32) -> (usize, f32) {
    let columns = (((width + CELL_GAP) / (CELL_MIN + CELL_GAP)).floor() as usize).clamp(1, 3);
    (columns, ((width - CELL_GAP * (columns as f32 - 1.0)) / columns as f32).floor())
}

#[derive(Default)]
pub(super) struct Asked {
    pub install: Option<(String, String)>,
    pub channel: Option<Channel>,
    pub tab: Option<ProjectTab>,
    pub open_project: Option<String>,
    pub open_url: Option<String>,
    pub lightbox: Option<(usize, Id)>,
}

pub(super) struct Page {
    pub project: Project,
    pub state: crate::mods_browse::ProjectState,
    pub installed: InstalledState,
    pub primary: Option<super::Primary>,
    pub follow: Channel,
    pub tabs: Vec<ProjectTab>,
    pub site_note: Option<String>,
    pub icon: Option<Picture>,
    pub thumbs: Vec<Option<Picture>>,
    pub requires: Vec<(String, Option<String>, String)>,
    pub required_by: Vec<(String, String)>,
}

fn picture_of(browse: &crate::mods_browse::Browse, media: &ssx_modindex::Media) -> Option<Picture> {
    let texture = browse.textures.handle(&media.file)?.id();
    Some(Picture { texture, size: vec2(media.width as f32, media.height as f32) })
}

impl Launcher {
    fn project_page(&mut self) -> Option<Page> {
        let project = self.browse.current_project()?.clone();
        let state = self.browse.project()?.clone();
        let record = self.mods.records().and_then(|r| r.of_project(&project.name)).cloned();
        if let Some(m) = &project.icon {
            self.browse.want_picture(m);
        }
        if state.tab == ProjectTab::Gallery {
            for g in &project.gallery {
                self.browse.want_picture(&g.thumb);
            }
        }
        let index = self.browse.index();
        let requires = latest(&project).map_or_else(Vec::new, |v| {
            let title = |name: &str| index.and_then(|i| i.project(name)).map(|p| p.title.clone());
            v.requires.iter().map(|r| (r.name.clone(), title(&r.name), r.range.to_string())).collect()
        });
        let required_by = index.map_or_else(Vec::new, |i| {
            i.projects
                .iter()
                .filter(|p| latest(p).is_some_and(|l| l.requires.iter().any(|r| r.name == project.name)))
                .map(|p| (p.name.clone(), p.title.clone()))
                .collect()
        });
        Some(Page {
            installed: self.browse.installed_state(&self.mods, &project),
            primary: self.primary_action(&project),
            follow: self.browse.follow(&project, record.as_ref()),
            tabs: self.browse.project_tabs(),
            site_note: self.browse.site_note().map(str::to_owned),
            icon: project.icon.as_ref().and_then(|m| picture_of(&self.browse, m)),
            thumbs: project.gallery.iter().map(|g| picture_of(&self.browse, &g.thumb)).collect(),
            requires,
            required_by,
            project,
            state,
        })
    }

    pub(super) fn browse_project(&mut self, ui: &mut Ui, rect: Rect) {
        let Some(page) = self.project_page() else { return };
        let asked = page_body(ui, rect, &page);
        if let Some(tab) = asked.tab
            && let Some(p) = self.browse.project.as_mut()
        {
            p.tab = tab;
            p.lightbox = None;
        }
        if let Some((i, opener)) = asked.lightbox
            && let Some(p) = self.browse.project.as_mut()
        {
            p.lightbox = Some(i);
            p.opener = Some(opener);
            p.lightbox_opened = true;
        }
        if let Some(channel) = asked.channel {
            self.browse.set_channel(&page.project.name, channel);
        }
        if let Some((name, version)) = asked.install {
            self.install_from_page(&name, &version);
        }
        if let Some(name) = asked.open_project {
            self.browse.open_project(&name);
        }
        if let Some(url) = asked.open_url {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
    }
}

pub(super) fn page_body(ui: &mut Ui, rect: Rect, page: &Page) -> Asked {
    let mut asked = Asked::default();
    let salt = format!("mods project {}", page.project.name);
    {
        crate::ui::panel::flow(ui, &salt, rect, |ui, origin, width| {
            let mut y = origin.y;
            y += head(ui, pos2(origin.x, y), width, page, &mut asked);
            let labels: Vec<&str> = page.tabs.iter().map(|t| t.label()).collect();
            let on = page.tabs.iter().position(|t| *t == page.state.tab);
            if let Some(i) = parts::seg(ui, Id::new(SECTIONS), pos2(origin.x, y), &labels, on) {
                asked.tab = page.tabs.get(i).copied();
            }
            y += controls::height(
                ui.ctx(),
                &crate::ui::settings::table::Control::Segments { options: Vec::new(), on: None },
            );
            y += SECTIONS_BELOW;
            let beside = width - SIDE_W - SIDE_GAP >= MAIN_MIN;
            let main_w = if beside { width - SIDE_W - SIDE_GAP } else { width };
            let main_h = section(ui, pos2(origin.x, y), main_w, page, &mut asked);
            let (side_at, side_w) = match beside {
                true => (pos2(origin.x + main_w + SIDE_GAP, y), SIDE_W),
                false => (pos2(origin.x, y + main_h + SIDE_GAP), width),
            };
            let side_h = facts(ui, side_at, side_w, page, &mut asked);
            let end = if beside { (y + main_h).max(y + side_h) } else { side_at.y + side_h };
            end - origin.y
        });
    }
    asked
}

impl Launcher {
    pub(super) fn install_from_page(&mut self, name: &str, version: &str) {
        let installed = self.mods.installed();
        let records = self.mods.records().cloned().unwrap_or_default();
        if let Err(e) = self.browse.request_install(name, version, &installed, &records) {
            self.browse.message = Some((false, e));
        }
    }
}

fn takes(v: &Version) -> String {
    if v.api > ssx_content::API_LEVEL {
        format!("Script API level {}: this game offers {}", v.api, ssx_content::API_LEVEL)
    } else {
        let beta = if v.channel == Channel::Beta { ", beta" } else { "" };
        format!("{} .zip from GitHub{beta}", size_text(v.asset.size))
    }
}

const SECTIONS: &str = "mods sections";

fn head(ui: &mut Ui, at: Pos2, width: f32, page: &Page, asked: &mut Asked) -> f32 {
    let ctx = ui.ctx().clone();
    let p = &page.project;
    let title = parts::line(&p.title, 256);
    let authors = if p.authors.is_empty() { vec![p.owner.login.clone()] } else { p.authors.clone() };
    let by = format!("by {}", parts::line(&by_line(&authors), 256));
    let newest = latest(p);
    let version = newest.map(|v| parts::line(&v.version, 64)).unwrap_or_default();
    let entry = mods_entries::Entry::of(p);
    let mut tags = mods_entries::tags(&entry, 6);
    if entry.kind != ssx_modindex::ProjectType::Mod && !tags.is_empty() {
        tags.remove(0);
    }
    let rest: String = tags.iter().map(|t| format!(" \u{b7} {t}")).collect();
    let tile = crate::content_screen::tile(&title);
    let button = page.primary.as_ref().map(|a| Button::new(a.label.clone()).enabled(a.enabled).primary());
    let text = RowText {
        tile: &tile,
        picture: page.icon,
        title: &title,
        by: &by,
        version: &version,
        ty: mods_entries::type_info(entry.kind).0,
        rest: &rest,
        warn: "",
        switch: None,
        enabled: true,
        action: button.as_ref(),
        more: false,
        open: false,
    };
    let row_h = page_parts::row_h(&ctx, true, width - 2.0, &text);
    page_parts::rows_box(ui.painter(), at, width, row_h);
    let rect = Rect::from_min_size(at + vec2(1.0, 1.0), vec2(width - 2.0, row_h));
    if page_parts::row(ui, Id::new(("mods project row", p.name.as_str())), rect, true, &text).action
        && let Some(a) = &page.primary
    {
        asked.install = Some((p.name.clone(), a.version.clone()));
    }
    let mut y = at.y + row_h + 2.0 + BELOW;
    let summary = parts::line(&p.summary, 400);
    let block = Block { at: pos2(at.x, y), width, max_lines: None };
    y = css::paragraph(ui.painter(), "project.summary", block, &summary, &SUMMARY, FG_2).max.y;
    if let Some(v) = page.primary.as_ref().and_then(|a| p.versions.iter().find(|v| v.version == a.version)) {
        let meta =
            format!("{} \u{b7} {} downloads \u{b7} Updated {}", takes(v), fmt_count(p.downloads), fmt_date(&p.updated));
        let block = Block { at: pos2(at.x, y), width, max_lines: None };
        y = css::paragraph(ui.painter(), "project.takes", block, &meta, &WORDS, FG_3).max.y;
    }
    let beta = newer_beta(p).map(|b| (b, b.api > ssx_content::API_LEVEL));
    let following = matches!(page.installed, InstalledState::Version(_) | InstalledState::Update(_));
    if beta.is_none() && !following {
        return y - at.y + BELOW;
    }
    y += BELOW;
    let mut x = at.x;
    if let Some((b, too_new)) = beta {
        let label = format!("Beta v{}", parts::line(&b.version, 64));
        let buttons = [Button::new(label).enabled(!too_new)];
        if parts::buttons(ui, Id::new("mods project beta"), pos2(x, y), &buttons).is_some() {
            asked.install = Some((p.name.clone(), b.version.clone()));
        }
        x += parts::buttons_w(&ctx, &buttons) + GAP;
    }
    if following {
        let label = "Updates follow";
        let line = parts::P.line_height();
        let top = y + (controls::BTN_H - line) / 2.0;
        let t = css::text(ui.painter(), "project.follow", pos2(x, top), label, &parts::P, FG_2);
        let options = ["Release", "Beta"];
        let on = Some(if page.follow == Channel::Release { 0 } else { 1 });
        let seg_h = controls::height(&ctx, &crate::ui::settings::table::Control::Segments { options: Vec::new(), on });
        let seg_at = pos2(t.max.x + GAP, y + (controls::BTN_H - seg_h) / 2.0);
        if let Some(i) = parts::seg(ui, Id::new("mods project follow"), seg_at, &options, on) {
            asked.channel = Some(if i == 0 { Channel::Release } else { Channel::Beta });
        }
    }
    y + controls::BTN_H + BELOW - at.y
}

fn section(ui: &mut Ui, at: Pos2, width: f32, page: &Page, asked: &mut Asked) -> f32 {
    let p = &page.project;
    let mut y = at.y;
    match page.state.tab {
        ProjectTab::Overview => {
            if let Some(note) = &page.site_note {
                let warn = Line::Warn(String::new(), parts::line(&format!("The README is not shown: {note}"), 2048));
                y += content::line(ui, pos2(at.x, y), width, &warn);
            }
            match &page.state.readme {
                Some(readme) => {
                    let (h, clicked) =
                        prose::draw(ui, Id::new(("mods readme", p.name.as_str())), pos2(at.x, y), width, readme);
                    y += h;
                    if clicked.is_some() {
                        asked.open_url = clicked;
                    }
                }
                None => {
                    for para in p.description.split("\n\n").filter(|t| !t.trim().is_empty()) {
                        let block = Block { at: pos2(at.x, y), width, max_lines: None };
                        let text = parts::line(para, 4096);
                        y = css::paragraph(ui.painter(), "project.p", block, &text, &SUMMARY, FG_2).max.y + BELOW;
                    }
                }
            }
            if let Some(v) = latest(p) {
                y += install_box(ui, pos2(at.x, y), width, v);
            }
        }
        ProjectTab::Gallery => {
            let (columns, cell_w) = gallery_cells(width);
            let shot_h = (cell_w * 9.0 / 16.0).floor();
            for (row, items) in p.gallery.chunks(columns).enumerate() {
                let mut row_h: f32 = 0.0;
                for (k, g) in items.iter().enumerate() {
                    let i = row * columns + k;
                    let x = at.x + k as f32 * (cell_w + CELL_GAP);
                    let shot = Rect::from_min_size(pos2(x, y), vec2(cell_w, shot_h));
                    let id = Id::new(("mods gallery", p.name.as_str(), i));
                    let response =
                        ui.interact(shot, id, egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    css::fill_box(ui.painter(), shot, css::Look::fill(st::SURFACE_3).radius(st::R_SM));
                    if let Some(Some(pic)) = page.thumbs.get(i) {
                        page_parts::paint_picture(ui.painter(), shot, *pic, st::R_SM);
                    }
                    if response.hovered() || response.has_focus() {
                        let ring = egui::Stroke::new(1.0, st::CARD_HOVER_LINE);
                        ui.painter().rect_stroke(shot, st::R_SM, ring, egui::StrokeKind::Inside);
                    }
                    if response.clicked() {
                        asked.lightbox = Some((i, response.id));
                    }
                    let mut h = shot_h;
                    if !g.caption.is_empty() {
                        let block = Block { at: pos2(x, y + shot_h + CAPTION_TOP), width: cell_w, max_lines: None };
                        let caption = parts::line(&g.caption, 200);
                        h = css::paragraph(ui.painter(), "gallery.caption", block, &caption, &WORDS, FG_2).max.y - y;
                    }
                    row_h = row_h.max(h);
                }
                y += row_h + CELL_GAP;
            }
            let block = Block { at: pos2(at.x, y), width, max_lines: None };
            y = css::paragraph(ui.painter(), "gallery.note", block, "Pictures from the mod's author.", &parts::P, FG_3)
                .max
                .y;
        }
        ProjectTab::Versions => y += versions(ui, pos2(at.x, y), width, page, asked),
        ProjectTab::Changelog => {
            for (version, notes) in &page.state.notes {
                let v = p.versions.iter().find(|v| v.version == *version);
                let shown = parts::line(version, 64);
                let ty = crate::ui::settings::layout::NAME;
                let r = Rect::from_min_size(
                    pos2(at.x, y),
                    vec2(css::width(ui.ctx(), &shown, &ty), css::line_height(ui.ctx(), &shown, &ty)),
                );
                let id = Id::new(("mods changelog", p.name.as_str(), version.as_str()));
                if page_parts::link_id(ui, id, "changelog.v", r, &shown, &ty) {
                    asked.open_url = Some(format!("https://github.com/{}/releases/tag/v{version}", p.repo.full_name));
                }
                let when = v.map(|v| fmt_date(&v.date)).unwrap_or_default();
                let beta = v.is_some_and(|v| v.channel == Channel::Beta);
                let words = if beta { format!("{when}, beta") } else { when };
                let top = r.max.y - parts::P.line_height();
                css::text(ui.painter(), "changelog.date", pos2(r.max.x + GAP, top), &words, &parts::P, FG_3);
                y = r.max.y + GAP;
                let (h, clicked) = prose::draw(ui, id.with("notes"), pos2(at.x, y), width, notes);
                y += h + BELOW;
                if clicked.is_some() {
                    asked.open_url = clicked;
                }
            }
        }
    }
    y - at.y
}

// PORT(choice): "How to install" as a `.panel` (its h3 and three `.panel > p` lines, the file's name and its SHA-256 as
// `code.path`, mono 12 --fg), 12 under the README as a block of it. The console had no launcher.
fn install_box(ui: &mut Ui, at: Pos2, width: f32, v: &Version) -> f32 {
    use crate::ui::hosting::{H3, H3_BELOW, PANEL_PAD};
    let ctx = ui.ctx().clone();
    let file = parts::line(v.asset.url.rsplit('/').next().unwrap_or("the package"), 256);
    let hash = hex(&v.asset.sha256);
    let code = CODE;
    let plain = |t: String| (t, WORDS, FG_2);
    let lines: [Vec<(String, Type, egui::Color32)>; 3] = [
        vec![
            plain(format!("Install v{} above: the launcher downloads ", parts::line(&v.version, 64))),
            (file, code, FG),
            plain(" from GitHub and checks it against the size and SHA-256 the index pins.".to_owned()),
        ],
        vec![plain(
            "It checks the package (the game's own check, the disc's bytes, the blocklist), switches it on and the \
             game loads it at its next start."
                .to_owned(),
        )],
        vec![plain("Shown on the author's GitHub release: SHA-256 ".to_owned()), (hash, code, FG)],
    ];
    let inner = width - 2.0 - 2.0 * PANEL_PAD.x;
    let lh = parts::P.line_height();
    let text_h: f32 = lines.iter().map(|l| css::rich_height(&ctx, &pieces(l), inner, lh)).sum();
    let title_h = css::line_height(&ctx, "How to install", &H3) + H3_BELOW;
    let h = 2.0 + 2.0 * PANEL_PAD.y + title_h + text_h;
    let start = crate::ui::hosting::panel(ui.painter(), at, width, h);
    css::text(ui.painter(), "install.h3", start, "How to install", &H3, st::FG_STRONG);
    let mut y = start.y + title_h;
    for l in &lines {
        let block = Block { at: pos2(start.x, y), width: inner, max_lines: None };
        y = css::rich_spans(ui.painter(), block, &pieces(l), &WORDS, lh).0.max.y;
    }
    h + BELOW
}

fn pieces(line: &[(String, Type, egui::Color32)]) -> Vec<Piece<'_>> {
    line.iter().map(|(t, ty, c)| Piece { text: t, ty: *ty, color: *c, path: None }).collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// PORT(choice): the versions as the Content list's `.row`s without a tile (the version as the title, the channel as
// the type, then its API level, date and downloads), each with "Install <size>" as a `.btn` in the switch's place, off
// at the installed version ("Installed") or one this game cannot load (the reason in --gold on its type line). The
// console had no launcher.
fn versions(ui: &mut Ui, at: Pos2, width: f32, page: &Page, asked: &mut Asked) -> f32 {
    let ctx = ui.ctx().clone();
    let p = &page.project;
    let n = p.versions.len();
    if n == 0 {
        return 0.0;
    }
    let words: Vec<VersionWords> = p.versions.iter().map(|v| VersionWords::of(v, page)).collect();
    let texts: Vec<RowText<'_>> = p.versions.iter().zip(&words).map(|(v, w)| w.text(v)).collect();
    let h = content::rows_h(&ctx, width, &texts);
    page_parts::rows_box(ui.painter(), at, width, h - 2.0);
    let mut y = at.y + 1.0;
    for (i, (v, text)) in p.versions.iter().zip(&texts).enumerate() {
        let row_h = page_parts::row_h(&ctx, i == 0, width - 2.0, text);
        let rect = Rect::from_min_size(pos2(at.x + 1.0, y), vec2(width - 2.0, row_h));
        let id = Id::new(("mods version", p.name.as_str(), v.version.as_str()));
        if page_parts::row(ui, id, rect, i == 0, text).action {
            asked.install = Some((p.name.clone(), v.version.clone()));
        }
        y += row_h;
    }
    h
}

struct VersionWords {
    title: String,
    rest: String,
    warn: String,
    button: Button,
}

impl VersionWords {
    fn of(v: &Version, page: &Page) -> Self {
        let at_installed = matches!(&page.installed, InstalledState::Version(found) if *found == v.version);
        let too_new = v.api > ssx_content::API_LEVEL;
        let label = if at_installed { "Installed".to_owned() } else { format!("Install {}", size_text(v.asset.size)) };
        let warn = if too_new {
            format!("needs API {}; this game offers {}", v.api, ssx_content::API_LEVEL)
        } else {
            String::new()
        };
        VersionWords {
            title: parts::line(&v.version, 64),
            rest: format!(
                " \u{b7} API {} \u{b7} {} \u{b7} {} downloads",
                v.api,
                fmt_date(&v.date),
                fmt_count(v.downloads)
            ),
            warn,
            button: Button::new(label).enabled(!at_installed && !too_new),
        }
    }

    fn text<'a>(&'a self, v: &Version) -> RowText<'a> {
        RowText {
            tile: "",
            picture: None,
            title: &self.title,
            by: "",
            version: "",
            ty: if v.channel == Channel::Beta { "Beta" } else { "Release" },
            rest: &self.rest,
            warn: &self.warn,
            switch: None,
            enabled: true,
            action: Some(&self.button),
            more: false,
            open: false,
        }
    }
}

fn facts(ui: &mut Ui, at: Pos2, width: f32, page: &Page, asked: &mut Asked) -> f32 {
    let ctx = ui.ctx().clone();
    let p = &page.project;
    let Some(v) = latest(p) else { return 0.0 };
    let mut panels: Vec<Facts> = Vec::new();
    let checked = match v.checked.warnings {
        0 => format!("Project Avalanche v{}", parts::line(&v.checked.with, 64)),
        1 => format!("Project Avalanche v{}, 1 warning", parts::line(&v.checked.with, 64)),
        n => format!("Project Avalanche v{}, {n} warnings", parts::line(&v.checked.with, 64)),
    };
    let online = match v.online {
        ssx_modindex::Online::Looks => "Looks only".to_owned(),
        ssx_modindex::Online::Ride => {
            "Changes the ride. Servers that keep players' mods to their looks switch these changes off.".to_owned()
        }
    };
    let mut needs = if v.needs.is_empty() {
        "Nothing beyond the game".to_owned()
    } else {
        let names: Vec<&str> = v
            .needs
            .iter()
            .map(|n| match n {
                ssx_modindex::Need::ClientScripts => "Client scripts",
                ssx_modindex::Need::ShaderCode => "Shader code",
                ssx_modindex::Need::Actionscript => "ActionScript menus",
            })
            .collect();
        names.join(", ")
    };
    if v.needs.iter().any(|n| *n != ssx_modindex::Need::ClientScripts) {
        needs.push_str(". Servers refuse shader code and ActionScript.");
    }
    let compat = vec![
        Fact::new("Script API level", v.api.to_string()),
        Fact::new("Checked with", checked),
        Fact::new("On servers", online),
        Fact::new("Needs", needs),
    ];
    panels.push(Facts { title: "Compatibility", facts: compat, targets: Vec::new() });
    let contains = if v.contains.is_empty() {
        "Nothing the game reads yet".to_owned()
    } else {
        let all = mods_entries::contains_options();
        let names: Vec<&str> =
            v.contains.iter().map(|c| all.iter().find(|(o, _)| o == c).map_or("", |(_, l)| *l)).collect();
        names.join(", ")
    };
    let changes = vec![
        Fact::new("Replaces", format!("{} of the game's ids", fmt_count(u64::from(v.changes.replaces)))),
        Fact::new("Adds", fmt_count(u64::from(v.changes.adds))),
        Fact::new("Patches", format!("{} records", fmt_count(u64::from(v.changes.patches)))),
        Fact::new("Contains", contains),
    ];
    panels.push(Facts { title: "What it changes", facts: changes, targets: Vec::new() });
    if !page.requires.is_empty() || !page.required_by.is_empty() {
        let mut facts = Vec::new();
        let mut targets = Vec::new();
        for (name, title, range) in &page.requires {
            let shown = format!("{}  {}", parts::line(title.as_deref().unwrap_or(name), 256), parts::line(range, 64));
            facts.push(Fact::new("Requires", shown).link(title.is_some()));
            targets.push(title.as_ref().map(|_| Target::Project(name.clone())));
        }
        for (name, title) in &page.required_by {
            facts.push(Fact::new("Required by", parts::line(title, 256)).link(true));
            targets.push(Some(Target::Project(name.clone())));
        }
        panels.push(Facts { title: "Dependencies", facts, targets });
    }
    let repo = format!("https://github.com/{}", p.repo.full_name);
    let mut links: Vec<(&str, String)> = vec![("Source", repo.clone())];
    links.push(("Issues", p.links.issues.clone().unwrap_or_else(|| format!("{repo}/issues"))));
    for (name, url) in [("Wiki", &p.links.wiki), ("Discord", &p.links.discord), ("Donate", &p.links.donate)] {
        if let Some(url) = url {
            links.push((name, url.clone()));
        }
    }
    links.push(("Report this mod", DISCORD.to_owned()));
    let facts = links.iter().map(|(n, u)| Fact::new(*n, parts::line(u, 256)).link(true)).collect();
    let targets = links.iter().map(|(_, u)| Some(Target::Url(u.clone()))).collect();
    panels.push(Facts { title: "Links", facts, targets });
    let categories: Vec<&str> = p
        .categories
        .iter()
        .map(|c| mods_entries::category_options().into_iter().find(|(k, _)| k == c).map_or("", |(_, l)| l))
        .collect();
    let licence = p.licence.as_deref().map(|l| parts::line(l, 64));
    let details = vec![
        Fact::new("Licence", licence.clone().unwrap_or_else(|| "Not stated".to_owned())).link(licence.is_some()),
        Fact::new("Category", categories.join(", ")),
        Fact::new("Package name", parts::line(&p.name, 128)),
        Fact::new("On GitHub", parts::line(&p.owner.login, 128)).link(true),
        Fact::new("Listed", fmt_date(&p.published)),
        Fact::new("Updated", fmt_date(&p.updated)),
    ];
    let targets = vec![
        p.licence.as_ref().map(|l| Target::Url(format!("https://spdx.org/licenses/{l}.html"))),
        None,
        None,
        Some(Target::Url(format!("https://github.com/{}", p.owner.login))),
        None,
        None,
    ];
    panels.push(Facts { title: "Details", facts: details, targets });
    let mut y = at.y;
    for (i, Facts { title, facts, targets }) in panels.iter().enumerate() {
        if i > 0 {
            y += parts::PANEL_GAP;
        }
        let id = Id::new(("mods facts", p.name.as_str(), *title));
        if let Some(k) = parts::panel(ui, id, pos2(at.x, y), width, title, facts) {
            match targets.get(k).cloned().flatten() {
                Some(Target::Project(name)) => asked.open_project = Some(name),
                Some(Target::Url(url)) => asked.open_url = Some(url),
                None => {}
            }
        }
        y += parts::panel_h(&ctx, title, facts, width);
    }
    y - at.y
}

struct Facts {
    title: &'static str,
    facts: Vec<Fact>,
    targets: Vec<Option<Target>>,
}

#[derive(Clone)]
enum Target {
    Project(String),
    Url(String),
}

// PORT(choice): the gallery's large picture as the approved mockup's `.dialog` (its look, its h3 the caption, the
// buttons at its right end) as wide as the window allows with the dialog's 16 beside it, the picture fitted into its
// content box and never enlarged past its own size; ‹ Previous / Next › (and Left / Right), Open in browser, Close
// (which has the keys when it opens); Esc closes it and gives the keys back to the thumbnail. The mockup has no large
// picture. The console had no launcher.
impl Launcher {
    pub(super) fn browse_lightbox(&mut self, ui: &mut Ui) {
        let Some(project) = self.browse.current_project().cloned() else { return };
        let Some(state) = self.browse.project().cloned() else { return };
        let Some(at) = state.lightbox else { return };
        if project.gallery.is_empty() {
            return;
        }
        let ctx = ui.ctx().clone();
        let at = at.min(project.gallery.len() - 1);
        let image = project.gallery[at].image.clone();
        self.browse.want_picture(&image);
        let picture = picture_of(&self.browse, &image);
        let out = lightbox(&ctx, &project, at, picture, state.lightbox_opened);
        if out.open {
            ctx.open_url(egui::OpenUrl::new_tab(media_url(&self.browse, &image.file)));
        }
        let n = project.gallery.len();
        let Some(p) = self.browse.project.as_mut() else { return };
        if out.took {
            p.lightbox_opened = false;
        }
        if out.close {
            p.lightbox = None;
            if let Some(opener) = p.opener.take() {
                ctx.memory_mut(|m| m.request_focus(opener));
            }
        } else if out.step != 0 && n > 1 {
            p.lightbox = Some(((at as isize + out.step).rem_euclid(n as isize)) as usize);
        }
    }
}

pub(super) struct LightboxOut {
    pub close: bool,
    pub step: isize,
    pub open: bool,
    pub took: bool,
}

pub(super) fn lightbox(
    ctx: &egui::Context,
    project: &Project,
    at: usize,
    picture: Option<Picture>,
    opened: bool,
) -> LightboxOut {
    let n = project.gallery.len();
    let g = &project.gallery[at.min(n.saturating_sub(1))];
    let mut buttons = Vec::new();
    if n > 1 {
        buttons.push((Button::new("\u{2039} Previous"), Id::new("mods lightbox previous")));
        buttons.push((Button::new("Next \u{203a}"), Id::new("mods lightbox next")));
    }
    buttons.push((Button::new("Open in browser"), Id::new("mods lightbox open")));
    let close_id = Id::new("mods lightbox close");
    buttons.push((Button::new("Close"), close_id));
    let window = crate::ui::frame::Frame::of(ctx).inner;
    let width = (window.width() - 2.0 * crate::ui::dialog::GAP).max(320.0);
    let caption = parts::line(&g.caption, 200);
    let title = if caption.is_empty() { format!("{} of {n}", at + 1) } else { format!("{} of {n}: {caption}", at + 1) };
    let declared = vec2(g.image.width.max(1) as f32, g.image.height.max(1) as f32);
    let tile = crate::content_screen::tile(&parts::line(&project.title, 256));
    let mut took = false;
    let out = crate::ui::dialog::show_wide(ctx, Id::new("mod-lightbox"), width, (&title, ""), &buttons, |ui, room| {
        if opened && ui.is_enabled() {
            ui.ctx().memory_mut(|m| m.request_focus(close_id));
            took = true;
        }
        let inner_w = ui.available_width();
        let scale = (inner_w / declared.x).min(room / declared.y).min(1.0);
        let shown = declared * scale;
        let (rect, _) = ui.allocate_exact_size(vec2(inner_w, shown.y), egui::Sense::hover());
        let image = Rect::from_center_size(rect.center(), shown);
        css::fill_box(ui.painter(), image, css::Look::fill(st::SURFACE_3).radius(st::R_SM));
        match picture {
            Some(p) => page_parts::paint_picture(ui.painter(), image, p, st::R_SM),
            None => {
                let ty = Type::mono(600, 14.0);
                let (w, h) = (css::width(ui.ctx(), &tile, &ty), css::line_height(ui.ctx(), &tile, &ty));
                css::draw_text(ui.painter(), image.center() - vec2(w / 2.0, h / 2.0), &tile, &ty, st::CYAN);
            }
        }
    });
    let (back, forward) = ctx.input(|i| (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight)));
    let mut result = LightboxOut { close: out.closed, step: forward as isize - back as isize, open: false, took };
    let last = buttons.len() - 1;
    match out.clicked {
        Some(i) if i == last => result.close = true,
        Some(i) if i + 1 == last => result.open = true,
        Some(0) if n > 1 => result.step = -1,
        Some(1) if n > 1 => result.step = 1,
        _ => {}
    }
    result
}

fn media_url(browse: &crate::mods_browse::Browse, file: &str) -> String {
    browse.loaded.as_ref().map(|l| l.addresses.media_url(file)).unwrap_or_default()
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
